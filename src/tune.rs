//! Optional NVIDIA driver controls and a separate interactive ZenSMU session.

use crate::lights;
use std::{
    ffi::{c_void, CString},
    fs,
    io::{self, Error, Write},
    process::Command,
};
type Handle = *mut c_void;
// Resolve the NVML library at runtime so lighting works without NVIDIA tools.
#[link(name = "dl")]
extern "C" {
    fn dlopen(path: *const i8, flags: i32) -> Handle;
    fn dlsym(lib: Handle, symbol: *const i8) -> Handle;
    fn dlclose(lib: Handle) -> i32;
}
/// Hold the library handle and its borrowed GPU handle in shutdown order.
struct Nv(Handle, Handle);
// Resolve each symbol using the exact C signature from the NVML header.
macro_rules! symbol {
    ($lib:expr,$name:literal,$t:ty) => {{
        let p = unsafe { dlsym($lib, concat!($name, "\0").as_ptr().cast()) };
        if p.is_null() {
            return Err(Error::other(concat!("Driver lacks ", $name)));
        }
        // SAFETY: Callers supply a matching function pointer type for the named symbol.
        unsafe { std::mem::transmute::<Handle, $t>(p) }
    }};
}
/// Preserve the driver status code when reporting a rejected operation.
fn check(code: i32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::other(format!(
            "NVML error {code} (3 unsupported, 4 permission denied)"
        )))
    }
}
#[repr(C)]
/// NVML v1 clock offset layout. Its byte size is part of the version field.
#[derive(Clone, Copy)]
struct Offset {
    version: u32,
    domain: u32,
    state: u32,
    current: i32,
    min: i32,
    max: i32,
}
type OffsetFn = unsafe extern "C" fn(Handle, *mut Offset) -> i32;
impl Nv {
    /// Initialize NVML and select the card by PCI address rather than GPU index.
    fn new() -> io::Result<Self> {
        let id = CString::new(lights::pci()?).unwrap();
        // SAFETY: The NUL-terminated soname is valid for the duration of dlopen.
        let lib = unsafe { dlopen(b"libnvidia-ml.so.1\0".as_ptr().cast(), 2) };
        if lib.is_null() {
            return Err(Error::other("Missing NVIDIA NVML library"));
        }
        let init = symbol!(lib, "nvmlInit_v2", unsafe extern "C" fn() -> i32);
        let get = symbol!(
            lib,
            "nvmlDeviceGetHandleByPciBusId_v2",
            unsafe extern "C" fn(*const i8, *mut Handle) -> i32
        );
        check(unsafe { init() })?;
        let mut nv = Nv(lib, std::ptr::null_mut());
        check(unsafe { get(id.as_ptr(), &mut nv.1) })?;
        Ok(nv)
    }
    /// Read the P0 offset and driver limits for graphics or memory.
    fn offset(&self, domain: u32) -> io::Result<Offset> {
        let mut o = Offset {
            version: (1 << 24) | 24,
            domain,
            state: 0,
            current: 0,
            min: 0,
            max: 0,
        };
        let get = symbol!(self.0, "nvmlDeviceGetClockOffsets", OffsetFn);
        check(unsafe { get(self.1, &mut o) })?;
        Ok(o)
    }
    /// Return minimum, maximum, default and current limits in milliwatts.
    fn power(&self) -> io::Result<[u32; 4]> {
        let range = symbol!(
            self.0,
            "nvmlDeviceGetPowerManagementLimitConstraints",
            unsafe extern "C" fn(Handle, *mut u32, *mut u32) -> i32
        );
        let default = symbol!(
            self.0,
            "nvmlDeviceGetPowerManagementDefaultLimit",
            unsafe extern "C" fn(Handle, *mut u32) -> i32
        );
        let current = symbol!(
            self.0,
            "nvmlDeviceGetPowerManagementLimit",
            unsafe extern "C" fn(Handle, *mut u32) -> i32
        );
        let (mut lo, mut hi, mut base, mut now) = (0, 0, 0, 0);
        check(unsafe { range(self.1, &mut lo, &mut hi) })?;
        check(unsafe { default(self.1, &mut base) })?;
        check(unsafe { current(self.1, &mut now) })?;
        Ok([lo, hi, base, now])
    }
    /// Report each capability independently because drivers may expose only some.
    fn show(&self) {
        for (i, name) in [(0, "core"), (2, "memory")] {
            match self.offset(i) {
                Ok(o) => println!(
                    "{name} P0 offset {} MHz ({} to {})",
                    o.current, o.min, o.max
                ),
                Err(e) => println!("{name}: {e}"),
            }
        }
        match self.power() {
            Ok([lo, hi, base, now]) => println!(
                "Power {} W ({} to {}, default {})",
                now / 1000,
                lo / 1000,
                hi / 1000,
                base / 1000
            ),
            Err(e) => println!("Power: {e}"),
        }
    }
    /// Validate one change, request confirmation and check the driver readback.
    fn apply(&self, kind: &str, value: &str) -> io::Result<()> {
        if kind == "power" {
            let [lo, hi, base, _] = self.power()?;
            // Convert user watts to NVML milliwatts with overflow checking.
            let mw = if value == "default" {
                base
            } else {
                value
                    .parse::<u32>()
                    .ok()
                    .and_then(|v| v.checked_mul(1000))
                    .filter(|v| *v >= lo && *v <= hi)
                    .ok_or(Error::other("Outside driver power range"))?
            };
            let set = symbol!(
                self.0,
                "nvmlDeviceSetPowerManagementLimit",
                unsafe extern "C" fn(Handle, u32) -> i32
            );
            confirm(&format!("Power limit {mw} mW"))?;
            check(unsafe { set(self.1, mw) })?;
            // Readback checks acceptance only. It cannot establish stability.
            if self.power()?[3] != mw {
                return Err(Error::other("Power limit readback differs"));
            }
        } else {
            // Only graphics and memory offsets are exposed. Voltage is untouched.
            let domain = match kind {
                "core" => 0,
                "memory" => 2,
                _ => return Err(Error::other("Unknown target")),
            };
            let mut o = self.offset(domain)?;
            // Validate against the selected domain before calling any setter.
            let mhz = value
                .parse::<i32>()
                .ok()
                .filter(|v| *v >= o.min && *v <= o.max)
                .ok_or(Error::other("Outside driver offset range"))?;
            let set = symbol!(self.0, "nvmlDeviceSetClockOffsets", OffsetFn);
            confirm(&format!("{kind} P0 offset {mhz} MHz"))?;
            o.current = mhz;
            check(unsafe { set(self.1, &mut o) })?;
            if self.offset(domain)?.current != mhz {
                return Err(Error::other("Offset readback differs"));
            }
        }
        println!("Verified driver readback.");
        Ok(())
    }
}
impl Drop for Nv {
    /// Release the initialized NVML session before unloading its function pointers.
    fn drop(&mut self) {
        // SAFETY: The library remains loaded until the last function call returns.
        unsafe {
            let p = dlsym(self.0, b"nvmlShutdown\0".as_ptr().cast());
            if !p.is_null() {
                std::mem::transmute::<Handle, unsafe extern "C" fn() -> i32>(p)();
            }
            dlclose(self.0);
        }
    }
}
/// Flush the prompt before reading one line from the restored terminal.
fn line() -> io::Result<String> {
    io::stdout().flush()?;
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_owned())
}
/// Require an explicit confirmation for every GPU setting change.
fn confirm(what: &str) -> io::Result<()> {
    print!("{what}. Unstable settings may cause crashes or data loss. Type APPLY to continue > ");
    if line()? == "APPLY" {
        Ok(())
    } else {
        Err(Error::other("Cancelled"))
    }
}
/// Show local CPU identity and optional tuning capabilities without applying them.
pub fn info() {
    if let Ok(s) = fs::read_to_string("/proc/cpuinfo") {
        if let Some(l) = s.lines().find(|l| l.starts_with("model name")) {
            println!("{l}")
        }
    }
    println!(
        "ZenSMU installed: {}",
        std::path::Path::new("/usr/bin/zensmu").exists()
    );
    // Lighting bus discovery and driver queries do not send GPU RGB commands.
    match lights::pci() {
        Ok(id) => {
            println!("Colorful RTX 5060 Ti at {id}");
            println!("RGB bus (no probe) {:?}", lights::bus(&id));
            match Nv::new() {
                Ok(n) => n.show(),
                Err(e) => println!("{e}"),
            }
        }
        Err(e) => println!("{e}"),
    }
}
/// Handle one operation at a time and delegate CPU changes to ZenSMU.
pub fn menu() -> io::Result<()> {
    loop {
        println!("\nCOLORFUL / TUNING");
        info();
        println!("cpu  Open ZenSMU (Curve Optimizer / PBO)\ncore <MHz> | memory <MHz> | power <watts>\nUse 0 for stock offsets, power default for stock limit.\nGPU voltage control unavailable. Blank line exits.");
        print!("> ");
        let s = line()?;
        let parts: Vec<_> = s.split_whitespace().collect();
        let result = match parts.as_slice() {
            [] | ["q"] => return Ok(()),
            ["cpu"] => Command::new("/usr/bin/sudo")
                .args(["/usr/bin/zensmu", "top"])
                .status()
                .and_then(|s| {
                    if s.success() {
                        Ok(())
                    } else {
                        Err(Error::other("Check ZenSMU installation and CPU support"))
                    }
                }),
            [k, v] => Nv::new().and_then(|n| n.apply(k, v)),
            _ => Err(Error::other("Invalid choice")),
        };
        // Return to the menu after rejected requests so the user can inspect state.
        if let Err(e) = result {
            println!("{e}")
        }
    }
}
#[test]
// Guard the ABI layout used in the versioned offset request.
fn abi() {
    assert_eq!(std::mem::size_of::<Offset>(), 24)
}

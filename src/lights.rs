//! One-shot OpenRGB commands and opt-in Colorful GPU lighting over Linux I²C.

use std::{
    fs,
    io::{self, Error, Read, Write},
    os::fd::AsRawFd,
    path::Path,
    process::Command,
};

/// Parse exact module names so similar devices are never selected by substring.
fn dram_ids(text: &str) -> Vec<u32> {
    text.lines()
        .filter_map(|l| {
            let (id, name) = l.trim().split_once(':')?;
            if name.trim() != "ENE DRAM" {
                return None;
            }
            id.parse().ok()
        })
        .collect()
}
/// Refresh OpenRGB indices for each invocation. None requests inventory only.
pub fn ram(color: Option<[u8; 3]>) -> io::Result<()> {
    let out = Command::new("openrgb")
        .arg("--list-devices")
        .output()
        .map_err(|e| Error::other(format!("openrgb: {e}")))?;
    if !out.status.success() {
        return Err(Error::other(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    let ids = dram_ids(&String::from_utf8_lossy(&out.stdout));
    if ids.is_empty() {
        return Err(Error::other("OpenRGB found no ENE DRAM"));
    }
    println!("ENE DRAM IDs {ids:?}");
    // Run one Static command per module. Animation uses the SDK instead.
    if let Some([r, g, b]) = color {
        let hex = format!("{r:02X}{g:02X}{b:02X}");
        for id in ids {
            let result = Command::new("openrgb")
                .args(["-d", &id.to_string(), "-m", "static", "-c", &hex])
                .output()?;
            if !result.status.success() {
                return Err(Error::other(format!(
                    "RAM {id}: {} {}",
                    String::from_utf8_lossy(&result.stderr),
                    String::from_utf8_lossy(&result.stdout)
                )));
            }
            println!("Sent #{hex} to ENE DRAM {id}");
        }
    }
    Ok(())
}
/// Require a unique match for both NVIDIA and board partner PCI identifiers.
pub fn pci() -> io::Result<String> {
    let mut matches = vec![];
    for entry in fs::read_dir("/sys/bus/pci/devices")?.flatten() {
        let p = entry.path();
        // The subsystem pair distinguishes this card from other 5060 Ti variants.
        if [
            ("vendor", "0x10de"),
            ("device", "0x2d04"),
            ("subsystem_vendor", "0x7377"),
            ("subsystem_device", "0x2100"),
        ]
        .iter()
        .all(|(attr, val)| fs::read_to_string(p.join(attr)).unwrap_or_default().trim() == *val)
        {
            matches.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    if matches.len() != 1 {
        return Err(Error::other(
            "Expected exactly one Colorful 10de:2d04 / 7377:2100 card",
        ));
    }
    Ok(matches.remove(0))
}
/// Resolve adapter 1 under this card rather than assuming a Linux bus number.
pub fn bus(pci: &str) -> io::Result<String> {
    let card = Path::new("/sys/bus/pci/devices").join(pci).canonicalize()?;
    let mut buses = vec![];
    for e in fs::read_dir("/sys/class/i2c-dev")?.flatten() {
        let p = e.path().join("device").canonicalize()?;
        let name = fs::read_to_string(p.join("name")).unwrap_or_default();
        // Both ancestry and the adapter label must match.
        if p.starts_with(&card) && name.starts_with("NVIDIA i2c adapter 1 at ") {
            buses.push(format!("/dev/{}", e.file_name().to_string_lossy()));
        }
    }
    if buses.len() != 1 {
        return Err(Error::other("No unique NVIDIA adapter 1 for this PCI card"));
    }
    Ok(buses.remove(0))
}
// Colorful GPU v1 protocol as documented in OpenRGB's ColorfulGPUController.
/// Encode a Colorful v1 message with a little-endian additive checksum.
fn packet(rgb: [u8; 3]) -> Vec<u8> {
    let mut bytes = vec![0xaa, 0xef, 0x12, 3];
    // Black uses the dedicated off command. Direct color is already scaled.
    if rgb == [0; 3] {
        bytes.push(0)
    } else {
        bytes.extend([1, 255]);
        bytes.extend(rgb)
    }
    let sum: u16 = bytes.iter().map(|&x| x as u16).sum();
    bytes.extend(sum.to_le_bytes());
    bytes
}
const HELLO: [u8; 6] = [170, 239, 129, 2, 28, 2];
/// Reject short responses, echoed requests and empty controller IDs.
fn response(data: &[u8]) -> bool {
    data.len() == 64
        && data.starts_with(&HELLO[..3])
        && data[..6] != HELLO
        && !matches!(&data[4..6], [0, 0] | [255, 255])
}
/// Keep each I²C transaction atomic even on a short write.
fn transmit(out: &mut impl Write, data: &[u8]) -> io::Result<()> {
    if out.write(data)? != data.len() {
        return Err(Error::other("Short GPU write"));
    }
    Ok(())
}
/// Select one non-forced slave address and require a recognizable reply.
pub fn begin_gpu() -> io::Result<fs::File> {
    let path = bus(&pci()?)?;

    let mut f = fs::File::options().read(true).write(true).open(path)?;
    extern "C" {
        fn ioctl(fd: i32, op: usize, ...) -> i32;
    }
    // I2C_SLAVE, never I2C_SLAVE_FORCE. No address scanning.
    // SAFETY: The descriptor is live and I2C_SLAVE takes a scalar address.
    if unsafe { ioctl(f.as_raw_fd(), 0x0703, 0x61usize) } < 0 {
        return Err(Error::last_os_error());
    }
    // The handshake is a write. A plausible reply still needs a visual test.
    transmit(&mut f, &HELLO)?;
    let mut reply = [0; 64];
    let n = f.read(&mut reply)?;
    if !response(&reply[..n]) {
        return Err(Error::other("Unrecognized RGB handshake. No color sent."));
    }
    Ok(f)
}
/// Send a single RGB sample using the previously opened GPU connection.
pub fn stream(f: &mut fs::File, rgb: [u8; 3]) -> io::Result<()> {
    transmit(f, &packet(rgb))
}
/// Perform a one-shot color test without starting a stream.
pub fn gpu(rgb: [u8; 3]) -> io::Result<()> {
    stream(&mut begin_gpu()?, rgb)?;
    println!("Color packet sent. Check the logo visually.");
    Ok(())
}
#[test]
// Check filtering when device numbers are nonconsecutive.
fn ids() {
    assert_eq!(
        dram_ids("0: ENE DRAM\n1: Mouse\n3: ENE DRAM\n4: ENE DRAM Extra"),
        [0, 3]
    );
}
#[test]
// Verify both packet formats and reject empty or echoed handshakes.
fn protocol() {
    assert_eq!(packet([0; 3]), [170, 239, 18, 3, 0, 174, 1]);
    assert_eq!(
        packet([1, 2, 3]),
        [170, 239, 18, 3, 1, 255, 1, 2, 3, 180, 2]
    );
    let mut r = [0; 64];
    assert!(!response(&r));
    r[..6].copy_from_slice(&HELLO);
    assert!(!response(&r));
    r[4] = 1;
    assert!(response(&r));
    assert!(!response(&r[..6]));
}

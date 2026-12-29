//! One-shot OpenRGB RAM commands and read-only GPU adapter diagnostics.

use std::{
    fs,
    io::{self, Error},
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
// The former experimental GPU RGB write implementation is intentionally absent.
// PCI and bus helpers above inspect sysfs only; they never open an I²C device.
#[test]
// Check filtering when device numbers are nonconsecutive.
fn ids() {
    assert_eq!(
        dram_ids("0: ENE DRAM\n1: Mouse\n3: ENE DRAM\n4: ENE DRAM Extra"),
        [0, 3]
    );
}

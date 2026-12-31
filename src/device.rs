//! Discover the motherboard HID endpoint and serialize complete lighting frames.

use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

// Accept only unnumbered FF01:0001 application collections with 64 output bytes.
/// Reject unsupported HID layouts before any device is opened for writing.
fn compatible(mut bytes: &[u8]) -> bool {
    let (mut page, mut usage, mut size, mut count, mut bits, mut depth, mut app) =
        (0, 0, 0, 0, 0u64, 0, false);
    while let Some((&tag, rest)) = bytes.split_first() {
        let n = [0, 1, 2, 4][(tag & 3) as usize];
        if rest.len() < n || tag == 254 {
            return false;
        }
        let mut buf = [0; 4];
        buf[..n].copy_from_slice(&rest[..n]);
        let v = u32::from_le_bytes(buf);
        bytes = &rest[n..];
        // Decode the short item prefix without its two size bits.
        match tag & 252 {
            0x04 => page = v,
            0x08 => usage = v,
            0x74 => size = v,
            0x94 => count = v,
            // Numbered reports and pushed global state require a different parser.
            0x84 | 0xa4 | 0xb4 => return false,
            0xa0 => {
                // Only the outer application collection identifies the RGB function.
                if depth == 0 {
                    app = page == 0xff01 && usage == 1 && v == 1
                }
                depth += 1
            }
            0xc0 => {
                if depth == 0 {
                    return false;
                }
                depth -= 1
            }
            // Accumulate all output fields, including padding, in bits.
            0x90 => {
                if !app || depth == 0 || size > 512 || count > 512 {
                    return false;
                }
                bits += size as u64 * count as u64;
            }
            _ => {}
        }
        // Local HID usages expire at the next main item.
        if tag & 12 == 0 {
            usage = 0
        }
    }
    depth == 0 && bits == 512
}
/// Pair the dynamic device path with its major and minor numbers.
#[derive(Debug, PartialEq)]
pub struct Target {
    pub path: PathBuf,
    dev: String,
}
/// Treat missing sysfs attributes as nonmatches during discovery.
fn attr(p: &Path, key: &str) -> String {
    fs::read_to_string(p.join(key))
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}
/// Follow the HID symlink up to the USB interface and its parent device.
fn inspect(h: &Path, verbose: bool) -> Option<Target> {
    let hid = h.join("device").canonicalize().ok()?;
    let intf = hid
        .ancestors()
        .find(|p| p.join("bInterfaceNumber").exists())?;
    let usb = intf.parent()?;
    if attr(usb, "idVendor") != "2f4c" || attr(usb, "idProduct") != "1000" {
        return None;
    }
    let path = Path::new("/dev").join(h.file_name()?);
    let num = attr(intf, "bInterfaceNumber");
    let desc = fs::read(hid.join("report_descriptor")).unwrap_or_default();
    // The same USB ID exposes multiple interfaces. Only interface 02 drives RGB.
    let ok = num == "02" && attr(intf, "bInterfaceClass") == "03" && compatible(&desc);
    if verbose {
        println!(
            "{}  2f4c:1000  interface {}  {}",
            path.display(),
            num,
            if ok {
                "FF01:0001 / 64 bytes / MATCH"
            } else {
                "skipped"
            }
        );
    }
    if num == "02" && !ok {
        println!("Descriptor (hex) {:02x?}", desc)
    }
    ok.then(|| Target {
        path,
        dev: attr(h, "dev"),
    })
}
/// Require a unique match so enumeration order cannot select the wrong board.
pub fn detect() -> io::Result<Target> {
    let candidates: Vec<_> = fs::read_dir("/sys/class/hidraw")?
        .flatten()
        .filter_map(|e| inspect(&e.path(), true))
        .collect();
    let mut iter = candidates.into_iter();
    match (iter.next(), iter.next()) {
        (Some(device), None) => Ok(device),
        (None, _) => Err(io::Error::other(
            "No compatible Colorful interface. Try --demo or check README.",
        )),
        _ => Err(io::Error::other(
            "Multiple matching interfaces. Refusing to guess.",
        )),
    }
}
impl Target {
    /// Recheck the opened node before returning it to the frame writer.
    pub fn open(&self) -> io::Result<File> {
        let file = File::options().write(true).open(&self.path).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!(
                    "{} on {}. Run colorful-rgb --setup in a terminal.",
                    e,
                    self.path.display()
                ),
            )
        })?;
        // Decode Linux dev_t into the major:minor format used in sysfs.
        let id = file.metadata()?.rdev();
        let key = format!(
            "{}:{}",
            (id >> 8) & 4095,
            (id & 255) | ((id >> 12) & 0xfff00)
        );
        if self.dev != key || inspect_quiet(self).as_ref() != Some(self) {
            return Err(io::Error::other("Device changed. Restart."));
        }
        Ok(file)
    }
}
/// Repeat discovery without printing into the active terminal UI.
fn inspect_quiet(t: &Target) -> Option<Target> {
    inspect(
        &Path::new("/sys/class/hidraw").join(t.path.file_name()?),
        false,
    )
}

/// Send ten 20-pixel reports followed by a separate commit report.
pub fn send(out: &mut impl Write, leds: &[[u8; 3]; 200]) -> io::Result<()> {
    for index in 0..=10 {
        // Byte zero is the hidraw report ID. The other 64 bytes reach the device.
        let mut report = [0u8; 65];
        report[..5].copy_from_slice(&[0, 1, 0, 0x88, if index == 10 { 255 } else { index as u8 }]);
        // Index FF commits the buffered frame and carries no color data.
        if index < 10 {
            for (dst, rgb) in report[5..].chunks_exact_mut(3).zip(&leds[index * 20..]) {
                dst.copy_from_slice(rgb)
            }
        }
        // A second write would start another HID report, so never retry a suffix.
        if out.write(&report)? != 65 {
            return Err(io::Error::other("Short HID write. Stopped."));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const GOOD: &[u8] = &[6, 1, 255, 9, 1, 161, 1, 117, 8, 149, 64, 145, 2, 192];
    #[test]
    // Reject malformed, truncated and incompatible report descriptors.
    fn verifies_descriptor() {
        assert!(compatible(GOOD));
        for i in [1, 4, 8, 10, 11, 13] {
            let mut d = GOOD.to_vec();
            d[i] = 0;
            assert!(!compatible(&d))
        }
        for n in 0..GOOD.len() {
            assert!(!compatible(&GOOD[..n]))
        }
    }
    #[test]
    // Check frame size, RGB order and the final commit boundary.
    fn packets() {
        let mut v = vec![];
        let mut leds = [[12, 34, 56]; 200];
        leds[199] = [1, 2, 3];
        send(&mut v, &leds).unwrap();
        assert_eq!(v.len(), 715);
        for i in 0..10 {
            assert_eq!(&v[i * 65..i * 65 + 8], &[0, 1, 0, 136, i as u8, 12, 34, 56]);
        }
        assert_eq!(&v[647..655], &[1, 2, 3, 0, 1, 0, 136, 255]);
        assert_eq!(&v[655..], &[0; 60]);
    }
    #[test]
    // Model USB parent traversal using a temporary sysfs-style directory.
    fn fake_sysfs() {
        let root = std::env::temp_dir().join(format!("colorful-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let intf = root.join("6-3:1.2");
        let hid = intf.join("0003:2F4C:1000.0003");
        let h = root.join("hidraw9");
        fs::create_dir_all(&hid).unwrap();
        fs::create_dir(&h).unwrap();
        std::os::unix::fs::symlink(&hid, h.join("device")).unwrap();
        fs::write(root.join("idVendor"), "2f4c\n").unwrap();
        fs::write(root.join("idProduct"), "1000").unwrap();
        fs::write(hid.join("report_descriptor"), GOOD).unwrap();
        fs::write(intf.join("bInterfaceClass"), "03").unwrap();
        fs::write(intf.join("bInterfaceNumber"), "01").unwrap();
        assert!(inspect(&h, false).is_none());
        fs::write(intf.join("bInterfaceNumber"), "02").unwrap();
        assert_eq!(
            inspect(&h, false).unwrap().path,
            PathBuf::from("/dev/hidraw9")
        );
        fs::write(root.join("idProduct"), "1018").unwrap();
        assert!(inspect(&h, false).is_none());
        fs::remove_dir_all(root).unwrap();
    }
}

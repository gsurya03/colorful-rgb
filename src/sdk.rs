//! Local OpenRGB SDK client for streaming frames to ENE memory modules.

// OpenRGB SDK protocol v1. No remote server, no persistent mode saves.
use std::{
    io::{self, Error, Read, Write},
    net::TcpStream,
    time::Duration,
};
type Result<T> = io::Result<T>;
/// Consume a bounded slice and advance the cursor only on success.
fn take<'a>(p: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if n > p.len() {
        return Err(Error::other("Truncated OpenRGB data"));
    }
    let (a, b) = p.split_at(n);
    *p = b;
    Ok(a)
}
/// Read a little-endian SDK count or string length.
fn short(p: &mut &[u8]) -> Result<usize> {
    Ok(u16::from_le_bytes(take(p, 2)?.try_into().unwrap()) as usize)
}
/// Read a little-endian packet size or identifier.
fn word(p: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(take(p, 4)?.try_into().unwrap()))
}
/// Strip the optional NUL terminator from a length-prefixed SDK string.
fn string<'a>(p: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = short(p)?;
    let s = take(p, n)?;
    Ok(s.strip_suffix(&[0]).unwrap_or(s))
}
/// Return the LED count only for ENE memory with a usable Direct mode.
fn dram(mut p: &[u8]) -> Result<Option<usize>> {
    let len = p.len();
    if word(&mut p)? as usize != len {
        return Err(Error::other("Invalid SDK size"));
    }
    if word(&mut p)? != 1 || string(&mut p)? != b"ENE DRAM" {
        return Ok(None);
    }
    // Skip vendor, description, firmware, serial and location in protocol v1.
    for _ in 0..5 {
        string(&mut p)?;
    }
    let modes = short(&mut p)?;
    word(&mut p)?;
    let mut direct = false;
    // Each v1 mode has nine fixed 32-bit fields and a variable color list.
    for _ in 0..modes {
        direct |= string(&mut p)?.eq_ignore_ascii_case(b"Direct");
        take(&mut p, 36)?;
        let count = short(&mut p)?;
        take(&mut p, 4 * count)?;
    }
    // Skip zone geometry and optional matrix data before the LED list.
    for _ in 0..short(&mut p)? {
        string(&mut p)?;
        take(&mut p, 16)?;
        let n = short(&mut p)?;
        take(&mut p, n)?;
    }
    let n = short(&mut p)?;
    if !direct || !(1..=512).contains(&n) {
        return Err(Error::other("ENE DRAM needs Direct mode and LEDs"));
    }
    // LED descriptors contain a variable name and a four-byte value.
    for _ in 0..n {
        string(&mut p)?;
        word(&mut p)?;
    }
    // Each LED must have exactly one four-byte RGBX entry.
    if short(&mut p)? != n || p.len() != 4 * n {
        return Err(Error::other("RAM color count mismatch"));
    }
    Ok(Some(n))
}
/// Assemble one ORGB header and its payload into a single write buffer.
fn send(s: &mut TcpStream, id: u32, cmd: u32, body: &[u8]) -> Result<()> {
    let mut msg = b"ORGB".to_vec();
    for x in [id, cmd, body.len() as u32] {
        msg.extend(x.to_le_bytes())
    }
    msg.extend(body);
    s.write_all(&msg)
}
/// Require the reply to match this request before consuming its payload.
fn ask(s: &mut TcpStream, id: u32, cmd: u32, body: &[u8]) -> Result<Vec<u8>> {
    send(s, id, cmd, body)?;
    let mut h = [0; 16];
    s.read_exact(&mut h)?;
    let mut p = &h[..];
    if take(&mut p, 4)? != b"ORGB" || word(&mut p)? != id || word(&mut p)? != cmd {
        return Err(Error::other("SDK devices changed or unexpected response"));
    }
    let size = word(&mut p)? as usize;
    // Bound allocations even when the local server returns malformed lengths.
    if size > 4_194_304 {
        return Err(Error::other("Oversized SDK data"));
    }
    let mut data = vec![0; size];
    s.read_exact(&mut data)?;
    Ok(data)
}
/// Resample the board pattern independently for each stick, starting at LED zero.
fn pixels(frame: &[[u8; 3]; 200], n: usize) -> Vec<u8> {
    let mut data = ((6 + 4 * n) as u32).to_le_bytes().to_vec();
    data.extend((n as u16).to_le_bytes());
    // The fourth byte of each SDK color is unused.
    for i in 0..n {
        data.extend(frame[i * 200 / n]);
        data.push(0)
    }
    data
}
/// Cache controller IDs and LED counts for the lifetime of one SDK session.
pub struct Ram {
    stream: TcpStream,
    devices: Vec<(u32, usize)>,
}
impl Ram {
    /// Count compatible memory modules without changing their modes.
    pub fn inspect() -> Result<usize> {
        Ok(Self::open(false)?.count())
    }
    /// Start a live session and request Direct mode on each matching module.
    pub fn connect() -> Result<Self> {
        Self::open(true)
    }
    /// Limit connections to the local OpenRGB server.
    fn open(live: bool) -> Result<Self> {
        let stream = TcpStream::connect(("127.0.0.1", 6742)).map_err(|_| {
            Error::other("Start OpenRGB SDK server on localhost:6742, then press S")
        })?;
        Self::discover(stream, live)
    }
    /// Negotiate protocol v1 and enumerate controller descriptions once.
    fn discover(mut stream: TcpStream, live: bool) -> Result<Self> {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_millis(500)))?;
        // Command 40 negotiates the version. Request v1 descriptions explicitly.
        let v = 1u32.to_le_bytes();
        if word(&mut &ask(&mut stream, 0, 40, &v)?[..])? < 1 {
            return Err(Error::other("Unsupported SDK"));
        }
        send(&mut stream, 0, 50, b"colorful-rgb\0")?;
        let count = word(&mut &ask(&mut stream, 0, 0, &[])?[..])?;
        if count > 128 {
            return Err(Error::other("Too many SDK devices"));
        }
        let mut devices = vec![];
        // Command 1 reads one controller record. Ignore unrelated peripherals.
        for id in 0..count {
            if let Some(n) = dram(&ask(&mut stream, id, 1, &v)?)? {
                devices.push((id, n))
            }
        }
        if devices.is_empty() {
            return Err(Error::other("No ENE DRAM in OpenRGB server"));
        }
        // Command 1100 selects the preferred custom mode only in live sessions.
        if live {
            for &(id, _) in &devices {
                send(&mut stream, id, 1100, &[])?
            }
        }
        Ok(Self { stream, devices })
    }
    /// Return the number of modules currently linked.
    pub fn count(&self) -> usize {
        self.devices.len()
    }
    /// Invalidate cached IDs on disconnect or unsolicited device-list changes.
    pub fn check(&self) -> Result<()> {
        self.stream.set_nonblocking(true)?;
        let status = self.stream.peek(&mut [0; 1]);
        self.stream.set_nonblocking(false)?;
        // WouldBlock means an idle socket. EOF or queued data requires discovery.
        match status {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
            _ => Err(Error::other(
                "SDK disconnected or devices changed. Press S to reconnect.",
            )),
        }
    }
    /// Send command 1050 to each module using the same animation frame.
    pub fn update(&mut self, frame: &[[u8; 3]; 200]) -> Result<()> {
        for &(id, n) in &self.devices {
            send(&mut self.stream, id, 1050, &pixels(frame, n))?
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    // Verify pixel spacing and the SDK header for a ten-LED stick.
    fn sample_first_color_and_scale() {
        let frame = std::array::from_fn(|i| [i as u8, 2, 3]);
        let data = pixels(&frame, 10);
        assert_eq!(&data[..6], &[46, 0, 0, 0, 10, 0]);
        for i in 0..10 {
            assert_eq!(data[6 + 4 * i..10 + 4 * i], [20 * i as u8, 2, 3, 0])
        }
    }
    #[test]
    // Reject incomplete descriptors and skip other device classes.
    fn reject_short_or_unrelated() {
        assert!(dram(&[0; 3]).is_err());
        assert_eq!(dram(&[8, 0, 0, 0, 6, 0, 0, 0]).unwrap(), None);
        assert!(dram(&[11, 0, 0, 0, 1, 0, 0, 0, 9, 0, 0]).is_err());
    }
}

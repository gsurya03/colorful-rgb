//! Linux RGB controller. A shared animation phase drives all linked devices.

mod device;
mod lights;
mod sdk;
mod tune;
use std::{
    fs::File,
    io::{self, IsTerminal, Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
const MODES: [&str; 6] = ["Solid", "Breathing", "Rainbow", "Wave", "Cycle", "Off"];
/// Editable effect, base color, intensity and animation rate.
struct State {
    mode: usize,
    color: [u8; 3],
    light: u8,
    speed: u8,
}
impl Default for State {
    /// Start at quarter brightness in preview to avoid an immediate full-power frame.
    fn default() -> Self {
        Self {
            mode: 0,
            color: [0, 210, 255],
            light: 25,
            speed: 4,
        }
    }
}
/// Interpolate around six hue sectors and wrap the phase at one cycle.
fn wheel(t: f32) -> [u8; 3] {
    let h = t.rem_euclid(1.) * 6.;
    let x = (255. * (1. - (h % 2. - 1.).abs())) as u8;
    match h as u8 {
        0 => [255, x, 0],
        1 => [x, 255, 0],
        2 => [0, 255, x],
        3 => [0, x, 255],
        4 => [x, 0, 255],
        _ => [255, 0, x],
    }
}
impl State {
    /// Render 200 RGB slots using time and normalized position along the strip.
    fn frame(&self, t: f32) -> [[u8; 3]; 200] {
        std::array::from_fn(|i| {
            let p = i as f32 / 200.;
            let mut level = self.light as f32 / 100.;
            // Breathing and wave share an envelope. Only wave offsets it by position.
            let rgb = match self.mode {
                1 | 3 => {
                    level *= 0.52
                        + 0.48
                            * ((t - if self.mode == 3 { p * 3. } else { 0. })
                                * std::f32::consts::TAU)
                                .cos();
                    self.color
                }
                2 => wheel(p + t),
                4 => wheel(t),
                5 => [0; 3],
                _ => self.color,
            };
            rgb.map(|v| (v as f32 * level).round() as u8)
        })
    }
    /// Wrap the effect selection and clamp numeric controls to their ranges.
    fn adjust(&mut self, row: usize, d: i16) {
        let step = |x: u8, s: i16, min: i16, max: i16| (x as i16 + d * s).clamp(min, max) as u8;
        match row {
            0 => self.mode = (self.mode as i16 + d).rem_euclid(6) as usize,
            1..=3 => self.color[row - 1] = step(self.color[row - 1], 5, 0, 255),
            4 => self.light = step(self.light, 5, 0, 100),
            _ => self.speed = step(self.speed, 1, 1, 10),
        }
    }
}
/// Keep the original terminal configuration for restoration on scope exit.
struct Terminal(String);
/// Run stty against the interactive input and capture its saved state.
fn stty(args: &[&str]) -> io::Result<String> {
    let out = Command::new("stty")
        .args(args)
        .stdin(Stdio::inherit())
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other("stty failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().into())
}
impl Drop for Terminal {
    /// Restore cooked input, cursor visibility and the previous screen.
    fn drop(&mut self) {
        let _ = stty(&[&self.0]);
        let _ = write!(io::stdout(), "\x1b[0m\x1b[?25h\x1b[?1049l");
    }
}
/// Run preview or live control. A missing target disables hardware actions.
fn tui(target: Option<device::Target>) -> io::Result<()> {
    // Check both streams before entering raw mode or emitting escape sequences.
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("Use an interactive terminal"));
    }
    let _guard = Terminal(stty(&["-g"])?);
    stty(&["raw", "-echo", "min", "0", "time", "1"])?;
    print!("\x1b[?1049h\x1b[?25l\x1b[2J");
    let mut state = State::default();
    let mut row = 0;
    let mut message = String::new();
    let mut armed = false;
    let mut ram: Option<sdk::Ram> = None;
    let mut gpu: Option<File> = None;
    let mut tested: Option<File> = None;
    let mut last_rgb = None;
    let mut sent = Instant::now() - Duration::from_secs(1);
    // The animation clock advances independently of keyboard repeat speed.
    let mut phase = 0.;
    let mut file: Option<File> = None;
    let mut last = Instant::now();
    let mut prev = None;
    let mut edit: Option<String> = None;
    let mut esc = 0;
    let mut input = io::stdin().lock();
    loop {
        // Integrate elapsed time so speed changes preserve the current phase.
        let now = Instant::now();
        phase = (phase + now.duration_since(last).as_secs_f32() * state.speed as f32 / 16.) % 1.;
        last = now;
        let frame = state.frame(phase);
        // Check for stale SDK IDs even when the displayed color is static.
        if let Some(r) = &ram {
            if let Err(e) = r.check() {
                message = e.to_string();
                ram = None
            }
        }
        // The board owns live playback. Other devices can disconnect independently.
        if let Some(f) = &mut file {
            // Limit bus traffic and suppress repeated writes of identical frames.
            if prev.as_ref() != Some(&frame) && sent.elapsed() >= Duration::from_millis(80) {
                device::send(f, &frame)?;
                // RAM maps the same frame to each module's physical LED count.
                if let Some(r) = &mut ram {
                    if let Err(e) = r.update(&frame) {
                        message = format!("RAM paused: {e}");
                        ram = None
                    }
                }
                // The logo has one color, so it follows the first slot of the pattern.
                if let Some(g) = &mut gpu {
                    if last_rgb != Some(frame[0]) {
                        if let Err(e) = lights::stream(g, frame[0]) {
                            message = format!("GPU paused: {e}");
                            gpu = None
                        } else {
                            last_rgb = Some(frame[0])
                        }
                    }
                }
                prev = Some(frame);
                sent = Instant::now();
            }
        }
        // Show the current output state separately from the requested color.
        let status = if target.is_none() {
            "DEMO"
        } else if file.is_some() {
            "LIVE"
        } else {
            "PREVIEW"
        };
        let path = target
            .as_ref()
            .map(|x| x.path.to_string_lossy().to_string())
            .unwrap_or("virtual".into());
        let [r, g, b] = state.color;
        // Build the whole screen before flushing to reduce redraw flicker.
        let mut ui = format!(
            "\x1b[H\x1b[1;96m  COLORFUL  /  RGB\x1b[0m     {status}   {path}\x1b[K\r\n\r\n  "
        );
        // Compress 200 slots into a 50-column truecolor preview.
        for [r, g, b] in frame.iter().step_by(4) {
            ui += &format!("\x1b[48;2;{r};{g};{b}m ")
        }
        ui += &format!("\x1b[0m\r\n  #{r:02X}{g:02X}{b:02X}    Board headers / 200 slots\r\n\r\n");
        // Render one row per editable control, with numeric values scaled to bars.
        for (i, (label, value, max)) in [
            ("Effect", state.mode as u8, 5),
            ("Red", r, 255),
            ("Green", g, 255),
            ("Blue", b, 255),
            ("Brightness", state.light, 100),
            ("Speed", state.speed, 10),
        ]
        .iter()
        .enumerate()
        {
            let active = if i == row { "\x1b[1;96m  >" } else { "   " };
            let n = *value as usize * 22 / *max as usize;
            let val = if i == 0 {
                format!("< {} >", MODES[state.mode])
            } else {
                format!(
                    "{}{}  {:3}{}",
                    "━".repeat(n),
                    "·".repeat(22 - n),
                    value,
                    if i == 4 { "%" } else { "" }
                )
            };
            ui += &format!("{active} {label:12} {val}\x1b[0m\x1b[K\r\n")
        }
        ui += "\r\n  ↑↓ Select   ←→ Change   1–6 Effect   X Hex\r\n";
        ui += if target.is_none() {
            "  Demo only   Q Quit"
        } else {
            "  S Sync fans + RAM   Enter Stop / fans only   O Off   Q Quit\r\n  G GPU test / unlink   R RAM solid   T Tuning"
        };
        ui += &format!(
            "\x1b[K\r\n  Fans {}    RAM {}    GPU {}\x1b[K\r\n  ",
            if file.is_some() { "LIVE" } else { "-" },
            ram.as_ref()
                .map(|r| format!("x{} LIVE", r.count()))
                .unwrap_or("-".into()),
            if gpu.is_some() {
                "LIVE"
            } else if tested.is_some() {
                "Red test • Y link / N cancel"
            } else {
                "-"
            }
        );

        // Reserve the status line for color input or live playback guidance.
        if let Some(hex) = &edit {
            ui += &format!("Hex #{hex}_   Enter accept / Esc cancel")
        } else if file.is_some() {
            ui += "One clock • Quit freezes the last frame."
        } else {
            ui += "No writes. Preview shows desired output."
        }
        // Keep command errors on a single line and strip terminal control bytes.
        if !message.is_empty() {
            ui += &format!(
                "\r\n  {}",
                message
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(76)
                    .collect::<String>()
            )
        }
        print!("{ui}\x1b[J");
        io::stdout().flush()?;
        let mut buf = [0; 1];
        // A raw-mode timeout advances animation without waiting for a keystroke.
        if input.read(&mut buf)? == 0 {
            esc = 0;
            continue;
        }
        let k = buf[0];
        if k == 3 {
            return Ok(());
        }
        // Hex editing consumes keystrokes before the global shortcuts can see them.
        if let Some(h) = &mut edit {
            match k {
                27 => edit = None,
                8 | 127 => {
                    h.pop();
                }
                13 | 10 if h.len() == 6 => {
                    state.color = parse(h)?;
                    state.mode = 0;
                    edit = None
                }
                _ if k.is_ascii_hexdigit() && h.len() < 6 => h.push(k as char),
                _ => {}
            }
            continue;
        }
        // Decode arrow escape sequences one byte at a time.
        if k == 27 {
            esc = 1;
            continue;
        }
        if esc == 1 && (k == 91 || k == 79) {
            esc = 2;
            continue;
        }
        // Translate both cursor key encodings into the same navigation actions.
        let key = if esc == 2 {
            match k {
                65 => b'k',
                66 => b'j',
                67 => b'l',
                68 => b'h',
                _ => 0,
            }
        } else {
            k.to_ascii_lowercase()
        };
        esc = 0;
        let confirmed = armed;
        armed = false;
        message.clear();
        // Static RAM writes use the selected base color and brightness.
        let rgb = if state.mode == 5 {
            [0; 3]
        } else {
            state
                .color
                .map(|v| ((v as u16 * state.light as u16 + 50) / 100) as u8)
        };
        // Only an immediate Y after the red test may enable GPU streaming.
        if key != b'y' {
            tested = None
        }
        match key {
            // Start the board first so it stays live if the SDK is unavailable.
            b's' if target.is_some() => {
                if ram.is_some() {
                    ram = None;
                    message = "RAM paused on last frame. S to reconnect.".into()
                } else {
                    if file.is_none() {
                        file = Some(target.as_ref().unwrap().open()?)
                    }
                    match sdk::Ram::connect() {
                        Ok(r) => {
                            ram = Some(r);
                            prev = None
                        }
                        Err(e) => message = format!("RAM: {e}"),
                    }
                }
            }
            // Avoid switching RAM to Static while the SDK owns its Direct mode.
            b'r' if target.is_some() => {
                if ram.is_some() {
                    message = "RAM already linked. Use 1 for solid.".into()
                } else {
                    message = match lights::ram(Some(rgb)) {
                        Ok(()) => "RAM solid sent".into(),
                        Err(e) => e.to_string(),
                    };
                    print!("\x1b[2J")
                }
            }
            // A linked GPU disconnects immediately. A new test requires two presses.
            b'g' if target.is_some() => {
                if gpu.take().is_some() {
                    message = "GPU unlinked; last color retained.".into()
                } else if file.is_none() {
                    message = "Press S or Enter first.".into()
                } else if confirmed {
                    // Keep the tested handle so linking cannot accidentally reopen another bus.
                    match lights::begin_gpu().and_then(|mut f| {
                        lights::stream(&mut f, [60, 0, 0])?;
                        Ok(f)
                    }) {
                        Ok(f) => {
                            tested = Some(f);
                            message =
                                "Did the GPU turn dim red? Y only if it did. N cancels.".into()
                        }
                        Err(e) => message = format!("GPU test failed: {e}"),
                    }
                } else {
                    armed = true;
                    message = "Experimental I2C write. G again to test dim red on GPU.".into()
                }
            }
            // Invalidate both caches so the new device receives a static frame too.
            b'y' if tested.is_some() => {
                gpu = tested.take();
                prev = None;
                last_rgb = None
            }
            // Restore normal stdin before the line-oriented tuning menu runs.
            b't' if target.is_some() => {
                drop(input);
                drop(_guard);
                return tune::menu();
            }
            b'q' => return Ok(()),
            b'j' => row = (row + 1) % 6,
            b'k' => row = (row + 5) % 6,
            b'h' | b'-' => state.adjust(row, -1),
            b'l' | b'+' => state.adjust(row, 1),
            b'x' => edit = Some(String::new()),
            b'o' => state.mode = 5,
            b'1'..=b'6' => state.mode = (key - 49) as usize,
            13 | 10 => {
                // Enter resets optional links and toggles the motherboard stream.
                if let Some(dev) = &target {
                    ram = None;
                    gpu = None;
                    file = if file.is_some() {
                        None
                    } else {
                        Some(dev.open()?)
                    };
                    prev = None
                }
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(12));
    }
}
/// Validate exactly six hexadecimal characters before extracting RGB bytes.
fn parse(s: &str) -> io::Result<[u8; 3]> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::Error::other("Expected RRGGBB"));
    }
    let b = u32::from_str_radix(s, 16).unwrap().to_be_bytes();
    Ok([b[1], b[2], b[3]])
}
/// Dispatch diagnostics separately from commands that change hardware.
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => tui(Some(device::detect()?)),
        ["tune"] => tune::menu(),
        ["--gpu-bus"] => {
            println!("{}", lights::bus(&lights::pci()?)?);
            Ok(())
        }
        ["--ram-check"] => {
            let r = sdk::Ram::inspect()?;
            println!("Direct-capable ENE RAM modules: {r}");
            Ok(())
        }
        ["--info"] => {
            tune::info();
            lights::ram(None)
        }
        ["ram", hex] => lights::ram(Some(parse(hex)?)),
        ["gpu-test", hex] => {
            // Require explicit consent before the experimental I²C handshake.
            let rgb = parse(hex)?;
            println!("Experimental GPU I2C write. Type GPU to try the handshake and color.");
            let mut line = String::new();
            io::stdin().read_line(&mut line)?;
            if line.trim() != "GPU" {
                return Err(io::Error::other("Cancelled"));
            }
            lights::gpu(rgb)
        }
        ["--demo"] => tui(None),
        ["--check"] => device::detect().map(|_| ()),
        ["--help"] | ["-h"] => {
            println!("colorful-rgb [--demo | --check | --info | --ram-check | --gpu-bus | tune | ram RRGGBB | gpu-test RRGGBB | off | set RRGGBB [0-100]]");
            Ok(())
        }
        ["off"] | ["set", _] | ["set", _, _] => {
            // One-shot board commands use full brightness unless a percentage is given.
            let mut s = State::default();
            if args.len() == 1 {
                s.mode = 5
            } else {
                s.color = parse(&args[1])?;
                s.light = args
                    .get(2)
                    .map_or(Some(100), |x| x.parse::<u8>().ok())
                    .filter(|x| *x <= 100)
                    .ok_or(io::Error::other("Brightness must be 0-100"))?
            }
            device::send(&mut device::detect()?.open()?, &s.frame(0.))
        }
        _ => Err(io::Error::other("Invalid arguments. Try --help")),
    }
}
#[test]
// Check hex decoding, animated output and both ways to request darkness.
fn colors() {
    assert_eq!(parse("#00aAFF").unwrap(), [0, 170, 255]);
    assert!(parse("zzzzzz").is_err());
    let mut s = State::default();
    s.mode = 5;
    assert_eq!(s.frame(0.), [[0; 3]; 200]);
    s.mode = 2;
    assert_ne!(s.frame(0.), s.frame(0.5));
    s.light = 0;
    assert_eq!(s.frame(0.), [[0; 3]; 200]);
}

//! First-run access setup for the already matched motherboard interface.
//! Only the rule installer runs under sudo. The controller never runs as root.
use crate::device;
use std::{
    fs,
    io::{self, Error, ErrorKind, IsTerminal, Write},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

const DEST: &str = "/etc/udev/rules.d/70-colorful-rgb.rules";
const RULE: &str = include_str!("../70-colorful-rgb.rules");

// Only fixed commands run in the privileged process. Pass the compiled rule and
// validated sysfs basename as quoted data, never as interpolated shell code.
// A hard link creates the final path atomically without replacing another file.
const INSTALL: &str = r#"
set -eu
PATH=/usr/bin:/bin
export PATH
dir=/etc/udev/rules.d
dest="$dir/70-colorful-rgb.rules"
if [ "$1" = install ]; then
    mkdir -p "$dir"
    tmp=$(mktemp "$dir/.colorful-rgb.XXXXXXXX")
    trap 'rm -f -- "$tmp"' EXIT
    printf '%s' "$2" > "$tmp"
    chmod 0644 "$tmp"
    ln -T -- "$tmp" "$dest"
fi
udevadm control --reload-rules
udevadm trigger --action=add --subsystem-match=hidraw --sysname-match="$3" --settle
"#;

fn node(path: &Path) -> io::Result<&str> {
    let name = path.file_name().and_then(|x| x.to_str()).unwrap_or("");
    if let Some(digits) = name.strip_prefix("hidraw") {
        if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
            return Ok(name);
        }
    }
    Err(Error::other("Invalid hidraw device name"))
}

// Accept the earlier manual installation, which omitted the header comment.
fn matches_rule(s: &str) -> bool {
    let lines = |line: &&str| !line.is_empty() && !line.starts_with('#');
    s.lines()
        .map(str::trim)
        .filter(lines)
        .eq(RULE.lines().map(str::trim).filter(lines))
}
fn installed(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
        Ok(meta) if meta.is_file() && matches_rule(&fs::read_to_string(path)?) => Ok(true),
        _ => Err(Error::other(format!(
            "{} is a different rule or symlink. Left unchanged. Review it before setup.",
            path.display()
        ))),
    }
}

fn consent(existing: bool) -> io::Result<bool> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(Error::other(
            "Setup needs an interactive terminal. Run colorful-rgb --setup there.",
        ));
    }
    let verb = if existing { "Reload" } else { "Install" };
    eprintln!("{verb} {DEST} with sudo?\nThis grants the active local desktop session access to Colorful 2f4c:1000 interface 02 and refreshes that device.");
    eprint!("Continue? [y/N] ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}
fn elevate(existing: bool, name: &str) -> io::Result<()> {
    // sudo owns password input, cached authentication and its retry policy.
    let status = Command::new("/usr/bin/sudo")
        .args([
            "--",
            "/bin/sh",
            "-c",
            INSTALL,
            "colorful-rgb",
            if existing { "reload" } else { "install" },
            RULE,
            name,
        ])
        .status()
        .map_err(|e| Error::other(format!("Could not start sudo: {e}")))?;
    if !status.success() {
        return Err(Error::other(
            "Setup stopped. Check sudo and udev output. Run colorful-rgb --setup to retry.",
        ));
    }
    Ok(())
}

// Successful interactive setup can race the seat ACL update. Retry only
// permission errors and never repeat sudo within this operation.
fn ensure<T>(
    explicit: bool,
    mut open: impl FnMut() -> io::Result<T>,
    exists: impl FnOnce() -> io::Result<bool>,
    ask: impl FnOnce(bool) -> io::Result<bool>,
    install: impl FnOnce(bool) -> io::Result<()>,
    pause: impl Fn(),
) -> io::Result<T> {
    let first = open();
    match &first {
        Ok(_) if !explicit => return first,
        Err(e) if e.kind() != ErrorKind::PermissionDenied => return first,
        _ => {}
    }
    let existing = exists()?;
    if existing && first.is_ok() {
        return first;
    }
    let denied="Rule installed but access is still denied. Check your active local session, log out and back in or reboot, then run colorful-rgb --check.";
    if existing && !explicit {
        return Err(Error::other(format!(
            "{denied} To reload it now run colorful-rgb --setup."
        )));
    }
    drop(first);
    if !ask(existing)? {
        return Err(Error::other(
            "Setup cancelled. No changes made. Use --demo for preview.",
        ));
    }
    install(existing)?;
    for attempt in 0..=20 {
        match open() {
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                if attempt == 20 {
                    return Err(Error::new(ErrorKind::PermissionDenied, denied));
                }
                pause()
            }
            result => return result,
        }
    }
    unreachable!()
}
pub fn prepare(target: &device::Target, explicit: bool) -> io::Result<fs::File> {
    let name = node(&target.path)?;
    ensure(
        explicit,
        || target.open(),
        || installed(Path::new(DEST)),
        consent,
        |existing| elevate(existing, name),
        || thread::sleep(Duration::from_millis(100)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    fn denied() -> io::Result<()> {
        Err(ErrorKind::PermissionDenied.into())
    }
    #[test]
    fn allowed_skips_setup() {
        ensure(
            false,
            || Ok(()),
            || panic!(),
            |_| panic!(),
            |_| panic!(),
            || panic!(),
        )
        .unwrap()
    }
    #[test]
    fn explicit_setup_handles_temporary_acl() {
        ensure(
            true,
            || Ok(()),
            || Ok(false),
            |exists| Ok(!exists),
            |exists| {
                assert!(!exists);
                Ok(())
            },
            || panic!(),
        )
        .unwrap();
        ensure(
            true,
            || Ok(()),
            || Ok(true),
            |_| panic!(),
            |_| panic!(),
            || panic!(),
        )
        .unwrap()
    }
    #[test]
    fn cancel_never_elevates() {
        assert!(ensure(
            false,
            denied,
            || Ok(false),
            |_| Ok(false),
            |_| panic!(),
            || panic!()
        )
        .is_err())
    }
    #[test]
    fn retry_after_one_install() {
        let attempt = Cell::new(0);
        ensure(
            false,
            || {
                attempt.set(attempt.get() + 1);
                if attempt.get() < 4 {
                    denied()
                } else {
                    Ok(())
                }
            },
            || Ok(false),
            |_| Ok(true),
            |existing| {
                assert!(!existing);
                Ok(())
            },
            || {},
        )
        .unwrap();
        assert_eq!(attempt.get(), 4)
    }
    #[test]
    fn no_prompt_loop_or_unrelated_errors() {
        assert!(ensure(
            false,
            denied,
            || Ok(true),
            |_| panic!(),
            |_| panic!(),
            || panic!()
        )
        .is_err());
        assert!(ensure(
            false,
            || Err::<(), _>(ErrorKind::NotFound.into()),
            || panic!(),
            |_| panic!(),
            |_| panic!(),
            || panic!()
        )
        .is_err());
        assert!(ensure(
            true,
            denied,
            || Ok(true),
            |_| Ok(true),
            |exists| {
                assert!(exists);
                Ok(())
            },
            || {}
        )
        .is_err())
    }
    #[test]
    fn failed_sudo_stops_retry() {
        assert!(ensure(
            false,
            denied,
            || Ok(false),
            |_| Ok(true),
            |_| Err(Error::other("sudo failed")),
            || panic!()
        )
        .is_err())
    }
    #[test]
    fn exact_rule_and_node() {
        assert!(matches_rule(RULE));
        assert!(matches_rule(RULE.split_once('\n').unwrap().1));
        assert!(!matches_rule(&RULE.replace("02", "01")));
        assert_eq!(node(Path::new("/dev/hidraw12")).unwrap(), "hidraw12");
        assert!(node(Path::new("/dev/hidraw*")).is_err())
    }
}

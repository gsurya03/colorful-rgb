//! Regression checks for the removed experimental GPU entry point.
use std::process::{Command, Stdio};

#[test]
fn legacy_gpu_test_rejects_without_prompt_or_device_access() {
    for args in [
        vec!["gpu-test"],
        vec!["gpu-test", "400000"],
        vec!["gpu-test", "invalid"],
        vec!["gpu-test", "400000", "extra"],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_colorful-rgb"))
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("run the CLI without interactive input");
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("GPU RGB disabled"));
        assert!(result.stdout.is_empty(), "no legacy hardware prompt");
    }
}

#[test]
fn version_reports_release() {
    let result = Command::new(env!("CARGO_BIN_EXE_colorful-rgb"))
        .arg("--version")
        .output()
        .expect("run version");
    assert!(result.status.success());
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        concat!("colorful-rgb ", env!("CARGO_PKG_VERSION"))
    );
}

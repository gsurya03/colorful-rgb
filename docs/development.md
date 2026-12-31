# Development guide

## Frame lifecycle

1. The terminal loop advances the animation phase using elapsed time. Before entering raw mode, the TUI checks board access without sending frames. Demo mode skips discovery.
2. The board receives ten reports of 20 RGB triples, then a commit report. Each report includes a leading zero for Linux hidraw. A short write stops delivery.
3. The SDK client samples slot floor(i × 200 / n) for LED i on each n-LED module. It selects Direct mode once per connection.
4. RAM errors detach that output. Loss of the primary board stops playback. GPU RGB is disabled and not part of the frame lifecycle.

## Source map

| File | Responsibility |
| --- | --- |
| [main.rs](../src/main.rs) | CLI, terminal restoration, input state and effect rendering |
| [device.rs](../src/device.rs) | HID descriptor checks, sysfs identity and board framing |
| [permissions.rs](../src/permissions.rs) | Consent, non-overwriting udev setup and bounded write-access retries |
| [sdk.rs](../src/sdk.rs) | OpenRGB protocol v1, discovery and LED updates |
| [lights.rs](../src/lights.rs) | Static RAM commands and read-only PCI/adapter diagnostics |
| [tune.rs](../src/tune.rs) | NVML ABI, readback and ZenSMU launch |

## Verify a change

```sh
cargo fmt --all -- --check
cargo test --locked --offline
cargo build --release --locked --offline
cargo doc --no-deps --document-private-items --locked --offline
```

Tests use byte arrays, temporary directories and CLI subprocesses. The legacy GPU command must reject without prompting, regardless of arguments. They cover HID selection, packet layout, SDK parsing, resampling, colors and NVML structure size. They do not prove physical compatibility.

For manual testing, start in demo mode and verify that the terminal restores on exit. Then test board output at low brightness. With RAM linked, stop the SDK server and check that fans continue. Restart the server and reconnect with S. Do not run legacy GPU RGB tests. Never run tuning commands as part of lighting tests.

Use [Conventional Commits](https://www.conventionalcommits.org/) with a scope where helpful, for example `fix(sdk): reject truncated controller descriptions`. Keep generated executables, release checksums and Cargo build artifacts out of Git.

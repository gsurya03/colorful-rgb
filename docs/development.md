# Development guide

## Frame lifecycle

1. The terminal loop advances the animation phase using elapsed time. It renders a preview without opening devices until the user selects an output.
2. The board receives ten reports of 20 RGB triples, then a commit report. Each report includes a leading zero for Linux hidraw. A short write stops delivery.
3. The SDK client samples slot floor(i × 200 / n) for LED i on each n-LED module. It selects Direct mode once per connection.
4. The linked GPU receives the first slot only when that color changes. RAM or GPU errors detach that output. Loss of the primary board stops playback.

## Source map

| File | Responsibility |
| --- | --- |
| [main.rs](../src/main.rs) | CLI, terminal restoration, input state and effect rendering |
| [device.rs](../src/device.rs) | HID descriptor checks, sysfs identity and board framing |
| [sdk.rs](../src/sdk.rs) | OpenRGB protocol v1, discovery and LED updates |
| [lights.rs](../src/lights.rs) | Static RAM commands, PCI matching and GPU packets |
| [tune.rs](../src/tune.rs) | NVML ABI, readback and ZenSMU launch |

## Verify a change

```sh
cargo fmt --all -- --check
cargo test --locked --offline
cargo build --release --locked --offline
cargo doc --no-deps --document-private-items --locked --offline
```

Tests use byte arrays and temporary directories. They cover HID selection, packet layout, SDK parsing, resampling, colors and NVML structure size. They do not prove physical compatibility.

For manual testing, start in demo mode and verify that the terminal restores on exit. Then test board output at low brightness. With RAM linked, stop the SDK server and check that fans continue. Restart the server and reconnect with S. Treat the GPU procedure as optional. Never run tuning commands as part of lighting tests.

Use [Conventional Commits](https://www.conventionalcommits.org/) with a scope where helpful, for example `fix(sdk): reject truncated controller descriptions`. Keep generated executables, release checksums and Cargo build artifacts out of Git.

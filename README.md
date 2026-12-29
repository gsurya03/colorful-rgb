# colorful-rgb

Control Colorful motherboard lighting, ENE memory and an experimental GPU logo from one Linux terminal. The Rust app renders a shared animation and sends each device the colors it can display. It controls LEDs only on the fan headers. It does not set fan speed.

## Hardware status

| Output | Interface | Evidence |
| --- | --- | --- |
| BATTLE-AX B850M-PLUS WIFI | USB 2f4c:1000, HID interface 02 | Fan lighting confirmed on one system |
| ENE DRAM | OpenRGB SDK on localhost, Direct mode | Two modules detected on the target system. Streaming tested in simulation |
| BATTLE-AX RTX 5060 Ti | PCI 10de:2d04, subsystem 7377:2100 | Experimental I²C protocol. Physical operation unverified |

Other controllers are outside the current detection rules. See [hardware notes](docs/hardware.md) before trying the GPU or performance controls.

## Build and preview

Use x86-64 Linux, Rust 1.74 or later, Cargo, a C linker and GNU stty. The project has no third-party Rust dependencies. On Arch Linux, install missing tools with `sudo pacman -S --needed rust gcc coreutils` if you do not already use rustup.

From the repository root, run

```sh
cargo build --release --locked --offline
./target/release/colorful-rgb --demo
```

Demo mode never opens the hardware. Use a truecolor terminal at least 82 columns wide and 20 rows high. Press **Q** to exit. For the shorter commands below, install the binary in a directory on your PATH.

```sh
install -Dm755 target/release/colorful-rgb ~/.local/bin/colorful-rgb
colorful-rgb --check
```

Look for a single MATCH on interface 02. The hidraw number can change between boots. If the device matches but opening it fails, follow [Linux permissions](docs/hardware.md#motherboard-access).

## Sync the fans and RAM

Install OpenRGB if needed. Start its SDK server in a separate terminal unless a local instance is already running.

```sh
openrgb --server --server-host 127.0.0.1
```

With the server running, check the number of compatible modules and launch the TUI.

```sh
colorful-rgb --ram-check
colorful-rgb
```

Press **S**, check the live indicators, then press **5** for a uniform color cycle or **3** for a moving rainbow. Each RAM stick samples the same 200-slot pattern. The optional GPU logo tracks the first color. Keep the terminal open during animation.

| Key | Action |
| --- | --- |
| Enter | Start fans from preview or stop all live streams |
| S | Start fans and RAM, unlink RAM, or reconnect after server loss |
| 1 through 6 | Solid, breathing, rainbow, wave, cycle, off |
| Arrow keys or H J K L | Select a row and adjust its value |
| X | Type six hexadecimal digits, then Enter to accept or Esc to cancel |
| R | Send the base color once to unlinked RAM using OpenRGB CLI |
| G twice | Attempt the [experimental GPU test](docs/hardware.md#experimental-gpu-lighting) while live |
| Y / N | Link the tested GPU or cancel. G unlinks a live GPU |
| T | Leave lighting for the optional tuning menu |
| O | Select black. In preview, start output to send it |
| Q / Ctrl+C | Quit and leave the last transmitted frame |

Stopping output does not restore earlier colors. To darken all linked lights, press **O** while live and wait for a frame before quitting.

## Command reference

| Command | Effect |
| --- | --- |
| `colorful-rgb --demo` | Preview effects without hardware |
| `colorful-rgb --check` | Inspect motherboard USB descriptors |
| `colorful-rgb --info` | Show CPU, GPU, tuning capabilities and OpenRGB inventory |
| `colorful-rgb --ram-check` | Count compatible SDK devices without changing modes |
| `colorful-rgb --gpu-bus` | Print the selected I²C path without a handshake |
| `colorful-rgb set 00FFFF 25` | Set board lighting at 25 percent. Omitting brightness uses 100 percent |
| `colorful-rgb off` | Turn off board LEDs only |
| `colorful-rgb ram FF6600` | Send a static color to all ENE DRAM devices |
| `colorful-rgb gpu-test 400000` | Prompt before an experimental GPU transaction |
| `colorful-rgb tune` | Open the performance menu |

## Development

See [architecture and verification](docs/development.md) for module boundaries, offline checks and the hardware test plan. Include the app version, hardware IDs, effect and exact error when reporting an issue. Remove personal details from logs.

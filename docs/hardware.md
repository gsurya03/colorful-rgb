# Hardware and troubleshooting

## Motherboard access

Run `colorful-rgb` as the active local desktop user. On permission denial the TUI, `set` and `off` offer interactive setup before sending any colors. A standalone release binary includes the rule. No source checkout is needed.

- Review the destination and approve with **Y**. Only the setup command runs under sudo. Sudo handles authentication, so cached credentials may skip the password prompt.
- Setup installs `/etc/udev/rules.d/70-colorful-rgb.rules` without overwriting existing files or symlinks. The rule uses uaccess for USB 2f4c:1000, HID interface 02. It grants no GPU or I²C access.
- The helper reloads udev, triggers only the matched hidraw node and retries access for about two seconds. Launches with working access skip setup. Declining leaves the system untouched.
- Run `colorful-rgb --setup` if temporary permissions hide a missing rule or to refresh a matching rule after a failed reload. A conflicting file must be reviewed manually. Noninteractive sessions never request setup.
- If access is still denied, confirm you have an active local logind session, then log out and back in or reboot and run `colorful-rgb --check`. No MATCH means discovery failed. Check `lsusb -d 2f4c:1000` first.
- To undo installation, remove only the installed rule after verifying its contents and reboot. Existing manual ACLs are independent.

## RAM troubleshooting

Check that the OpenRGB server on 127.0.0.1 port 6742 lists ENE DRAM modules in Direct mode or offers that mode. Close competing effects. If the device list changes, the app drops the RAM session to avoid stale indices. Press S to reconnect. R uses a separate Static mode and can pause animation during discovery.

## GPU RGB status

GPU RGB is disabled since v0.3.1. The previous experimental red test wrote to an unverified GPU controller even before linking. Do not run that test or the old one-shot GPU command in v0.3.0. This release removes the write implementation, rejects the legacy command and displays disabled status in the TUI. The `--gpu-bus` diagnostic only reads sysfs to identify a potential adapter; it does not open an I²C device. No GPU bus permissions are needed for fan/RAM synchronization.

## Optional performance controls

Save work before tuning. Unstable values can cause crashes and data loss. Driver limits are not stability guarantees. Changes do not automatically roll back on exit. Record the initial settings.

- The NVIDIA driver must expose NVML and permit the requested operation. Use `core` or `memory` followed by a signed integer offset in MHz, or `power` followed by an integer watt limit. Type APPLY to confirm a single change. Readback verifies driver acceptance only. Direct GPU voltage control is unavailable.
- To request stock settings, submit `core 0`, `memory 0` and `power default` separately. These may differ from your initial values.
- The `cpu` command launches `sudo /usr/bin/zensmu top`. Check [ZenSMU](https://github.com/brauliobo/zensmu) support for the exact CPU, firmware and kernel module first. CPU controls are external to this project.

## Protocol references

- [Colorful motherboard frame format on a related Z890 board](https://blog.dimeta.top/archives/cong-igame-center-dao-linux-colorful-cvn-z890-ark-frozen-rgb-kong-zhi-qi-ni-xiang-yu-qt-kong-zhi-tai-shi-xian)
- [OpenRGB SDK implementation](https://github.com/CalcProgrammer1/OpenRGB/blob/master/NetworkServer.cpp)
- [NVIDIA Management Library](https://docs.nvidia.com/deploy/nvml-api/)

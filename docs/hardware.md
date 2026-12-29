# Hardware and troubleshooting

## Motherboard access

Run the TUI as your desktop user. If a matched board returns permission denied, install the supplied rule from the repository root and reboot.

```sh
sudo install -Dm644 70-colorful-rgb.rules /etc/udev/rules.d/70-colorful-rgb.rules
sudo udevadm control --reload-rules
```

The rule grants the active local session access to interface 02 of USB 2f4c:1000. Remove the installed rule and reboot to undo the change. If no interface matches, inspect `lsusb -d 2f4c:1000` and `colorful-rgb --check`. Changing permissions cannot fix a descriptor mismatch.

## RAM troubleshooting

Check that the OpenRGB server on 127.0.0.1 port 6742 lists ENE DRAM modules in Direct mode or offers that mode. Close competing effects. If the device list changes, the app drops the RAM session to avoid stale indices. Press S to reconnect. R uses a separate Static mode and can pause animation during discovery.

## GPU RGB status

GPU RGB is disabled in v0.3.1. The previous experimental red test wrote to an unverified GPU controller even before linking. Do not run that test or the old one-shot GPU command in v0.3.0. This release removes the write implementation, rejects the legacy command and displays disabled status in the TUI. The `--gpu-bus` diagnostic only reads sysfs to identify a potential adapter; it does not open an I²C device. No GPU bus permissions are needed for fan/RAM synchronization.

## Optional performance controls

Save work before tuning. Unstable values can cause crashes and data loss. Driver limits are not stability guarantees. Changes do not automatically roll back on exit. Record the initial settings.

- The NVIDIA driver must expose NVML and permit the requested operation. Use `core` or `memory` followed by a signed integer offset in MHz, or `power` followed by an integer watt limit. Type APPLY to confirm a single change. Readback verifies driver acceptance only. Direct GPU voltage control is unavailable.
- To request stock settings, submit `core 0`, `memory 0` and `power default` separately. These may differ from your initial values.
- The `cpu` command launches `sudo /usr/bin/zensmu top`. Check [ZenSMU](https://github.com/brauliobo/zensmu) support for the exact CPU, firmware and kernel module first. CPU controls are external to this project.

## Protocol references

- [Colorful motherboard frame format on a related Z890 board](https://blog.dimeta.top/archives/cong-igame-center-dao-linux-colorful-cvn-z890-ark-frozen-rgb-kong-zhi-qi-ni-xiang-yu-qt-kong-zhi-tai-shi-xian)
- [OpenRGB SDK implementation](https://github.com/CalcProgrammer1/OpenRGB/blob/master/NetworkServer.cpp)
- [NVIDIA Management Library](https://docs.nvidia.com/deploy/nvml-api/)

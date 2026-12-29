# colorful-rgb v0.3.1

A targeted safety update for Linux x86-64.

- Removed the experimental GPU RGB I²C write implementation. Both the legacy G/Y controls and the gpu-test command now refuse to activate GPU lighting.
- Retained the Colorful fan-header lighting controller, one-clock ENE RAM sync over OpenRGB, demo mode and static RAM colors.
- Retained read-only GPU adapter diagnostics and the separate, explicitly optional performance menu. No tuning is needed for lighting.
- Added CLI regression tests for the disabled entry point and version reporting.

The fan/RAM paths have software and simulation coverage. This release has not been verified on physical RAM or GPU hardware. It does not support GPU RGB.

## Notice for the v0.3.0 release

**Do not use the experimental GPU RGB test in v0.3.0.** The first G/G or gpu-test action sends an actual write using an unverified hardware protocol. Do not grant I²C access for it. Switch to v0.3.1 for fan and RAM lighting. This notice does not establish any hardware damage; the update removes a known unverified write path.

# macOS internals notes

What agents have learned about how macOS works, kept for later development: IPC protocols, private symbol ABIs, startup order, undocumented behavior.

Add one file per topic, named after the topic (`iosurface.md`), and list it under [Notes](#notes). Extend or correct an existing note instead of starting a second one.

In each note:

- Name the macOS build it applies to (for example `20G1443`).
- Say how you know each fact, with a tag:
  - **[run]** observed in a run. Ours are on Darling, so a fact may not hold on real macOS.
  - **[mac]** observed on real macOS, the Big Sur reference VM (for example with DTrace or `CGWindowListCopyWindowInfo`).
  - **[binary]** read from Apple's binary.
  - **[inferred]** our conclusion, not yet checked.
- Summarize in your own words. No Apple code, disassembly or decompiler listings, raw logs or credentials.

Plans belong in [`ROADMAP.md`](../../ROADMAP.md) and current state in [`HANDOFF.md`](../../HANDOFF.md).

## Notes

| Note | Covers |
| --- | --- |
| [Dyld shared cache](dyld-shared-cache.md) | Mapping the cache, picking images, protected segments |
| [App startup](app-startup.md) | What an AppKit app needs before its first window |
| [LaunchServices](launch-services.md) | `launchservicesd`, `lsd`, front app, icons |
| [RunningBoard](runningboard.md) | XPC messages for launching and watching apps |
| [SkyLight windows](skylight-windows.md) | Windows, surfaces, layer contexts, display, Spaces |
| [Events and menus](events-and-menus.md) | Input, activation, menu bar, status items |
| [Finder and Dock](finder-and-dock.md) | Behavior specific to the two shell apps |
| [IOSurface and IOKit](iosurface-and-iokit.md) | Surface, GPU and HID user clients |
| [WindowServer](windowserver.md) | What Apple's server needs, from the spike |
| [WindowServer's Mach protocol](windowserver-mig.md) | Message table, connecting, and what Apple's SkyLight asks the server |
| [Mach messages](mach-messages.md) | Which out-of-line regions `mach_msg_destroy` leaves mapped |
| [Unix sockets](unix-sockets.md) | `shutdown` that does not wake a `read`, and miscounts in `/dev/fd`, both seen on the host Mac |
| [Darling gaps](darling-gaps.md) | What Apple's binaries expect and Darling lacks |

The message layouts of WindowServer's Mach protocol, routine by routine, are in the [protocol reference](../reference/windowserver-mig.md).

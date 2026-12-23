# Wayland, IPC and shared-memory contract

What the compositor and its socket clients must agree on: the pinned build of our own SkyLight, and the readback library beside Apple's SkyLight. Apple's SkyLight itself speaks [Mach messages](reference/windowserver-mig.md). Which process owns which state is in [AGENTS.md](../AGENTS.md#wayland--ipc--shm-contract).

- **64-byte `Frame`**: Little-endian, `magic = 0x41515541U`, with compile-time size and alignment asserts. The compositor and the [layer readback library](../crates/layer-readback/src/lib.rs) use [`sugarplum-protocol`](../crates/protocol/src/frame.rs). The pinned build of our own SkyLight ([`build-legacy-skylight.sh`](../scripts/build-legacy-skylight.sh)) has that crate as of commit `1dfc727` compiled in, so do not change or remove a message, wire layout, runtime path or file name it uses until the last runner is off it ([goal 27](roadmap-backlog.md#27-apples-skylight-as-the-client)).
- **Socket & SHM path mapping across Darling chroot**:
  - Resolve every runtime path through [`sugarplum_models::paths`](../crates/models/src/paths.rs); everything shared is under host `/tmp/sugarplum/` (mode 1777).
  - Host Linux `/tmp/sugarplum/windowserver.sock` <-> Darling `/Volumes/SystemRoot/tmp/sugarplum/windowserver.sock`.
  - Window buffers are `surfaces/<pid>-<wid>.shm`, debug pixel dumps `dumps/<wid>.bgra` and our own SkyLight's logs `logs/skylight-<pid>.log` in the same directory.
  - Note: Darling's `/tmp` resolves inside the prefix at `$DPREFIX/private/tmp`, whereas `/Volumes/SystemRoot/tmp` accesses host Linux `/tmp` directly.
- **Pixel format**: `CGBitmapContextCreate(..., 8, w * 4, srgb, 0x2002)` (`kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`) = Wayland `Fourcc::Argb8888`. `winit` GLES framebuffer compositing uses `Transform::Flipped180` in `renderer.render(...)` so `(0, 0)` maps top-left.
- **QuartzCore readback**: `SLSSetWindowLayerContext(cid, wid, CAContext *)` passes an Objective-C `CAContext *` directly; software readback renders `[[ca_ctx layer] renderInContext:cg_ctx]` with a thread-local reentrancy guard in the readback library's [`readback.rs`](../crates/layer-readback/src/readback.rs). The pinned SkyLight does the same.

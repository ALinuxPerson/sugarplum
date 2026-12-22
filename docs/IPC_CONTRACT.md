# Wayland, IPC and shared-memory contract

What SkyLight and the compositor must agree on. Which process owns which state is in [AGENTS.md](../AGENTS.md#wayland--ipc--shm-contract).

- **64-byte `Frame`**: Little-endian, `magic = 0x41515541U`, with compile-time size and alignment asserts. SkyLight and the compositor both use [`sugarplum-protocol`](../crates/protocol/src/frame.rs).
- **Socket & SHM path mapping across Darling chroot**:
  - Resolve every runtime path through [`sugarplum_models::paths`](../crates/models/src/paths.rs); everything shared is under host `/tmp/sugarplum/` (mode 1777).
  - Host Linux `/tmp/sugarplum/windowserver.sock` <-> Darling `/Volumes/SystemRoot/tmp/sugarplum/windowserver.sock`.
  - Window buffers are `surfaces/<pid>-<wid>.shm`, debug pixel dumps `dumps/<wid>.bgra` and SkyLight logs `logs/skylight-<pid>.log` in the same directory.
  - Note: Darling's `/tmp` resolves inside the prefix at `$DPREFIX/private/tmp`, whereas `/Volumes/SystemRoot/tmp` accesses host Linux `/tmp` directly.
- **Pixel format**: `CGBitmapContextCreate(..., 8, w * 4, srgb, 0x2002)` (`kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`) = Wayland `Fourcc::Argb8888`. `winit` GLES framebuffer compositing uses `Transform::Flipped180` in `renderer.render(...)` so `(0, 0)` maps top-left.
- **QuartzCore readback**: `SLSSetWindowLayerContext(cid, wid, CAContext *)` passes an Objective-C `CAContext *` directly; software readback renders `[[ca_ctx layer] renderInContext:cg_ctx]` with a thread-local reentrancy guard in [`window.rs`](../crates/skylight/src/window.rs).

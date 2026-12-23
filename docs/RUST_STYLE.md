# Rust Style & Architecture Guide

Rules and conventions for all Rust crates under `crates/`.

## Lints

Lints are set in `[workspace.lints]` in [`Cargo.toml`](../Cargo.toml) and inherited by every crate. `just check` runs Clippy and `cargo doc` with `-D warnings`; `just build-windowserver --check` does the same for the compositor on Linux. Inherit the lints with `[lints]` and `workspace = true` in every member manifest.

## Cargo Manifests

[`scripts/check-cargo-manifests.py`](../scripts/check-cargo-manifests.py) enforces everything in this section and runs in `just check`. It also checks the inherited lints, the `sugarplum-` prefix and that no crate directory is called `core`. It only reports, so fix the manifest by hand.

- **Package fields:** every member uses `version.workspace = true`, `edition.workspace = true` and `license.workspace = true`.
- **Root:** declare all dependencies in the root [`Cargo.toml`](../Cargo.toml) under `[workspace.dependencies]`, with their versions, paths and features. This includes every workspace crate (`sugarplum-*`) and any build, dev and target-specific dependencies.
- **Members:** inherit each dependency with `name.workspace = true` in the appropriate dependency table. Only two settings may be added:
  - `optional = true`, which Cargo doesn't allow in the root: `objc2 = { workspace = true, optional = true }`.
  - `features` on a workspace crate, to select features only that member needs: `sugarplum-sys = { workspace = true, features = ["frameworks"] }`. Members can't remove a feature set in the root, and `sugarplum-mach-relay` must not get `frameworks`.
- **Order:** in the root and in each member dependency table, put the workspace crates first, then one blank line, then the external crates. Sort each group alphabetically, with no blank lines inside it.

## Naming

- **New or restructured crates use `sugarplum-`:** `sugarplum-models`, `sugarplum-protocol`, `sugarplum-windowserver-base`, and `sugarplum-windowserver-mach`. New runtime paths, log file names, and thread names use `sugarplum`.
- **Existing crates keep `sugarplum-`** until the project-wide rename: `sugarplum-skylight`, `sugarplum-skylight-ffi`, `sugarplum-sys`, `sugarplum-logging`, and `sugarplum-windowserver`.
- **Environment variables keep their names:** existing `SUGARPLUM_*` and `DARLING_*` variables are unchanged (see [ENVIRONMENT_VARIABLES.md](ENVIRONMENT_VARIABLES.md)).
- **Preserved wire and C ABI names:** the frame magic `0x41515541` (`"AUQA"`) and the exported `aqua_appkit_*` C symbols stay as they are.
- **No `core` names:** never name a crate, module, or directory `core` (it shadows Rust's built-in `core` crate); use `base` instead.

## Architecture Notes

- **No `tokio` in either process:**
  - `sugarplum-windowserver` runs on `calloop` (Smithay is built on `calloop` and its GLES renderer is `!Send`). Use `calloop`'s own executor if `async fn` is ever needed.
  - `sugarplum-skylight` keeps a single reader thread rather than running a multi-threaded async runtime inside every Darling app process.
- **No actor model in WindowServer:** its state is tightly coupled (for example, hit-testing needs windows, stacking order, and Dock pixels), so WindowServer is one sans-IO `WindowServer` state machine owning plain sub-structs.

## Rules

1. **Module layout:** use `src/foo.rs` with children in `src/foo/`; never use `mod.rs` (`clippy::mod_module_files`).
2. **Avoid `core`:** never name a crate, module, or directory `core`; use `base`.
3. **Prefer established crates:** use `zerocopy`, `num_enum`, `derive_more`, `bitflags`, `euclid`, `color`, `uuid`, `clap`, `tracing-appender`, and `directories` instead of hand-rolled equivalents. Use `thiserror` in libraries and `anyhow` in binaries. Use `getset` only on types with invariants; plain data structs keep public fields.
   - **Maps and sets:** use `rustc-hash`'s `FxHashMap` and `FxHashSet`, or `BTreeMap` and `BTreeSet` where the order matters. Where a client chooses the keys freely, use `ahash`'s `AHashMap` and `AHashSet`, because Fx hashes are easy to make collide; add `ahash` when a map first needs it. Clippy refuses std's `HashMap` and `HashSet` (`clippy::disallowed_types`, set in [`clippy.toml`](../clippy.toml)).
4. **Newtypes, flags, and typed geometry:** wrap IDs, UUIDs, codes and units in newtypes. Use a `#[repr(transparent)]` newtype directly in a C ABI signature when its inner type matches the ABI and every bit pattern is valid. Decode opaque inputs into Rust values at the FFI boundary. A value with its own meaning is a bare `String` or integer only where bytes or Apple's ABI are encoded and decoded. Use `derive_more` for conversions, `bitflags` for flag sets, and `euclid` for typed coordinates (desktop top-left, AppKit bottom-left, window-relative). `sugarplum-windowserver` uses Smithay's `Point`/`Rectangle` types.
   - **Colors:** a single color is a `color` crate type, which records its color space and whether alpha is premultiplied: `AlphaColor<Srgb>`, or `Rgba8` for 8-bit sRGB. `sugarplum-windowserver` uses Smithay's `Color32F` for what it draws. Don't label a value sRGB unless its source says so or it was converted. Pixel buffers stay as bytes.
   - **Time:** a length of time is a `std::time::Duration`, and a point on the host's monotonic clock is a `HostTime` from `sugarplum-models`. Don't hold either in an integer or put its unit in the name (`_ns`, `_ms`, `_secs`). Convert where bytes, Apple's ABI or an OS call are encoded or decoded. Private wire structs and log fields keep the unit in their names, because they hold plain numbers.
   - **The type says it, not the comment.** If a field's comment names a type, a unit, a set of bits or the meaning of each array element, that belongs in the field's type. Look in `sugarplum-models` first, and add the type if it is missing:

     | Comment on a raw field | Type |
     | --- | --- |
     | "the `SpaceMask` of `SLSCopySpaces`" on a `u32` | the existing `SpaceMask` |
     | "one `MouseButton::mask` bit each" on a `u32` | a `bitflags` set |
     | "low tag word" and "high tag word" on two `u32`s | one `WindowTags` |
     | "in milliseconds" on a `u32`, or a name ending in `_ms` | `Duration` |
     | "kind, zero, hot key, option" on a `[u32; 4]` | a struct with those fields |
     | "a key, button or modifiers, as `kind` says" on a `[u32; 3]` | an enum whose variants hold the data |

   - **Decoded messages count as decoded.** The public request and reply structs of `sugarplum-mig` and `sugarplum-protocol` carry typed fields. Only the private structs that mirror the wire bytes, and `abi!` signatures, hold raw words.
   - **Keep what you don't recognize.** Decode flags with `from_bits_retain` and give enums a catch-all variant when Apple's software chooses the value, so an unknown one is carried as sent.
   - **Raw is right** for counts, lengths and indexes, and for a value nobody understands yet. Say "not understood" or "as sent" in its comment, and give it a type once its meaning is known.
5. **Crate boundaries:**
   - `sugarplum-models`: pure shared data, IDs, geometry, and runtime path resolution.
   - `sugarplum-protocol`: wire `Frame`, opcodes, `Encode`/`Decode`, message enums, and sans-IO `FrameDecoder`.
   - `sugarplum-mig`: Big Sur WindowServer's Mach (MIG) wire format: message layouts, the generated routine table, request validation and typed routines (no I/O; builds and tests on macOS and Linux).
   - `sugarplum-mach-relay`: forwards Mach messages between Darling and the compositor's socket; decodes nothing beyond descriptors.
   - `sugarplum-windowserver-base`: sans-IO `WindowServer` state machine and the socket protocol's requests (no Smithay, no sockets; builds and tests on macOS). It knows nothing of Mach and does not depend on `sugarplum-mig`.
   - `sugarplum-windowserver-mach`: sans-IO `MachWindowServer`, the layer around `WindowServer` for Apple's SkyLight: Mach request handlers, event streams, window backings and presenters. It changes shared state only through `WindowServer`'s public operations, and hears of changes through `Effects::changes`.
6. **Global state:** no new global state outside `sugarplum-skylight-ffi` (`static SKYLIGHT`) and `sugarplum-layer-readback` (one `static LIBRARY` in `readback.rs`, because its two interposed C functions carry no context pointer; the window table, queue and presenter are plain values it holds). The only exceptions are thread-local reentrancy guards and original `IMP` storage for swizzled Objective-C methods.
7. **Unsafe isolation:** `unsafe` lives only in `sugarplum-sys`, `sugarplum-skylight-ffi`, `sugarplum-layer-readback` (its two C-ABI entry points and the pointer reads and writes in them; `SO_NOSIGPIPE` and the dispatch call it needs live in `sugarplum-sys`), and the small Smithay and `mmap` calls in `sugarplum-windowserver`.
   - Every `unsafe` block performs a single unsafe operation and carries a `// SAFETY:` comment explaining why the invariants hold (`clippy::undocumented_unsafe_blocks`, `clippy::multiple_unsafe_ops_per_block`, `clippy::missing_safety_doc`, `unsafe_op_in_unsafe_fn`).
   - Every other crate uses `#![forbid(unsafe_code)]`.
   - `sugarplum-sys` uses crate-level `#![allow(unsafe_code)]`, and `sugarplum-skylight-ffi` allows it per item. Both keep granular blocks, enforced by the safety lints above.
8. **Darwin bindings:** all Darwin FFI lives in `sugarplum-sys` (one module per framework) behind safe typed functions. Late-bound symbols (HIToolbox, LaunchServices, and private symbols) remain cached in `OnceLock` behind typed functions returning `Result`. Use generated bindings for public CoreGraphics calls. AppKit and QuartzCore methods may use generated bindings with runtime class lookup. Keep both frameworks out of the [overlay’s load commands](internals/skylight-windows.md#framework-loading). Inside `abi!` signatures, preserve Apple's integer widths and convert to Rust types just inside the boundary.
9. **Documentation:** document public items as if for outside developers (`missing_docs`, `clippy::missing_errors_doc`, `clippy::missing_panics_doc`, `rustdoc::broken_intra_doc_links`).
10. **Single-use helpers:** place a helper used by only one function inside that function (as a nested `fn` or closure), unless it has its own unit test.
11. **`const fn` and `#[inline]`:** mark functions `const fn` where possible (`clippy::missing_const_for_fn`). Use `#[inline]` only on small, non-generic `pub` functions called from other crates.
12. **Logging and runtime paths:** use `tracing-appender` (`rolling::never`: blocking in `sugarplum-skylight`, non-blocking in `sugarplum-windowserver`) and resolve runtime paths exclusively through `sugarplum_models::paths` (`HostPath` and `DarlingPath`, taking the environment as an argument; only the `sugarplum-windowserver` binary calls `directories`).
13. **Test layout:** unit tests go in an inline `#[cfg(test)] mod tests { … }` at the bottom of the file they test. Tests that only need a crate's public API may go in the crate's `tests/` directory instead. Never give a test module its own file under `src/`.

## Logging

- Use `tracing` with structured fields for Rust runtime diagnostics. Initialize `tracing-subscriber` through [`sugarplum-logging`](../crates/logging/src/lib.rs) at executable entry points. Embedded libraries such as SkyLight use a scoped dispatch so they preserve the host application's subscriber.
- Send the same events to stderr and an append-only file, both filtered by `SUGARPLUM_LOG`.
- Put routine lifecycle events at `info` and per-request, input, and frame diagnostics at `debug`.

## Environment Variables

Read every variable through [`sugarplum_models::env`](../crates/models/src/env.rs). The naming rules are in [AGENTS.md](../AGENTS.md#tooling--repo-conventions).

## Unsafe Attributes per Crate

The lint levels come from the workspace. Each crate root only states whether it may use `unsafe`, because the workspace default is `deny`:

- `#![forbid(unsafe_code)]`: `sugarplum-models`, `sugarplum-protocol`, `sugarplum-windowserver-base`, `sugarplum-windowserver-mach`, `sugarplum-logging`, `sugarplum-mig`, `sugarplum-mach-relay` and `sugarplum-skylight`.
- `#![allow(unsafe_code)]`: `sugarplum-sys` and `sugarplum-windowserver`.
- `sugarplum-skylight-ffi` and `sugarplum-layer-readback` allow it on the items that need it.

## Darwin ABI Boundaries

These stay explicit in `sugarplum-sys`.

| Boundary | Why it stays explicit |
| --- | --- |
| HIToolbox and LaunchServices | The installed generated bindings omit the TIS and `UCKeyTranslate` entry points. HIToolbox can load after SkyLight. The `_LS*` functions and keys are private. Resolve functions and exported pointer constants separately and cache only successes. |
| Objective-C messages | The seven remaining `msg_send!` calls cover optional `sharedApplication` and window titles, private menu handles and private `CAContext` queries. Runtime method replacement still needs the exact callback and original implementation signatures. |
| CoreFoundation and CoreGraphics | Private region bounds, custom CF classes, borrowed objects, block captures and bitmap release callbacks need explicit validity and ownership checks. |
| SDK bridge | The adapter preserves Carbon AppleEvent record layout and the version-zero CF class layout. It looks up `AEDisposeDesc` at runtime to avoid linking Carbon. |
| Darwin and shared memory | Mach messages, ports, timebase data, libc calls and mapped pixels still cross raw pointer or synchronization boundaries. The safe wrappers own those checks. |

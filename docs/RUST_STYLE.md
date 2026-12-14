# Rust Style & Architecture Guide

Rules and conventions for all Rust crates under `crates/`.

## Scope & Lint Rollout

During the [Rust refactor plan](rust-refactor-plan.md), lints are enabled per crate via crate-level attributes as each crate is converted. Once every crate passes, those lints move into `[workspace.lints]` in [`Cargo.toml`](../Cargo.toml) and `cargo doc` runs with `-D warnings` in `just check`.

## Naming

- **New or restructured crates use `sugarplum-`:** `sugarplum-models`, `sugarplum-protocol`, and `sugarplum-windowserver-base`. New runtime paths, log file names, and thread names use `sugarplum`.
- **Existing crates keep `a4d-`** until the project-wide rename: `a4d-skylight`, `a4d-skylight-ffi`, `a4d-sys`, `a4d-logging`, and `a4d-windowserver`.
- **Environment variables keep their names:** existing `A4D_*` and `DARLING_*` variables are unchanged (see [ENVIRONMENT_VARIABLES.md](ENVIRONMENT_VARIABLES.md)).
- **Preserved wire and C ABI names:** the frame magic `0x41515541` (`"AUQA"`) and the exported `aqua_appkit_*` C symbols stay as they are.
- **No `core` names:** never name a crate, module, or directory `core` (it shadows Rust's built-in `core` crate); use `base` instead.

## Architecture Notes

- **No `tokio` in either process:**
  - `a4d-windowserver` runs on `calloop` (Smithay is built on `calloop` and its GLES renderer is `!Send`). Use `calloop`'s own executor if `async fn` is ever needed.
  - `a4d-skylight` keeps a single reader thread rather than running a multi-threaded async runtime inside every Darling app process.
- **No actor model in WindowServer:** its state is tightly coupled (for example, hit-testing needs windows, stacking order, and Dock pixels), so WindowServer is one sans-IO `WindowServer` state machine owning plain sub-structs.

## Rules

1. **Module layout:** use `src/foo.rs` with children in `src/foo/`; never use `mod.rs` (`clippy::mod_module_files`).
2. **Avoid `core`:** never name a crate, module, or directory `core`; use `base`.
3. **Prefer established crates:** use `zerocopy`, `num_enum`, `derive_more`, `bitflags`, `euclid`, `uuid`, `clap`, `tracing-appender`, and `directories` instead of hand-rolled equivalents. Use `thiserror` in libraries and `anyhow` in binaries. Use `getset` only on types with invariants; plain data structs keep public fields.
4. **Newtypes, flags, and typed geometry:** wrap IDs, UUIDs, codes and units in newtypes (`#[repr(transparent)]` where they cross the C ABI). A value with its own meaning is a bare `String` or integer only where bytes or Apple's ABI are encoded and decoded. Use `derive_more` for conversions, `bitflags` for flag sets, and `euclid` for typed coordinates (desktop top-left, AppKit bottom-left, window-relative). `a4d-windowserver` uses Smithay's `Point`/`Rectangle` types.
5. **Crate boundaries:**
   - `sugarplum-models`: pure shared data, IDs, geometry, and runtime path resolution.
   - `sugarplum-protocol`: wire `Frame`, opcodes, `Encode`/`Decode`, message enums, and sans-IO `FrameDecoder`.
   - `sugarplum-windowserver-base`: sans-IO `WindowServer` state machine (no Smithay, no sockets; builds and tests on macOS).
6. **Global state:** no new global state outside `a4d-skylight-ffi` (`static SKYLIGHT`). The only exceptions are thread-local reentrancy guards and original `IMP` storage for swizzled Objective-C methods.
7. **Unsafe isolation:** `unsafe` lives only in `a4d-sys`, `a4d-skylight-ffi`, and the small Smithay and `mmap` calls in `a4d-windowserver`.
   - Every `unsafe` block performs a single unsafe operation and carries a `// SAFETY:` comment explaining why the invariants hold (`clippy::undocumented_unsafe_blocks`, `clippy::multiple_unsafe_ops_per_block`, `clippy::missing_safety_doc`, `unsafe_op_in_unsafe_fn`).
   - Every other crate uses `#![forbid(unsafe_code)]`.
   - `a4d-sys` and `a4d-skylight-ffi` use crate-level `#![allow(unsafe_code)]` with granular blocks enforced by the safety lints above.
8. **Darwin bindings:** all Darwin FFI lives in `a4d-sys` (one module per framework) behind safe typed functions. Late-bound symbols (HIToolbox, LaunchServices, and private symbols) remain cached in `OnceLock` behind typed functions returning `Result`. Use generated bindings for public CoreGraphics calls. AppKit and QuartzCore methods may use generated bindings with runtime class lookup. Keep both frameworks out of the [overlay’s load commands](internals/skylight-windows.md#framework-loading). Inside `abi!` signatures, preserve Apple's integer widths and convert to Rust types just inside the boundary.
9. **Documentation:** document public items as if for outside developers (`missing_docs`, `clippy::missing_errors_doc`, `clippy::missing_panics_doc`, `rustdoc::broken_intra_doc_links`).
10. **Single-use helpers:** place a helper used by only one function inside that function (as a nested `fn` or closure), unless it has its own unit test.
11. **`const fn` and `#[inline]`:** mark functions `const fn` where possible (`clippy::missing_const_for_fn`). Use `#[inline]` only on small, non-generic `pub` functions called from other crates.
12. **Logging and runtime paths:** use `tracing-appender` (`rolling::never`: blocking in `a4d-skylight`, non-blocking in `a4d-windowserver`) and resolve runtime paths exclusively through `sugarplum_models::paths` (`HostPath` and `DarlingPath`, taking the environment as an argument; only the `a4d-windowserver` binary calls `directories`).

## Per-Crate Lint Templates

Add one of the following attribute blocks at the top of `src/lib.rs` (or `src/main.rs`) when converting a crate.

### Safe library crates

For `sugarplum-models`, `sugarplum-protocol`, `sugarplum-windowserver-base`, `a4d-logging`, and `a4d-skylight`:

```rust
#![forbid(unsafe_code)]
#![warn(
    missing_docs,
    rustdoc::broken_intra_doc_links,
    clippy::missing_const_for_fn,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::mod_module_files
)]
```

### FFI and compositor crates

For `a4d-sys` and `a4d-skylight-ffi` (and `a4d-windowserver` where Smithay/`mmap` require `unsafe`; tighten individual `unsafe` modules in `a4d-windowserver` as needed):

```rust
#![allow(unsafe_code)]
#![warn(
    missing_docs,
    unsafe_op_in_unsafe_fn,
    rustdoc::broken_intra_doc_links,
    clippy::missing_const_for_fn,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::missing_safety_doc,
    clippy::mod_module_files,
    clippy::multiple_unsafe_ops_per_block,
    clippy::undocumented_unsafe_blocks
)]
```

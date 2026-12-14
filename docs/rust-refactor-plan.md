# Idiomatic Rust refactor plan

Status: in progress (2026-12-14). Delete this file once the plan is done. Covers the Rust crates under `crates/`.

This is how [goal 23](roadmap-backlog.md#23-idiomatic-rust) gets done. Item 1 (typed IPC messages) is already finished. The phases below cover items 2–4 and the goal's **Done** test:

- Raw opcodes and status codes appear only where bytes or Apple's ABI are encoded and decoded.
- The offline tests pass, including `legacy_frame` with its bytes unchanged.
- The overlay checks pass.
- The four controls and `finder-browse` pass. The Sugarplum rename comes after this refactor, but anything this refactor creates already uses the new name.

## Decisions

### Naming

- **New or restructured things use `sugarplum`.** That covers new crates (`sugarplum-models`, `sugarplum-protocol`, `sugarplum-windowserver-base`), runtime paths, log file names and thread names.
- **Existing crates keep `a4d-`** until the rename: `a4d-skylight`, `a4d-skylight-ffi`, `a4d-sys`, `a4d-logging` and `a4d-windowserver`.
- **Environment variables keep their names.** Existing `A4D_*` variables are not renamed. The refactor adds no new variables; if one turns out to be needed, ask the user which prefix to use.
- **Some wire and ABI names stay:**
  - The frame magic `0x41515541` ("AUQA") stays, because "Aqua" there means Apple's UI.
  - The exported `aqua_appkit_*` C symbols stay. Renaming them is a C ABI change left to the rename task.
- **`AquaIpcMsg` becomes `Frame`**, used as `sugarplum_protocol::Frame`.
- **Never name a crate, module or directory `core`.** It shadows Rust's built-in `core` crate. Use `base` instead.

### Crate layout after the refactor

| Crate | Kind | Contents |
|---|---|---|
| `sugarplum-models` | lib, new | ID newtypes, geometry types, `DisplayConfig`, `Modifiers` (bitflags), `InputSnapshot`, Spaces IDs, and the `paths` module |
| `sugarplum-protocol` | lib, new | `Frame`, `Header`, `Opcode`, the `Encode`/`Decode` traits, `DecodeError`, `ClientMessage`/`ServerMessage`, reply bodies, the Spaces JSON payloads, and `FrameDecoder` (sans-IO stream framing) |
| `a4d-logging` | lib | The subscriber, writing files through `tracing-appender` |
| `a4d-sys` | lib | Every Darwin binding, one module per framework, behind a safe API |
| `a4d-skylight` | lib | The `SkyLight` struct and a `Connection` with pending replies. `#![forbid(unsafe_code)]` |
| `a4d-skylight-ffi` | staticlib | The C ABI, the one `static SKYLIGHT`, and the globals for swizzled methods' original implementations |
| `sugarplum-windowserver-base` | lib, new | The sans-IO `WindowServer` state machine. No smithay, no sockets. Builds and tests on macOS |
| `a4d-windowserver` | bin | The calloop event loop, the drm and winit backends, the transport, rendering, screenshots, `clap` and `anyhow` |

`a4d-base` is split into `sugarplum-models` and `sugarplum-protocol` and then removed.

### Runtime paths

All runtime paths are resolved in `sugarplum_models::paths`. Its resolution functions take the environment as an argument, so tests can supply their own values. Two newtypes keep the Darling mapping type-checked:

- `HostPath`: a path on Linux, e.g. `/tmp/...`
- `DarlingPath`: the same file seen from inside Darling, under `/Volumes/SystemRoot/...`

Everything stays under host `/tmp`, because that is what Darling can reach through `/Volumes/SystemRoot/tmp`. `/tmp/sugarplum/` is created with mode 1777 (world-writable, sticky) by whichever side starts first.

| What | Now | New |
|---|---|---|
| Socket | `/tmp/aqua-windowserver.sock` | `/tmp/sugarplum/windowserver.sock` |
| Window backing (shm) | `/tmp/aqua-win-<pid>-<wid>.shm` | `/tmp/sugarplum/surfaces/<pid>-<wid>.shm` |
| Debug pixel dumps | `/tmp/aqua-win-<id>.bgra` | `/tmp/sugarplum/dumps/<wid>.bgra` |
| SkyLight log | Darling's `/tmp/aqua4darling-skylight-<pid>.log` (inside the prefix) | host `/tmp/sugarplum/logs/skylight-<pid>.log` |
| WindowServer log | `~/aqua4darling-work/logs/windowserver.log` | `$XDG_STATE_HOME/sugarplum/windowserver.log` |
| Screenshots | next to the log | unchanged |

- **State directory:** the WindowServer binary gets it from `directories::ProjectDirs::state_dir()` and passes it to `paths`. It is the only caller of `directories`: that crate reads the real environment, and on macOS (or inside Darling) it returns `None` or the wrong directory.
- **Harness:** runners that rely on the WindowServer's default log path pass `A4D_WINDOWSERVER_LOG_FILE` explicitly instead.

### Choices made in review

- **No tokio, in either process.**
  - WindowServer: smithay is built on calloop and its GLES renderer is `!Send`. Both backends run on calloop, and calloop's own executor is enough if `async fn` is needed.
  - SkyLight: a runtime with worker threads inside every app, relying on Darling's kqueue emulation, would buy little. It keeps one reader thread.
- **No actor model in WindowServer.** Its state is tightly connected: hit-testing needs the windows, the stacking order and the Dock's pixels. Instead it is one sans-IO `WindowServer` that owns plain sub-structs.
- **`euclid` over `glam`.** euclid's typed units make it a compile error to mix desktop (top-left), AppKit (bottom-left) and window-relative coordinates. `a4d-windowserver` uses smithay's own `Point`/`Rectangle` types.
- **`getset` only on types with invariants.** Plain data keeps public fields.
- **`#[inline]` only on small, non-generic `pub` functions called from other crates.** rustc already inlines everything else.
- **`darwin_fn` late binding is kept where it is needed.** The Big Sur cache shows why:
  - Apple's SkyLight links CoreGraphics and QuartzCore directly, and CoreGraphics links back to SkyLight through an upward link (`LC_LOAD_UPWARD_DYLIB`).
  - HIToolbox links SkyLight, so linking SkyLight to HIToolbox would create a cycle Apple doesn't have. HIToolbox also isn't loaded in processes without a GUI.
  - The private `_LS*` and `CGS*` symbols are missing from the SDK's link stubs.
  - So HIToolbox, LaunchServices and the private symbols stay late-bound, behind typed `a4d-sys` functions that look each symbol up once (cached in a `OnceLock`). Phase 4b [verified direct CoreGraphics linking](internals/skylight-windows.md#framework-loading).

## Rules this adds

New file `docs/RUST_STYLE.md`, linked from `AGENTS.md`. Where a lint can enforce a rule, the lint is named.

1. Modules are `src/foo.rs`, with children in `src/foo/`. No `mod.rs` (`clippy::mod_module_files`).
2. Never name a crate, module or directory `core`. Use `base`.
3. Prefer an established crate to hand-rolled code. In libraries use `thiserror`; in binaries use `anyhow`.
4. Wrap IDs and units in newtypes (`#[repr(transparent)]` where they cross the C ABI). Use `derive_more` for the conversions, and `bitflags` for flag sets.
5. Put pure data shared between crates in `sugarplum-models`, and wire formats in `sugarplum-protocol`.
6. No new global state outside `a4d-skylight-ffi`. The exceptions are thread-local reentrancy guards and the original implementations of swizzled methods.
7. Unsafe code lives only in `a4d-sys` and `a4d-skylight-ffi`, plus the few smithay and mmap calls in `a4d-windowserver`.
   - Every block does one unsafe operation and has a `// SAFETY:` comment.
   - Lints: `clippy::undocumented_unsafe_blocks`, `clippy::multiple_unsafe_ops_per_block`, `clippy::missing_safety_doc`, `unsafe_op_in_unsafe_fn`.
   - Every other crate uses `#![forbid(unsafe_code)]`.
8. Bindings to Darwin APIs live only in `a4d-sys`, which exposes safe functions.
9. Document public items as if for outside developers (`missing_docs`, `clippy::missing_errors_doc`, `clippy::missing_panics_doc`, `rustdoc::broken_intra_doc_links`).
10. A helper used by only one function goes inside it, as a nested `fn` or a closure, unless it has its own unit test.
11. Make functions `const fn` where possible (`clippy::missing_const_for_fn`). Use `#[inline]` as described under "Choices made in review" above.
12. Use `tracing-appender` for log files, and resolve runtime paths only through `sugarplum_models::paths`.

`AGENTS.md` changes:

- New crates use the `sugarplum-` prefix.
- The unsafe rule becomes rule 7: crate-level `allow` in `a4d-sys` and `a4d-skylight-ffi`, granular blocks enforced by clippy, `forbid` everywhere else.
- The IPC contract section names `Frame` and `sugarplum-protocol`.
- The path-mapping section uses the new paths.
- The repository layout lists the new crates.
- It links to `docs/RUST_STYLE.md`.

## Phases

Each phase is its own commit or commits. Phases 1 to 6 change the shared runtime, so each one needs the VM runs listed. Check the host's thermal state before each run (`harness/vm/host-thermal.sh`), compare the `dyld` mtime after each run, and say which modes ran.

### Phase 0: rules and tooling (no VM)

- Write `docs/RUST_STYLE.md` and update `AGENTS.md`.
- Add a `just check` recipe: `cargo fmt --check`, `cargo clippy` and `cargo test` for the crates that build on macOS, plus `python3 scripts/check-md-links.py`.
- Turn lints on per crate with crate-level attributes as each crate is converted. Move them into `[workspace.lints]` once every crate passes. Turning them all on at once would bury the build in warnings.

### Phase 1: `sugarplum-models` and `sugarplum-protocol`

- Split `a4d-base`. Rename `AquaIpcMsg` to `Frame`.
- Replace the four encoding mechanisms with `Encode`/`Decode`:
  - inherent `ClientMessage::encode/decode`
  - inherent `ServerMessage::encode/decode`
  - `ReplyBody`
  - `Rect`/`InputSnapshot` `write`/`read`
- `uuid` generates and formats every UUID.
- `zerocopy` with little-endian field types replaces `from_bytes`/`to_bytes`. `num_enum` turns the opcodes into `Opcode`. `DecodeError` uses `thiserror`.
- Keep `Frame` 64 bytes with 4-byte alignment (`#[repr(C, align(4))]`). It is passed by value through `aqua_appkit_post_input`.
- Keep the `legacy_frame` byte test as a golden test, so the wire format cannot drift.
- Newtypes: `Pid`, `WindowId`, `ConnectionId`, `Seq`, `DisplayId`, `SpaceId`, `ContextId`, `WindowLevel`. `bitflags` for `Modifiers`, the window flags and the screenshot flags. `euclid` geometry.
- Goal 23 item 2, the integer sets on the wire or shared by both sides, become enums in `sugarplum-models`:
  - Space types
  - the `place` argument of window ordering
  - screenshot reply codes
  - Quartz mouse buttons, including the evdev mapping that now uses `BTN_LEFT = 0x110`
  - a `CgError` enum (`0`, `1000` failure, `1001` illegal argument), which replaces the bare `1000` literals and `FAILURE` constants in `skylight-ffi` and in protocol replies
- Name the XKB keycode offset (`XKB_OFFSET = 8` in `windowserver/input.rs`) where both sides can use it.
- `FrameDecoder` handles stream framing, including the Spaces payload that follows its frame. WindowServer and SkyLight both use it.
- Update all callers. The wire format does not change.
- **Verify:** Mac tests, the overlay build checks (`LC_DYLD_INFO_ONLY`, no chained fixups, `exports.txt`), the WindowServer container build, and one `paired` run.

### Phase 2: runtime paths

- Write the `paths` module and the `HostPath`/`DarlingPath` newtypes, and switch to the layout in the table above. `directories` goes in the WindowServer binary.
- Update the files that use these paths:
  - `harness/session/aqua4darling-session.sh`
  - the dock, finder, native-events, paired-iokitd and iosurface-wait runners
  - `aqua-vm-gc.sh` (and its keep-lists) and `test-gc.sh`
  - `aqua-vm-test-window.py`
  - `overlays/build-compat-overlays.sh`
  - `AGENTS.md`
  - `docs/ENVIRONMENT_VARIABLES.md`
- **Verify:** offline harness tests and runs of `paired`, `dock` and `finder`.

### Phase 3: logging and binary plumbing

- `a4d-logging` writes through `tracing-appender`'s `rolling::never`. Use the blocking writer in SkyLight, because a crash would lose buffered lines; the non-blocking writer is fine in WindowServer.
- In WindowServer, `clap` (with its `env` feature) replaces `parse_arg_list` and the keyboard-layout parsing, and `anyhow` replaces `Box<dyn Error>`. Unknown or malformed arguments become errors, which settles goal 23 item 3's "reject unknown compositor arguments". Today they are ignored or replaced by defaults.
- Goal 23 item 4 asks for a review of `a4d-logging`; this phase covers it.
- **Verify:** `paired` and `layout-de`.

### Phase 4: Darwin bindings and unsafe isolation

- **4a.** Move every FFI from `a4d-skylight` into `a4d-sys`, one module per framework: `coregraphics`, `hitoolbox`, `launchservices`, `appkit` (objc2 `extern_class!`/`extern_methods!`), `cf`, `xpc`, `shm`. This covers:
  - SkyLight's `keyboard`, `process`, `bitmap`, `window`, `event` and `appkit` modules
  - the shared-memory `Pixels` type

  Replace `darwin_fn!` with cached, typed functions that return a `Result`. Add `SAFETY` comments and split blocks to one operation each. `a4d-skylight` gets `#![forbid(unsafe_code)]`.
  - This is goal 23 item 4's review of `a4d-sys`.
  - SkyLight's event kinds and `SLEvent` field numbers become enums in `a4d-sys` (goal 23 item 2).
  - Keep AppKit out of the overlay’s load commands. Phase 4b tests generated bindings separately.
  - **Verify:** Mac tests, the overlay build checks, and `paired`, `direct` and `layout-de`.
- **4b.** Use generated bindings for public CoreGraphics drawing, CoreFoundation run-loop observers, AppKit events and menus, and Foundation collections, dates and strings. Keep [runtime class lookup](internals/skylight-windows.md#framework-loading) in the overlay. Check the final Mach-O and exports on every build.

#### Remaining Darwin ABI work in `a4d-sys`

| Boundary | Why it stays explicit |
| --- | --- |
| HIToolbox and LaunchServices | The installed generated bindings omit the TIS and `UCKeyTranslate` entry points. HIToolbox can load after SkyLight. The `_LS*` functions and keys are private. Resolve functions and exported pointer constants separately and cache only successes. |
| Objective-C messages | The seven remaining `msg_send!` calls cover optional `sharedApplication` and window titles, private menu handles and private `CAContext` queries. Runtime method replacement still needs the exact callback and original implementation signatures. |
| CoreFoundation and CoreGraphics | Private region bounds, custom CF classes, borrowed objects, block captures and bitmap release callbacks need explicit validity and ownership checks. |
| SDK bridge | The adapter preserves Carbon AppleEvent record layout and the version-zero CF class layout. It looks up `AEDisposeDesc` at runtime to avoid linking Carbon. |
| Darwin and shared memory | Mach messages, ports, timebase data, libc calls and mapped pixels still cross raw pointer or synchronization boundaries. The safe wrappers own those checks. |

### Phase 5: SkyLight around one struct

- Move these globals into a `SkyLight` struct:
  - `CLIENT`, `INPUT`, `DIRECT`
  - `REGISTRY`, `RENDER_LOCK`, `OBSERVER_STATE`
  - the event `PORT`
  - the display statics in `skylight-ffi`
- Each part keeps its own lock. `a4d-skylight-ffi` holds `static SKYLIGHT: LazyLock<SkyLight>`.
- `Connection` keeps a map of pending replies (seq → oneshot channel) instead of discarding replies that don't match while it waits.
- Write down the lock order. The reader thread delivers input while a request may hold the connection lock, so the two must never wait on each other.
- **Verify:** `paired`, `direct` and `layout-de`.

### Phase 6: `sugarplum-windowserver-base`

- Move the state out of `ipc.rs`, `space.rs` and the logic half of `input.rs` into `WindowServer::handle(ClientId, ClientMessage) -> Effects`. The state is split into `Windows`, `Stacking`, `Spaces`, `Pointer` and `Sessions`.
- **Boundaries:**
  - **Dock hit-testing.** Clicks on transparent Dock pixels pass through to the window below, which means reading the client's shared memory. The base asks a `Backings` trait for those pixels. The binary implements it with mmap, and the tests use an in-memory version.
  - **Rendering** reads state through read-only accessors instead of public fields.
  - **Screenshots** are an effect, completed with `complete_screenshot`.
- Screen geometry still uses `(i32, i32)` tuples that mix physical output pixels with logical desktop points (`scene::Layout` and the backends). Give them typed units as this code moves.
- Move the ~20 `ipc.rs` tests to the base crate. They run with `cargo test` on the Mac and use an in-memory transport.
- In `a4d-windowserver`, a `Transport` trait has Unix-socket and in-memory implementations. The winit backend moves from its `sleep(8ms)` loop to calloop: smithay's `WinitEventLoop` is a calloop source; confirm that for 0.6.
- **Verify:** the WindowServer container build, `paired`, and `paired` with `A4D_HARNESS_BACKEND=drm`.

### Phase 6b: environment variables

- One `sugarplum_models::env` module names every variable the Rust crates read and turns each into a typed value. Its functions read the process environment, which tests replace for their own thread with `env::with_vars`.
- Today they are read in SkyLight and `skylight-ffi`, in WindowServer (also through clap), in `a4d-logging` and in `paths`. Build scripts stay as they are.
- Names, defaults and accepted values do not change, except that `SUGARPLUM_LOG` replaces `RUST_LOG`.
- **Verify:** Mac tests, the overlay build checks, `build-windowserver.sh --check`, and `paired`, `direct` and `layout-de`.

### Phase 7: finishing (ongoing, during each phase)

- Docs, `const fn`, `#[inline]` where justified, and moving single-use helpers into their callers.
- Goal 23 item 3, wherever a phase rewrites the code:
  - return `Result` instead of collapsing it to `bool`
  - replace unclear boolean parameters with enums or option structs
  - replace parallel arrays with a struct per element
- Inside the `abi!` signatures, keep Apple's integer widths and convert to Rust types just inside that boundary.
- When the last crate passes, move the lints to `[workspace.lints]` and run `cargo doc` with `-D warnings` in `just check`.
- **Acceptance (goal 23's Done test):**
  - Search the code for raw opcodes and status codes outside the byte and ABI boundaries.
  - Run the offline tests and the overlay checks.
  - Run the four controls (`calculator`, `paired`, `layout-de`, `direct`) and `finder-browse` on the final build.

## Risks

- **Wire format:** guarded by the golden frame test and the size and alignment asserts.
- **Load order:** phase 4b changes it. It is optional and verified on its own.
- **SkyLight lock order:** moving the globals can introduce deadlocks between the reader thread and the main thread (phase 5).
- **Harness paths:** phase 2 changes paths many scripts depend on. The GC keep-lists and the runner logs must move in the same commit.
- **Startup reliability:** a single pass per phase shows the change works, not that startup is reliable. Run `suite` only when the user asks for it.

## Execution

- The work is tracked under goal 23's issue (#5), with one sub-issue per phase. Reference the phase's issue in commits.

  | Phase | 0 | 1 | 2 | 3 | 4 | 4b | 5 | 6 | 6b | 7 |
  |---|---|---|---|---|---|---|---|---|---|---|
  | Issue | #45 | #46 | #47 | #48 | #49 | #50 | #51 | #52 | #55 | #53 |
- Goal 23 stays open until the user says it is finished.

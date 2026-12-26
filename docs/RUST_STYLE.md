# Rust Style & Architecture Guide

Rules and conventions for all Rust crates under `crates/`.

## Lints

Lints are set in `[workspace.lints]` in [`Cargo.toml`](../Cargo.toml) and inherited by every crate. `just check` runs Clippy and `cargo doc` with `-D warnings`; `just build-windowserver --check` does the same for the compositor on Linux. Inherit the lints with `[lints]` and `workspace = true` in every member manifest.

## Cargo Manifests

[`scripts/check-cargo-manifests.py`](../scripts/check-cargo-manifests.py) enforces everything in this section and runs in `just check`. It also checks the inherited lints, the `sugarplum-` prefix and that no crate directory is called `core`. It only reports, so fix the manifest by hand.

- **Package fields:** every member uses `version.workspace = true`, `edition.workspace = true` and `license.workspace = true`.
- **Root:** name every crate in `members`, sorted and without a glob: the crates of `crates/skylight-protocol/` are one level deeper than the others, and Cargo takes a folder without a manifest that a glob matches as an error. Declare all dependencies in the root [`Cargo.toml`](../Cargo.toml) under `[workspace.dependencies]`, with their versions, paths and features. This includes every workspace crate (`sugarplum-*`) and any build, dev and target-specific dependencies.
- **Members:** inherit each dependency with `name.workspace = true` in the appropriate dependency table. Only two settings may be added:
  - `optional = true`, which Cargo doesn't allow in the root: `objc2 = { workspace = true, optional = true }`.
  - `features` on a workspace crate, to select features only that member needs: `sugarplum-sys = { workspace = true, features = ["frameworks"] }`. Members can't remove a feature set in the root, and `sugarplum-mach-relay` must not get `frameworks`.
- **Order:** in the root and in each member dependency table, put the workspace crates first, then one blank line, then the external crates. Sort each group alphabetically, with no blank lines inside it.

## Naming

- **New or restructured crates use `sugarplum-`:** `sugarplum-models`, `sugarplum-env`, `sugarplum-paths`, `sugarplum-keyboard`, `sugarplum-ipc`, `sugarplum-skylight-protocol` with the crates of its parts (`sugarplum-skylight-protocol-<folder>`), and `sugarplum-windowserver-base`. New runtime paths, log file names, and thread names use `sugarplum`.
- **Existing crates keep `sugarplum-`** until the project-wide rename: `sugarplum-sys`, `sugarplum-logging`, and `sugarplum-windowserver`.
- **Environment variables keep their names:** existing `SUGARPLUM_*` and `DARLING_*` variables are unchanged (see [ENVIRONMENT_VARIABLES.md](ENVIRONMENT_VARIABLES.md)).
- **Preserved C ABI names:** the exported `aqua_appkit_*` C symbols stay as they are.
- **No `core` names:** never name a crate, module, or directory `core` (it shadows Rust's built-in `core` crate); use `base` instead.

## Architecture Notes

- **No `tokio` in any process:**
  - `sugarplum-windowserver` runs on `calloop` (Smithay is built on `calloop` and its GLES renderer is `!Send`). Use `calloop`'s own executor if `async fn` is ever needed.
  - `sugarplum-layer-readback` keeps one writer and one reader thread rather than running a multi-threaded async runtime inside every Darling app process.
- **No actor model in WindowServer:** its state is tightly coupled (for example, hit-testing needs windows, stacking order, and Dock pixels), so WindowServer is one sans-IO `WindowServer` state machine that owns its state [in parts](#rules) (rule 14).

## Rules

1. **Module layout:** use `src/foo.rs` with children in `src/foo/`; never use `mod.rs` (`clippy::mod_module_files`).
   - **`raw` submodules:** a module whose code mirrors a wire or file layout keeps its `#[repr(C)]` structs in a private `raw` submodule, with everything between a typed value and its raw bytes: the constants of the layout, the size assertions, the conversions, and the encode or decode `impl`s whose body goes through one of the structs. A larger function or `match` that uses them only in part stays in the parent and calls a conversion or a small method: code outside `raw` makes no `zerocopy` call on a raw struct. Code that uses no raw struct stays out of it.
   - **The crates of the message groups** in `crates/skylight-protocol/` (`window`, `session`, `connection`, `displays`, `spaces`, `menu-bar`, `status-bar`, `surface`, `handshake`, `shmem`, `transaction` and `backing`) are split by subject first, and keep declarations apart from the code that implements them. A group with several subjects (`connection`, `window` and `session`) has a module for each, such as `hot_keys` in `connection` and `placement` in `window`. In it, as in a group with one subject, place an item by what it is part of: a field, a request or a reply. Never mix requests, replies and their helpers in one file. Except for a data format, the children are private and their parents re-export what is public, so the public names stay flat (`connection::SetHotKey`). A crate or a subject has only the files it needs:

     | One subject | Several subjects | Holds |
     | --- | --- | --- |
     | `src/lib.rs` | `src/lib.rs` | The crate's documentation. With several subjects also the `calls!` enums, and only those types of fields that more than one of them uses |
     | `src/lib.rs` | `src/<subject>.rs` | The types of fields, with their methods, codecs and constants |
     | `src/requests.rs` | `src/<subject>/requests.rs` | The `request!` blocks and the structs of requests decoded by hand. With one subject the `calls!` enums (`SpaceCall` and `SpaceReply`) come first |
     | `src/requests/helpers.rs` | `src/<subject>/requests/helpers.rs` | The constants of the requests, such as the most items one may list |
     | `src/requests/impls.rs` | `src/<subject>/requests/impls.rs` | Hand-written `impl`s of the requests: `RequestMessage` and methods |
     | `src/replies.rs` | `src/<subject>/replies.rs` | The `reply!` blocks, the structs of the other replies, and the types that are part of one |
     | `src/replies/helpers.rs` | `src/<subject>/replies/helpers.rs` | The helpers of the replies: free functions, constants, macros, and the recorded data, whose files are in `src/recorded/` |
     | `src/replies/impls.rs` | `src/<subject>/replies/impls.rs` | Hand-written `impl`s of the replies, and of `ArrayRoutine` and `WordsRoutine` for the requests |
     | | `src/helpers.rs` | A helper that several subjects share, such as `window_ids_reply` in `window` |
     | `src/display_state.rs` in `displays`, `src/operation_list.rs` in `transaction` | `src/event_stream.rs` in `connection` | A data format that only this group uses, as a public module, with a private `raw` or `helpers` submodule if it needs one |
     | `src/tests.rs` | `src/<subject>/tests.rs` | The unit tests. Those that span subjects are in `src/tests.rs` |

     Declare a reply of a fixed size with `reply!`. Build any other with `MessageBuilder`; a raw struct is for a layout that is not a sequence of `Words`.
   - **`sugarplum-skylight-protocol-base`** holds what more than one group uses, and knows no group: `formats/` the data formats (`plist` and `region`), `fields.rs` the types of fields, and `replies.rs` the replies, with the `ArrayRoutine` and `WordsRoutine` traits. What only one group uses is in the crate of that group, and moves here when a second one needs it.
   - **`skylight/` of `sugarplum-windowserver-base`** answers the messages and follows those groups: a request typed in `crates/skylight-protocol/window/src/ordering/requests.rs` is answered in `crates/windowserver-base/src/skylight/window/ordering.rs`, and one of a group with one subject in the group's own file (`spaces.rs`). The crate that types the routine decides, not the port it comes on or what the handler touches. `request.rs` decodes a request and hands it to its group, as `request.rs` in `sugarplum-skylight-protocol` lists them. A handler is an implementation of `Handler` (`skylight/handler.rs`) on the request's type: one function that reads the request, checks that the app may, calls an operation and returns the answer. So the groups have no `requests`, `replies` or `raw` level. The subjects have the same names on both sides. A group whose variants are flat in `Call`, such as `session`, has no dispatcher.

     | File | Holds |
     | --- | --- |
     | `window.rs` | The dispatcher, a free function (`window_call`) that names the variants of the call in a `dispatch!`, and the tests that span subjects. With one subject also the handlers, in the order in which the dispatcher names them |
     | `window/ordering.rs`, and so on for each subject | Only the subject's handlers, in the order in which the dispatcher names them, and then its entries in the `stored…!` tables |
     | `window/helpers.rs` | Everything else: lookups, limits, conversions, constants, what several handlers use, and what is called when no routine is being answered. The subjects of a group share it, and a group that needs no helpers has none |
     | `skylight/handler.rs` | What every handler has in common: the `Handler` trait, the context `Cx`, `Answer`, `Outcome`, `run` and `dispatch!` |
     | `skylight/refusal.rs` | Why a request is refused: `Refusal`, and the `Reason`s with their texts and the kinds of warnings |

     - A handler returns `Ok` with the routine's reply, or `Err` with a `Refusal`: a `Reason` and the status that the client gets. State the status where the request is refused, because Apple's server has different ones for the same cause: `Reason::NoDisplay(display).with(ReturnCode::CG_RANGE_CHECK)`, or a `MigError` in place of the `ReturnCode`. `Ok(())` also answers a request that did nothing, if Apple's status for it is 0. `run` logs the request, and only `mach_request` (`request.rs`) makes bytes of the answer.
     - Don't log a refusal in the handler just to announce it: `mach_request` logs each one, with the routine, the sender, the status and the reason. Put the values that explain it in the reason, as their own types. Use the variant of `Reason` for the cause, or add one if there is none; its text is a sentence fragment without the routine or the sender. A refusal is logged at `debug`. If someone should look at it, give its variant a kind in `Reason::warning`: each kind warns once for a connection, and is at `debug` after that. A request that is ignored but answered with success is not a refusal, so its handler logs it, with `peer_warn!` if it is a warning. A line that traces every request of a routine, refused or not, may have the status, as in `OrderWindow`.
     - A routine about one window implements `WindowHandler` (`window/handler.rs`) instead, which gives it a window that exists and that the sender may read or change, as its `ACCESS` says. If that window is the request's `wid`, start with `on_window!(Change, Answered);`, which states the access, the outcome and the window. Leave `over_limit` and `for_menu_bar` out where they don't apply.
     - A routine that only stores what was sent is an entry in a table at the end of its subject's file: `stored!` (defined in `window/handler.rs`, beside `on_window!`), or `stored_on_connection!` or `stored_on_region!` (in `connection/helpers.rs`). Write out the handler of any other.
     - A handler of `connection`, `displays`, `menu_bar` or `spaces` starts with `cx.app()?`, before it logs or changes anything. The routines that need no connection of the sender's are the exception, and the dispatcher lists them first: a minority in `connection`, and most of `menu_bar` and `spaces`.
     - A dispatcher is a `dispatch!`, for example `dispatch!(call, cx, WindowCall => WindowReply { SetTags, Terminate })`, and returns the group's enum of replies or a `Refusal`. It names each variant once and has no wildcard, so that a routine without a handler does not compile and no call is answered with another variant's reply.
     - What is not a handler, but needs the server's state, is a method of `WindowServer`: `helpers.rs` has its own `impl` block.

     What the server puts in a data format of one group is in a module named after the format (`displays/display_state.rs`).
   - **The rest of `sugarplum-windowserver-base`:** `operations/` holds the methods of `WindowServer` that change something and note what happened in `Outgoing`. `scene.rs` and `scene/` hold `Scene`: the windows (`scene/window.rs`), their look, their order and their ordering groups. The rest of the top level holds the other parts of the state, each in a file named after its subject (`focus.rs`, `connection.rs`, `spaces.rs`; rule 14), and what mirrors no group of routines, such as `event_queue.rs` and `window_list.rs`.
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
     | "a binary plist, as sent" on a `Vec<u8>` | the existing `Plist`, which also holds one that does not read |

     Give a kind of property list its own type over `Plist` when it appears in several places or has rules of its own, as `SerializedColorSpace` and `PressureConfiguration` do. When its values are needed, decode it into a struct instead. Otherwise plain `Plist` is right.

   - **Decoded messages count as decoded.** The public request and reply structs of the `sugarplum-skylight-protocol` crates and `sugarplum-ipc` carry typed fields. Only the private structs that mirror the wire bytes, and C ABI signatures, hold raw words.
   - **Keep what you don't recognize.** Decode flags with `from_bits_retain` and give enums a catch-all variant when Apple's software chooses the value, so an unknown one is carried as sent.
   - **Raw is right** for counts, lengths and indexes, and for a value nobody understands yet. Say "not understood" or "as sent" in its comment, and give it a type once its meaning is known.
5. **Crate boundaries:**
   - `sugarplum-models`: pure shared data, IDs and geometry. It depends on no other workspace crate.
   - `sugarplum-env`: every environment variable the Rust crates read, as a typed value. It has no dependencies.
   - `sugarplum-paths`: every runtime path, as Linux and as Darling name it, and the creation of the runtime directories. It depends on `sugarplum-models` for the IDs in file names and on `sugarplum-env` for the overrides.
   - `sugarplum-keyboard`: which Mac key a Linux key is, which modifier it holds and what it types: the evdev key map, `uchr` keyboard layouts and the characters of key events (no I/O; builds and tests on macOS and Linux). It depends on `sugarplum-models` only.
   - `sugarplum-ipc`: the messages on WindowServer's socket as plain enums, and their encoding: `encode` and the sans-IO `MessageDecoder`. Declare a payload of bytes with `serde_bytes`, and add no field that a message doesn't use.
   - `sugarplum-skylight-protocol`, in `crates/skylight-protocol/meta`: Big Sur WindowServer's Mach (MIG) wire format (no I/O; builds and tests on macOS and Linux). It adds request validation to the crates it brings together, and has each group under the name of a module and the modules of `-base` directly: `sugarplum_skylight_protocol::window` is `sugarplum-skylight-protocol-window`, and `sugarplum_skylight_protocol::message` is the `message` of `sugarplum-skylight-protocol-base`.
     - `sugarplum-skylight-protocol-base`: message layouts, the generated routine table, the macros that declare messages, and what several groups share. It depends on `sugarplum-models` only.
     - One crate for each group of typed routines, in the folder of its name. A group depends on `-base`, and on another group only where its messages carry the other's types: `connection` on `session`, and `window` on `transaction`. Dev-dependencies are no exception.
     - What needs more than one group, such as the state machine, depends on `sugarplum-skylight-protocol`. What needs few of them, such as the Mach relay, names them.
   - `sugarplum-mach-relay`: forwards Mach messages between Darling and the compositor's socket; decodes nothing beyond descriptors. It also tells LaunchServices which app is in front, for WindowServer.
   - `sugarplum-windowserver-base`: all of WindowServer that needs no I/O (no Smithay, no sockets; builds and tests on macOS): the `WindowServer` state machine, which takes what clients send and the user's input, and returns what the clients are sent (`Outgoing`). It takes the modifier of each key and what keys type from `sugarplum-keyboard`.
6. **Global state:** no new global state outside `sugarplum-layer-readback` (one `static LIBRARY` in `readback.rs`, because its interposed C functions carry no context pointer; the window table, pacing, queue and presenter are plain values it holds). The only exceptions are thread-local reentrancy guards.
7. **Unsafe isolation:** `unsafe` lives only in `sugarplum-sys`, `sugarplum-layer-readback` (its C-ABI entry points and the pointer reads and writes in them; `SO_NOSIGPIPE` and the dispatch call it needs live in `sugarplum-sys`), and the small Smithay and `mmap` calls in `sugarplum-windowserver`.
   - Every `unsafe` block performs a single unsafe operation and carries a `// SAFETY:` comment explaining why the invariants hold (`clippy::undocumented_unsafe_blocks`, `clippy::multiple_unsafe_ops_per_block`, `clippy::missing_safety_doc`, `unsafe_op_in_unsafe_fn`).
   - Every other crate uses `#![forbid(unsafe_code)]`.
   - `sugarplum-sys` uses crate-level `#![allow(unsafe_code)]`, and `sugarplum-layer-readback` allows it per item. Both keep granular blocks, enforced by the safety lints above.
   - `unsafe` is for undefined behavior in our own process. A safe function whose misuse breaks another process or an outside contract, such as a raw write to a page that apps map, is not marked `unsafe`. Name it `_unvalidated`, list it under `disallowed-methods` in [`clippy.toml`](../clippy.toml) (`clippy::disallowed_methods`), and wrap it in functions that take typed values. Each use has an `#[expect(clippy::disallowed_methods, reason = "CORRECTNESS: …")]` that says why this call is right.
   - Every `#[allow]` and `#[expect]` has a specific `reason` (`clippy::allow_attributes_without_reason`).
8. **Darwin bindings:** all Darwin FFI lives in `sugarplum-sys` (one module per framework) behind safe typed functions. Late-bound symbols (HIToolbox and private symbols) remain cached in `OnceLock` behind typed functions returning `Result`. Use generated bindings for public CoreGraphics calls. QuartzCore methods may use generated bindings on objects the app hands over. Keep AppKit and QuartzCore out of the readback library's load commands ([why that works](https://github.com/SugarplumProject/macos-internals/blob/main/skylight-windows.md#framework-loading)). In C ABI signatures, preserve Apple's integer widths and convert to Rust types just inside the boundary.
9. **Documentation:** document public items as if for outside developers (`missing_docs`, `clippy::missing_errors_doc`, `clippy::missing_panics_doc`, `rustdoc::broken_intra_doc_links`). Requests and replies of the `sugarplum-skylight-protocol` crates have [a shape of their own](#documentation-of-requests-and-replies).
10. **Single-use helpers:** place a helper used by only one function inside that function (as a nested `fn` or closure), unless it has its own unit test. In `skylight/` of `sugarplum-windowserver-base`, a helper of one handler goes to the group's `helpers.rs` instead, unless it is a few lines nested in the handler (rule 1).
11. **`const fn` and `#[inline]`:** mark functions `const fn` where possible (`clippy::missing_const_for_fn`). Use `#[inline]` only on small, non-generic `pub` functions called from other crates.
12. **Logging and runtime paths:** use `tracing-appender` (`rolling::never`: blocking in the readback library, non-blocking in the compositor and the Mach relay) and resolve runtime paths exclusively through `sugarplum-paths` (`HostPath` and `DarlingPath`; only the `sugarplum-windowserver` binary calls `directories`).
13. **Test layout:** unit tests go in an inline `#[cfg(test)] mod tests { … }` at the bottom of the file they test. Tests that only need a crate's public API may go in the crate's `tests/` directory instead. A unit test sends a request with `ask` or `send` of `skylight/request.rs`, and only a malformed one or one on another port with `call` or `effects`. Never give a test module its own file under `src/`, except in the crates of the message groups (rule 1). A test of a message that needs `request::decode`, or a group its crate does not depend on, goes in `crates/skylight-protocol/meta/tests/`, in the file of its group.
   - **Test sockets go in `/tmp`,** not `std::env::temp_dir()`: a socket's path is limited to about 100 bytes, and `TMPDIR` can be long, as in `nix develop` on macOS.
14. **State in parts:** each field of `WindowServer` is a part: a struct in a file named after its subject that owns everything about it, such as `Scene` (the windows and their order) or `Focus` (the front app and who gets the keys). Don't add a loose map, set, `Option`, counter or next id to `WindowServer`. Put new state in the part whose subject it is, or make a new part if there is none. `config`, `backings` and `clock` are the exceptions.
   - **Choose the part by subject**, not by what is easy to reach: which app is in front belongs in `Focus`, although every connection has a process. State stays on `AppConnection` if it goes with the connection and no rule spans connections, as an app's own hot keys do.
   - **Private fields:** a part with a rule to keep or something to clean up has private fields, and its methods keep the rule. "Only written by" or "never overlap" in a field's comment means that it needs an owner. A plain record without rules may have public fields.
   - **A part knows no other part.** It may name another's id and value types, such as `WindowKey`, but neither holds nor takes the part. Its struct and methods name no `WindowServer`, `Outgoing`, `Event` or `Backings`, and no status codes; an `impl` block of `WindowServer` in the same file may. A part returns what changed, or a small error type. `WindowServer` then decides who is told and what is redrawn, and the handler which status the client gets.
   - **Cleanup is a method of the part**, for what goes with a connection or a window. Call it `forget_connection` or `forget_window` in a new part. `WindowServer` calls it and doesn't filter a part's collections itself.
   - **What spans parts is a method of `WindowServer`**, such as activating an app or releasing a window. A part's own methods are its interface and not helpers, so rule 10 doesn't apply to one with a single caller.

## Documentation of Requests and Replies

Every request and reply of the `sugarplum-skylight-protocol` crates has a one-paragraph summary, a list with fixed labels, and then anything else in ordinary paragraphs. [`scripts/check-mig-docs.py`](../scripts/check-mig-docs.py) enforces this in `just check`, and in the pre-commit hook (`just install-git-hooks`) for a commit that touches a `crates/skylight-protocol/*/src`.

```rust
/// `OrderWindow` (29210): put a window above or below another, or take it off the screen.
///
/// - **Client:** `SLSOrderWindow`.
/// - **Reply:** a status: 1000 for a window that does not exist or that the sender may not order.
/// - **Samples:** 5 in `goal27-mig-menu3`, all of a menu being taken off.

/// The reply to [`AddSurface`](super::AddSurface): the new surface.
///
/// - **Layout:** 40 bytes: a status of 0 and the surface.
```

The labels come in this order, each at most once, and each ends with a period:

| On | Label | Required | What it says |
| --- | --- | --- | --- |
| request | `Client` | no | The SkyLight function that sends it. |
| request | `Request` | no | What the fields don't show: the size, a port other than the connection port, descriptors, padding. |
| request | `Reply` | yes | Starts with `none` (no reply port), `a status`, `a boolean`, or a link to the reply's type. Then the statuses it can have. |
| request | `Samples` | yes | Starts with how many were recorded, as in the [reference](https://github.com/SugarplumProject/skylight-protocol/blob/main/windowserver-mig.md), or `none`. Then the recorded values. |
| reply | `Layout` | yes | Starts with the size, as `40 bytes`. |
| reply | `Samples` | no | As for a request. |

- **Samples** are the times the message was seen in the recordings of Apple's WindowServer on the Big Sur reference VM. A bare number counts the four `paired` recordings; an extra recording is named (``5 in `goal27-mig-menu3` ``). The number says how much evidence the documented values have.
- A request's summary starts with Apple's name for the routine and its id. A reply's starts with ``The reply to [`Request`]: ``, or with `The reply of the routines that` for a type that several share.
- A request names its reply in code too, as `RequestMessage::Reply`: `request! { OrderWindow = 29210 -> () { … } }`.
  - `()` is a status alone. Use it also for a routine whose clients send no reply port, if the server answers a request that has one.
  - `bool` is a status and a boolean, `NoReply` is no reply at all, and `ArrayReply<Self>` and `WordsReply<Self, N>` are the shapes that many routines share.
  - Give any other new reply a type of its own, also for a single value that has a type, such as a `SpaceId`. Use `WordsReply` in a new request only for words that have no type.
- The request links its reply's type. The checker compares the label with the type in the code, and names, ids and sizes too.
- This also covers the messages written by hand. Fields are documented as usual.

## Logging

- Use `tracing` with structured fields for Rust runtime diagnostics. Initialize `tracing-subscriber` through [`sugarplum-logging`](../crates/logging/src/lib.rs) at executable entry points. Embedded libraries such as the layer readback use a scoped dispatch so they preserve the host application's subscriber.
- Send the same events to stderr and an append-only file, both filtered by `SUGARPLUM_LOG`.
- Put routine lifecycle events at `info` and per-request, input, and frame diagnostics at `debug`.

## Environment Variables

Read every variable through [`sugarplum-env`](../crates/env/src/lib.rs). The naming rules are in [AGENTS.md](../AGENTS.md#tooling--repo-conventions).

## Unsafe Attributes per Crate

The lint levels come from the workspace. Each crate root only states whether it may use `unsafe`, because the workspace default is `deny`:

- `#![forbid(unsafe_code)]`: `sugarplum-models`, `sugarplum-env`, `sugarplum-paths`, `sugarplum-keyboard`, `sugarplum-ipc`, `sugarplum-windowserver-base`, `sugarplum-logging`, every `sugarplum-skylight-protocol` crate and `sugarplum-mach-relay`.
- `#![allow(unsafe_code)]`: `sugarplum-sys` and `sugarplum-windowserver`.
- `sugarplum-layer-readback` allows it on the items that need it.

## Darwin ABI Boundaries

These stay explicit in `sugarplum-sys`.

| Boundary | Why it stays explicit |
| --- | --- |
| HIToolbox | The installed generated bindings omit the TIS and `UCKeyTranslate` entry points, which only the key layout tests call. Resolve functions and exported pointer constants separately and cache only successes. |
| LaunchServices | No public API reports the front app. The private `_LSSetFrontApplicationLong` is loaded on first use, so the Mach relay starts without the framework. |
| Objective-C messages | The `msg_send!` calls read the private `CAContext`'s layer and `CALayer` properties. |
| CoreFoundation and CoreGraphics | The private `CGContextSetBaseCTM`, borrowed objects and bitmap release callbacks need explicit validity and ownership checks. |
| Darwin and shared memory | Mach messages, ports, libc calls and mapped pixels still cross raw pointer or synchronization boundaries. The safe wrappers own those checks. |

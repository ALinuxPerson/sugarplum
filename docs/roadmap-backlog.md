# Sugarplum roadmap backlog & post-1.0 plans

Detailed plans for post-milestone-7 goals, Apple bundled app tiers, and post-1.0 release maintenance, split from [ROADMAP.md](../ROADMAP.md).

### Apple WindowServer spike

[`ANALYSIS.md`](analysis/ANALYSIS.md) calls running Apple's WindowServer effectively impossible. That came from inspecting what the binary links to, and no run is recorded. The spike tests it. See the [roadmap entry](../ROADMAP.md#apple-windowserver-spike) for the time box.

The server code is in SkyLight, so Apple's SkyLight, CoreDisplay, QuartzCore and IOSurface stay, and what sits under them is faked. These are estimates from Big Sur SkyLight's imports. They show what it can call, not what it needs to start:

| Priority | To fake | Linux side | Expected effort |
| --- | --- | --- | --- |
| 1 | IOSurface kernel service | Shared memory, later dmabuf | Medium |
| 2 | A display (IOFramebuffer), as CoreDisplay sees it | DRM/KMS | Large, the main unknown |
| 3 | HID event system | libinput | Medium |
| 4 | GPU (IOAccelerator), or convincingly none | Nothing at first | Small if no GPU works, otherwise very large |
| 5 | Power management and display settings | Stubs | Small |
| 6 | Mach services it expects, names not yet known | launchd, stubs or Apple's daemons | Unknown |

CoreDisplay, IOSurface, IOAccelerator and QuartzCore make IOKit calls of their own, so the inventory records every service opened and method number called at run time.

Questions to answer:

- Does it start with no Metal device? SkyLight imports `CARenderSoftwareSetDestination`, but whether that path is used without a GPU is unverified.
- If it does, is unaccelerated compositing fast enough to use?
- How long is the list of IOKit methods and Mach services?

Switching the project over is a separate decision. It needs Apple's WindowServer to repeatedly show Calculator, take clicks and keys so that `2 + 3 =` gives `5`, and run at a usable speed.

### 25. WindowServer owns shared state

**Status:** [Verified on the configured VM](archive/checkpoints.md#darwin-process-identity-and-goal-25-acceptance).

SkyLight keeps state in each app process that Apple's WindowServer shares between all of them. Move it into `sugarplum-windowserver` first after milestone 7. SkyLight may cache it but not decide it.

WindowServer now allocates connection and window IDs, answers cross-process bounds, metadata and hit queries, decides window geometry, stacking and status-item placement, and owns the session’s Spaces model, keyboard modifiers, pointer position, mouse buttons, click counts and event timestamps. It sends the logical display mode at registration and reports the visible Dock bounds on request. See the [handoff](../HANDOFF.md) for verification.

1. **Replies.** The [IPC protocol](https://github.com/SugarplumProject/rust/blob/main/crates/ipc/src/lib.rs) carries synchronous query replies and geometry updates from the server.
2. **Window registry.** Global window and connection IDs. Geometry, order, level, opacity, tags, backing type and resolution live in the server, so window queries and hit testing cover every app.
3. **Layout and placement.** The server chooses the initial origin, preserves it for shapes in window coordinates, and applies level and stacking policy, including [shared status slots](archive/checkpoints.md#shared-status-items-on-drm).
4. **Spaces.** The [WindowServer model](https://github.com/SugarplumProject/rust/blob/main/crates/windowserver-base/src/spaces.rs) serves all processes through [Mach messages](https://github.com/SugarplumProject/skylight-protocol/blob/main/windowserver-mig/displays-and-spaces.md).
5. **Input.** The server tracks modifiers, Caps Lock, buttons, click counts and event times, and reports the pointer position to any app. Character translation can stay in SkyLight.
6. **Display.** The server reports its display configuration and the Dock rect instead of SkyLight's constants.

Rendering each app's Core Animation layers stays in the app. The server is a Linux binary, so work that needs Mach or `launchservicesd` stays on the Darwin side.

**Done:** Two apps get distinct window IDs, and each can find the other's window with its real owner. Caps Lock turned on in one app applies in the other. Status items from two processes don't overlap. A Space created by one process is listed in another. The offline tests pass, and so do the startup controls and `finder-browse`.

### 26. XPC shared memory in Darling

**Status:** not started.

Darling's libxpc leaves `xpc_shmem_create` and `xpc_shmem_map` as stubs, so one process cannot hand another a shared page over XPC. Apple's `launchservicesd` shares its session information page that way ([command 110](https://github.com/SugarplumProject/macos-internals/blob/main/launch-services.md#shared-information-page-command-110)); without it every client asks again and then makes a separate synchronous request for each fact the page would have held. While Finder tracks menus that is about 175 requests a second, and it is most of what keeps rapid menu clicks about 2 s behind where real macOS is about 1.2 s ([#60](https://github.com/SugarplumProject/sugarplum/issues/60)). Other clients of shared XPC memory will hit the same stub.

This is a Darling subsystem, so the [rules for Darling changes](../AGENTS.md#darling-changes) apply: use upstream's work if it exists, otherwise add the smallest patch that upstream could accept and offer it.

1. **Check upstream.** See whether a newer Darling implements the two calls, and whether a pin bump is cheaper than a patch.
2. **Implement the two calls.** The pinned darlingserver already has `mach_make_memory_entry_64`, so `xpc_shmem_create` can wrap a memory entry for the caller's region, the object can travel as a send right in an XPC message, and `xpc_shmem_map` can map it in the receiver. `xpc_shmem_create_readonly` and `_xpc_shmem_get_mach_port` follow from the same object. Verify first with a two-process test that a write in one process shows in the other.
3. **Give `launchservicesd` what it needs.** Time command 110 and check that the daemon's page reaches Finder and stays current when the front application changes.
4. **Measure.** Count Finder's requests to `launchservicesd` during `menu-perf` before and after, and record the rapid-click backlog.

**Done when** a two-process test shares a page through `xpc_shmem_create` and `xpc_shmem_map`, Finder no longer logs "Didn't get lsinfopage back from server", its `lsinfopage` requests during the `menu-perf` rapid phase drop from about 110 a second to a handful per process, and `menu-perf`, `menus`, `paired` and `finder-browse` pass.

### 23. Idiomatic Rust

The Rust crates grew around Apple's C ABI, and its integer conventions spread into code that does not need them. Clean this up after [goal 25](#25-windowserver-owns-shared-state), before later goals add more IPC messages and SkyLight calls. The list below is not exhaustive: more cleanups and refactors may turn up along the way.

1. **Typed IPC messages.** Replace the `OP_*` constants and the shared `AquaIpcMsg` fields, whose meaning depends on the opcode, with enums in the shared IPC crate (now [`sugarplum-ipc`](https://github.com/SugarplumProject/rust/blob/main/crates/ipc/src/lib.rs)). Separate client and server messages so that no code depends on opcode numbering. Keep the 64-byte wire format.
2. **Enums for other integer sets.** Space types, window and surface placement, screenshot reply codes, event kinds, event field numbers and CGError values. Name or share the remaining bare constants, such as button codes and the XKB offset.
3. **Smaller cleanups.** Return `Result` instead of collapsing it to `bool`, replace unclear boolean parameters and parallel arrays, and reject unknown compositor arguments.
4. **Review the rest.** The first survey did not review `sugarplum-sys` or `sugarplum-logging`, and only searched the DRM and winit backends.

The `abi!` signatures keep Apple's integer widths. Use matching transparent newtypes in signatures and decode opaque inputs at the boundary.

Items 2–4 were done together with a wider cleanup: the protocol and models crates, runtime paths, unsafe isolation, a SkyLight struct and a sans-IO WindowServer crate. [RUST_STYLE.md](https://github.com/SugarplumProject/rust/blob/main/docs/RUST_STYLE.md) keeps the rules that came out of it.

**Done:** Raw opcodes and status codes appear only where bytes or Apple's ABI are decoded and encoded. The offline tests pass, including `legacy_frame` with its bytes unchanged. The overlay checks in [AGENTS.md](../AGENTS.md#build--verification-workflows) pass, and so do the startup controls and `finder-browse`.

**Verified:** [Checkpoint 111](archive/checkpoints.md#goal-23-finishing-pass-and-acceptance) covers acceptance. [Checkpoint 113](archive/checkpoints.md#typed-input-and-skylight-ffi) covers the later refinements. The owner signed it off on December 15.

### 27. Apple's SkyLight as the client

**Status:** done on December 26: the app modes passed on Apple's SkyLight after ours was removed. Steps 1 and 2 were done on December 21, steps 3 and 4 on December 25, step 5 on December 26 (Calculator's window draws and takes clicks: `2 + 3 =` showed `5` on December 21, and since December 22 its menu bar shows and it takes typing: `4 + 5 =` showed `9`; since December 23 its View menu opens, switches it to Scientific and back, and closes; since December 24 TextEdit runs on it too, alone and beside Calculator, and so does Finder in its own modes and `menus`, and since December 25 Dock, SystemUIServer and ControlCenter, with all six on it in every mode and in the desktop session) ([#101](https://github.com/SugarplumProject/sugarplum/issues/101)). First findings are in [WindowServer's Mach protocol](https://github.com/SugarplumProject/skylight-protocol/blob/main/notes.md): 660 routines, of which the paired apps use at least 113, and yes, the client maps shared memory from the server, including window backing. Darling shares memory entries between processes but detaches one made over a host file, so for pages the server owns, such as the menu bar windows' backing, the relay will copy flushed regions into the compositor's buffers (decided December 21, not built yet). App content does not use that path: an inserted library reads the layer tree back in the app and presents it ([layer contexts](https://github.com/SugarplumProject/skylight-protocol/blob/main/notes.md#layer-contexts-without-a-render-server)). A darlingserver patch that keeps a file-backed entry on its file would remove the copy and is left for later ([#106](https://github.com/SugarplumProject/sugarplum/issues/106)). Step 2 passed: Apple's SkyLight connects to `sugarplum-windowserver` through the relay under Darling (`just vm-test mach-relay`). The source of our own SkyLight was removed on December 23, ahead of step 4: a build of the last commit that had it (`build-legacy-skylight.sh`) served the apps that had not moved yet, until step 5 removed that too.

Make `sugarplum-windowserver` speak Big Sur WindowServer's Mach (MIG) protocol so that apps run on Apple's own SkyLight, then remove the Rust SkyLight overlay. Our code then sits almost entirely on the WindowServer side, as the [rule to try Apple's binary first](../AGENTS.md#replacing-apple-components) asks. It is the middle path between today and the [spike](#apple-windowserver-spike):

| | Client | Wire | Server |
| --- | --- | --- | --- |
| Before | Rust SkyLight overlay over `SkyLightStock` | Our socket protocol and shared memory | `sugarplum-windowserver` |
| Goal 27 | Apple's SkyLight | Big Sur's Mach messages on `com.apple.windowserver.active` | `sugarplum-windowserver` |
| Spike | Apple's SkyLight | Big Sur's Mach messages | Apple's WindowServer on fake IOKit |

The spike showed that Apple's SkyLight in a second process can connect to `com.apple.windowserver.active` under Darling and create a window ([Apple's WindowServer](https://github.com/SugarplumProject/macos-internals/blob/main/windowserver.md#clients)). Its blocker was the pixel path, not Mach messaging.

- **Message table, generated.** The server code is in SkyLight, so Big Sur's SkyLight holds the server's dispatch table: message ID, routine, argument and reply sizes. Extract it with a script and generate the decoders from it. Fill in each routine's field layout from recordings on the Big Sur VM, with the [audit's](bigsur-reference-audit.md) DTrace tooling.
- **Thin Mach relay inside Darling.** It registers `com.apple.windowserver.active`, owns the real Mach ports, turns port rights and out-of-line memory into handles, and forwards raw messages to the compositor. It decodes nothing. It needs `unsafe`, so it joins `sugarplum-sys` or gets its own entry in [AGENTS.md](../AGENTS.md#repository-layout).
- **Handlers in `skylight/` of `sugarplum-windowserver-base`.** Decoding and every decision live in this I/O-free crate: the handlers in `skylight/`, which has the same groups as `sugarplum-skylight-protocol`, and the shared state they change beside it ([goal 25](#25-windowserver-owns-shared-state)).
- **Pixel path.** Keep one small overlay that overrides only `SLSSetWindowLayerContext` and does today's software readback. [Goal 28](#28-apples-render-server-behind-windowserver) replaces it.
- **Transition.** Apps on either SkyLight reach the same server state, so runners move one app at a time and `paired` keeps working throughout.

The audit's [rows by side](bigsur-reference-audit.md#rows-by-side-for-goals-27-and-28) say which checks feed this goal: rows decided in the overlay today become what the server must answer, and fixes on the server side carry over.

1. **Inventory (2–3 days).** Generate Big Sur's message table; record Calculator's startup traffic on the Big Sur VM; list what the client needs besides Mach messages (a graphical session before connecting, shared memory mapped from the server, event and notification ports). Stop and record why if the list is unmanageable.
2. **Mach relay and the connection handshake.**
3. **Calculator on Apple's SkyLight** with only the pixel override, TextEdit still on the Rust overlay.
4. **Move the rest:** Finder, Dock, SystemUIServer and ControlCenter.
5. **Remove our own SkyLight.** Done on December 26. `crates/skylight` and `crates/skylight-ffi` went on December 23, ahead of step 4; then the socket messages and handlers, scripts, prefix files and variables only it used. The state machine got typed methods instead of socket messages, the messages that are left are encoded with `postcard`, and `sugarplum-windowserver-mach` and `sugarplum-windowserver-base` became one crate with one `WindowServer`. Two crates were renamed:
   1. `sugarplum-protocol` becomes `sugarplum-ipc`. What is left in it is our own socket link: the relay, the harness's screenshots and window lists, and the readback library until [goal 28](#28-apples-render-server-behind-windowserver) removes it.
   2. `sugarplum-mig` becomes `sugarplum-skylight-protocol`. It holds Big Sur WindowServer's own protocol, and MIG is only the tool Apple generates it with. The name `sugarplum-protocol` is not reused, so older commits and issues stay unambiguous.

Questions: Does Big Sur's SkyLight map shared memory from the server (connection or window data, see audit E-5), and does Darling support that? How many routines does Calculator need for its first frame, and the paired apps? What does the extra hop (darlingserver, relay, socket) cost during menu tracking (#60)?

Each release in [goal 20](#20-newer-macos-one-release-at-a-time-up-to-tahoe) then needs a new message table and handler updates instead of export-signature work. [pearOS-bsd/SkyLight](https://github.com/pearOS-bsd/SkyLight) and [pearOS-bsd/WindowServer](https://github.com/pearOS-bsd/WindowServer) (BSD-2-Clause) reimplement this protocol for macOS 26 and 27 over Unix sockets. Their message IDs do not match Big Sur, but they are a reference for routine semantics, region and event-record formats. Decide whether they are only read as a reference before copying any code.

**Done:** Calculator shows `5` after `2 + 3 =` on the Debian VM using Apple's SkyLight, with no Rust SkyLight export except the pixel override. Then every runner passes on Apple's SkyLight and the Rust overlay is removed.

### 28. Apple's render server behind WindowServer

**Status:** not started ([#102](https://github.com/SugarplumProject/sugarplum/issues/102)).

Let window pixels reach WindowServer as they do on macOS, through the CoreAnimation render server (`com.apple.CARenderServer`, which Apple's WindowServer registered in the spike), and drop the last client override: `SLSSetWindowLayerContext` and its `renderInContext:` readback. On macOS the render server runs inside WindowServer, but its code is in QuartzCore ([Apple's WindowServer](https://github.com/SugarplumProject/macos-internals/blob/main/windowserver.md#render-server-in-quartzcore)). Host Apple's server first and write our own only if that is blocked.

- **Host Apple's server** in a process inside Darling, such as goal 27's relay, and register `com.apple.CARenderServer`. Apps commit their layer trees to it unchanged.
- **Get pixels per window.** Render each window's context into shared memory or an `IOSurface` with QuartzCore's own render calls, and hand the buffer to the compositor over goal 27's path. Avoid QuartzCore's display classes, which open displays through CoreDisplay, unless rendering cannot work without them.
- **Darling gaps.** Backing stores and commits cross processes as Mach shared memory and `IOSurface`s. Cross-process `IOSurfaceRoot` left the spike's window white ([IOSurface and IOKit](https://github.com/SugarplumProject/macos-internals/blob/main/iosurface-and-iokit.md)); shared memory may need the same darlingserver memory entries as [goal 26](#26-xpc-shared-memory-in-darling). Fix them under the [rules for Darling changes](../AGENTS.md#darling-changes).

The audit's pixel-path rows (S-1, M-4, M-5, R-1 to R-5) are this goal's checks.

1. **Inventory (2–3 days).** Start QuartzCore's render server in an isolated prefix; record what it asks for (IOKit services, CoreDisplay, GPU, entitlements, audit tokens) and what one app's commit needs (shared memory, `IOSurface`s, ports). Stop and record why if it needs a Metal device or a real display.
2. **One window's pixels:** one app's layer tree rendered by Apple's server into a buffer the compositor shows.
3. **All runners on the render server**; remove the override and the readback, and the `-NSWindowHostsLayersInWindowServer NO` argument if apps no longer need it (S-1).
4. **If Apple's server is blocked for good,** record the blockers in [HANDOFF.md](../HANDOFF.md) and decide whether to write our own.

Questions: Does `CARenderServerStart` run with no Metal device and no display, as `WindowServer -virtualonly` did? Which memory does a commit share with the server, and which of those does Darling support? Does software rendering in Apple's server keep up with today's readback ([goal 19](#19-gpu-acceleration), stage 1)?

**Done:** Calculator shows `5` after `2 + 3 =` on the Debian VM with its pixels rendered by the render server and no client SkyLight override. Then every runner passes without the override.

### 29. Split into repositories under SugarplumProject

**Status:** done on December 27, 2026 ([#128](https://github.com/SugarplumProject/sugarplum/issues/128)). A fresh clone with empty Docker volumes builds everything and passes `paired`, and each repository passes its own checks alone.

Move the project from `ALinuxPerson/sugarplum` to the [SugarplumProject](https://github.com/SugarplumProject) organization, which we own, and split this repository into a few that are useful on their own. Our Darling patches become commits in real forks of Darling. A metarepo ties it all together and pins a tested combination as Git submodules. All repositories are public, and so is the project board.

| Repository | Holds | From here |
| --- | --- | --- |
| `sugarplum` (the metarepo) | Roadmap, handoff, agent rules, all issues, the integration harness with the Big Sur recording tools, the session files, the pinned versions of the others | This repository, transferred, with whatever is not listed below: the root docs and the rest of `docs/`, `harness/`, `session/`, `config/cache-allowlists/`, `scripts/extract-media.sh`, the scripts that build Darling and dyld, the Darling archive's manifest and checksum in `dist/`, `flake.nix`, `Justfile` |
| `rust` | All our Rust code: the compositor, its Mach relay, the readback library, the protocol crates and the crates they share | Extracted: `crates/`, the Cargo workspace, its two builds, its checks, its style guide and the IPC contract |
| `skylight-protocol` | Documentation only: Big Sur WindowServer's Mach protocol | Extracted: the reference, the internals note on the protocol, the message table |
| `compat` | The small libraries and stand-ins that get Big Sur's binaries running on Darling | Extracted: the overlay libraries, and the shims with our `runningboardd` |
| `macos-internals` | Notes on how macOS works | Extracted: the other internals notes |
| `darling` | A GitHub fork of [darlinghq/darling](https://github.com/darlinghq/darling) with our fixes | The two `mldr` fixes, as commits |
| `darlingserver`, `darling-iokitd`, `darling-dyld` | Forks of the three Darling submodules we change, under their upstream names | The patches to them, as commits |

- **The Rust code stays together.** The protocol crates and the server change together: of 52 commits that touched the protocol crates from December 24 to 26, 38 also touched the server or the relay. `rust`, `compat` and the documentation repositories do not depend on each other to build.
- **The harness stays in the metarepo**, because it tests the combination and builds every part. The recording tools (`harness/macos-probe/`, `skylight-mig-table.py`) stay with it, because they use its VM scripts. [Goal 31](#31-the-test-harness-as-a-python-library) is the time to reconsider splitting off its generic part.
- **The builds are split** along the future borders: [`scripts/build-mach-o.sh`](https://github.com/SugarplumProject/rust/blob/main/scripts/build-mach-o.sh) (`rust`), the scripts in [`compat/`](https://github.com/SugarplumProject/compat/blob/main/README.md), which build with nothing else checked out, and [`harness/probes/build.sh`](../harness/probes/build.sh). The metarepo tells each where to write and where Apple's files are. The few lines that reject chained fixups may be repeated in each repository. The readback library's symbol table holds the path it was built in, so its hash changes when `rust` moves.
- **The message table** lives with the documentation. Its generator stays in the harness and also writes `table.rs`, which `rust` keeps, so that `rust` builds alone.
- **Reference and code** can no longer change in one commit. The rule in [AGENTS.md](../AGENTS.md#tooling--repo-conventions) becomes two linked commits.
- **Issues live only in the metarepo.** They are disabled in every other repository, the forks included. Each README and the repository's website link lead to the metarepo's issues, except that `rust`'s website link leads to its [API documentation](https://sugarplumproject.github.io/rust/). References in the other repositories, in files and in commit messages, name it in full: `SugarplumProject/sugarplum#128`.
- **Project board.** It belonged to a user account, so it was recreated as the organization's [public board](https://github.com/orgs/SugarplumProject/projects/1).
- **Markdown links** are checked by [lychee](https://github.com/lycheeverse/lychee) from each repository's `flake.nix` (`just check-links`). Links between future repositories become web links when their target is extracted, and lychee can check those too.
- **Licenses.** The new repositories use MPL-2.0 like this one. The forks keep Darling's licenses, and the files we add keep their own headers.
- **Fork branches.** Each fork leaves upstream's default branch untouched and has a `sugarplum` branch: our pinned upstream commit plus one commit per fix, so that each fix can be offered upstream as a pull request. When the pin moves, the branch is rebased. The branch's old tip is tagged before every rebase, so that every submodule commit the metarepo ever pinned stays reachable. The [rules for Darling changes](../AGENTS.md#darling-changes) (small, temporary, upstream first) then apply to commits instead of patch files.
- **Submodule URLs.** Darling's 159 submodules have relative URLs such as `../darlingserver.git`, which in our fork would point at repositories the organization does not have. On our branch, `.gitmodules` names our forks for the three we fork and upstream by absolute URL for the other 156. That commit is ours only and is not offered upstream.
- **The dyld cache probe** is a separate branch of the `darling-dyld` fork, because the stock dyld must stay stock. The `darling` fork keeps pinning the stock one, so the metarepo pins the probe's commit separately.

1. **Cut the dependencies in place** (done): the overlays and shims are in `compat/`, the session files in `session/`, the test programs in `harness/probes/`, the builds are split and lychee checks the links. The files staged for the VM stayed byte-identical, apart from comments and two removed scripts.
2. **Transfer** this repository to the organization (done), with its history, issues, issue numbers and links between issues, and recreate the project board there. GitHub redirects the old address, except for links to a single issue, so the files now have the new one.
3. **Extract the documentation** (done), with its history: `skylight-protocol` and `macos-internals`, submodules in top-level folders. In their older commit messages, `sugarplum#N` is an issue here. Each extracted repository gets its own checks, license and README, the links to and from it become web links, and the metarepo pins it.
4. **Extract the code** (done), with its history: `compat` and `rust`, submodules in top-level folders. Rust and its tools are only in `rust`'s dev shell, which the metarepo's builds and checks call. The agent lock of the metarepo covers its submodules.
5. **Move the Darling changes into the forks** (done). Each fix is a commit in our fork, pinned here in `darling` and `darling-dyld`, whose folders stay empty ([how](DARLING_FORKS.md)). The build, the dyld probe and the harness scripts fetch the pinned commits, and `patches/` is gone. The dyld probe, `mldr` and `darlingserver` came out byte-identical, and `paired` and `finder` pass on the new Darling.

**Done:** a fresh clone of the metarepo builds everything and passes `paired` on the Debian VM, each extracted repository passes its own checks without the others checked out beside it, and no code lives in two places except the fixups check. Darling built from the forks passes the same VM checks as the patched build, and `patches/` is gone. Issues are open only in the metarepo, and every other repository links to them.

### 30. Protocol reference and internals notes as books

**Status:** not started ([#129](https://github.com/SugarplumProject/sugarplum/issues/129)).

Publish the WindowServer protocol reference and the macOS internals notes as two [mdBook](https://rust-lang.github.io/mdBook/) sites, one from each repository of [goal 29](#29-split-into-repositories-under-sugarplumproject), so that people can read them without browsing the source. They stay plain Markdown, and the evidence tags, such as **[mac]** and **[binary]**, are explained at the front of each.

**Done:** both books build in their repository's checks with no broken links and are published, with a chapter order and an introduction written for a reader who does not know this project.

### 31. The test harness as a Python library

**Status:** not started, blocked by goal 27 ([#130](https://github.com/SugarplumProject/sugarplum/issues/130)).

Rewrite the harness that tests `sugarplum-windowserver` on the VM as a Python library, so that a test is a short scenario: steps, and assertions on the server's state. Today `harness/tests` has 51 shell scripts (about 7,400 lines) and `harness/vm` 18 more, and 12 of them embed Python. [`sugarplum-vm-native-events.sh`](../harness/tests/sugarplum-vm-native-events.sh) holds six modes, and its offline test has to cut functions out of it with `sed` and `eval`. Many checks search log lines or are left to a person looking at screenshots: `paired` long had a step that clicked the wrong app's window and still passed, because nothing checked which window was in front.

- **One package, one module per concern:** the VM and its transport, prefixes, the compositor (winit and DRM), launching apps and daemons, input, the server's state (window list, front window, menus, logs), evidence and reports.
- **Assert on state**, not on pixels or log text, wherever the server can report the state.
- **Keep what works:** prefixes assembled from declared layers, cleanup on every exit path, thermal handling, the stock dyld check, calibrated uinput input, window lists from the compositor, one evidence directory per run, and offline tests that include input a check must refuse.
- **Same commands.** `just vm-test <mode>` keeps its mode names and its behavior from outside.
- **Standard library first.** A dependency comes from the flake, and reaches the VM with the staged harness, never by a global install there.
- **Not included:** `harness/macos-probe`, the tools that record Big Sur. Scripts that run inside Darling or the SDDM session (`session`, `compat/shims`) may stay shell.

It starts after goal 27, because moving every runner to Apple's SkyLight and dropping the pinned one removes much of what would otherwise be ported. It and goal 29 do not block each other, since the harness stays in the metarepo, but doing this one first leaves fewer scripts to untangle there.

1. **Answer the questions** below, then build the core modules with their offline tests in `just check`.
2. **Port one mode at a time.** The Python version must pass on the VM, and fail on a deliberate break, before its shell version is removed in the same change.
3. **Clean up:** remove the shared shell scripts nothing uses any more, and update the [harness README](../harness/README.md) and the [VM testing notes](VM_TESTING.md).

Questions: pytest, or a small runner of our own? Does the library run on the Mac and drive the VM over SSH, or on the VM as the scripts do now? Which tests could run the compositor alone in the Linux container, without Darling? How much of `harness/vm`, which also sets up and starts the VMs, moves over?

**Done:** every `just vm-test` mode still wanted runs from the library and passes on the Debian VM, the shell runners it replaces are gone, the library's own tests run in `just check`, and adding a scenario needs only a new test file.

### 8. Retina scaling

WindowServer and SkyLight support both 1× and 2× HiDPI modes for the 1280×800 desktop (`--scale <1|2>` / `SUGARPLUM_WINDOWSERVER_SCALE`, auto-selecting `2` on outputs with scale `> 1.0`). [Stage 1](archive/checkpoints.md#retina-scaling-stage-1-on-winit) scales the desktop cleanly on HiDPI displays (`winit` via [`Layout::at_scale`](https://github.com/SugarplumProject/rust/blob/main/crates/windowserver/src/scene.rs) and DRM via [`Layout::fit`](https://github.com/SugarplumProject/rust/blob/main/crates/windowserver/src/scene.rs)), and [stage 2](archive/checkpoints.md#retina-scaling-stage-2) enables native 2× backing resolution (`2560×1600`) across AppKit, HIToolbox, Dock, and IPC screenshots.

1. **Right size.** [Verified on the configured VM](archive/checkpoints.md#retina-scaling-stage-1-on-winit). In the winit backend, scale the desktop by the host window's scale factor, the same way the DRM backend uses [`Layout::fit`](https://github.com/SugarplumProject/rust/blob/main/crates/windowserver/src/scene.rs), and map pointer input through the same layout. The UI is the right size but blurry or blocky, because it is still drawn at 1×.
2. **Sharp text and images.** [Verified on the configured VM](archive/checkpoints.md#retina-scaling-stage-2). Report a 2× display mode: 1280×800 points backed by 2560×1600 pixels. AppKit then sets a backing scale factor of 2 and draws every window at double resolution, as on a Retina Mac. SkyLight's window buffers, shared-memory sizes and `renderInContext:` readback work in pixels, while window frames and input stay in points. The compositor draws 2× buffers 1:1 on the physical display and saves full-pixel screenshots; Apple's 2× cursors are covered by [goal 9](#9-mac-cursors).
3. **Fractional host scales.** For a host scale such as 1.5, render at 2× and let the compositor scale down, which is how macOS's own "looks like" display modes work. Offer those modes, and a choice of desktop size, in the Displays pane once [goal 14](#14-settings-and-menu-extras-control-linux) connects it.

**Done:** On a HiDPI host the menu bar and windows are the same physical size as native apps. Text is sharp at 2× and at a fractional host scale. Clicks land on the right controls at every scale. The startup controls and `finder-browse` pass at 1× and 2×, and screenshots are saved at full pixel resolution.

### 9. Mac cursors

The compositor draws its own arrow ([cursor.rs](https://github.com/SugarplumProject/rust/blob/main/crates/windowserver/src/cursor.rs)) in software on the DRM backend, and the nested winit backend shows the host's cursor. When an app asks for an I-beam, a resize arrow or its own cursor, the server stores the cursor's name, but not its pixels, and the cursor on screen does not change ([messages](https://github.com/SugarplumProject/skylight-protocol/blob/main/windowserver-mig/events.md#setregisteredcursor)). Only hiding it while typing works. Two separate pieces are missing:

1. **macOS's cursor shapes.** Trace which SkyLight cursor calls Big Sur's AppKit makes: system cursors, cursors registered from app image data, show, hide, obscure-until-moved, and cursor position. Verify each signature against the pinned cache before implementing it. Send the cursor image (pixels, size, hotspot and scale) to the compositor over IPC, through shared memory like window buffers. As on macOS, the active app controls the cursor. Load Apple's own system cursor images, including the 2× versions, from the extracted HIServices resources, so even the empty desktop shows Apple's arrow. Keep the built-in arrow only as a fallback before those are loaded.
2. **Hardware cursor.** On the DRM backend, put the cursor on the display's cursor plane through Smithay's DRM compositor, so moving the pointer no longer redraws the whole frame. virtio-gpu offers a cursor plane, typically 64×64. Fall back to drawing in software when an image doesn't fit or no plane is free. On the winit backend, give the image to the host compositor as a custom cursor, so the host draws it. Screenshots keep drawing the cursor from the same image.

**Done:** The cursor shows an I-beam over TextEdit's text, resize arrows at window edges, and Apple's arrow on the desktop and menu bar. It hides while typing and comes back when the mouse moves. On the DRM backend the cursor uses the cursor plane, and pointer motion alone redraws no frames. At 2× the cursor is sharp and the hotspot stays exact.

### 10. loginwindow runs the session

On macOS, loginwindow owns the logged-in session as well as the login screen. It starts the session's apps, relaunches Finder when it quits, and shows Force Quit (⌥⌘⎋) and the Restart, Shut Down and Log Out dialogs. Run Apple's loginwindow inside the [Sugarplum SDDM session](../ROADMAP.md#owned-display-stack) after login, in place of the launcher's own Finder and Dock startup from milestone 7. First trace what it needs, such as session registration in SkyLight, authorization, OpenDirectory and per-user launchd. Then stub or implement one demonstrated dependency at a time.

**Done:** Log in through SDDM, and loginwindow starts Finder and Dock. Force Quit lists the running apps and quits Calculator. Log Out from the Apple menu ends the session and returns to the greeter.

### 11. Linux apps beside Mac apps

`sugarplum-windowserver` accepts only SkyLight clients today and has no Wayland client socket. The model is XQuartz's rootless mode, which gives X11 windows real Aqua frames.

1. Accept Wayland clients through xdg-shell, xdg-decoration, `wl_shm` and linux-dmabuf. Run Xwayland for X11 apps. Start with one full-screen client without a Mac frame, which is all the [setup screen](#18-install-from-your-own-macos-media) needs. That part is done when a full-screen Linux app runs and takes keyboard and pointer input on a machine with no Apple files and no Darling running.
2. Start one bridge process inside Darling for each Linux app. It is a small AppKit app that takes its name and icon from the app's `.desktop` file and owns one `NSWindow` for each Linux toplevel. AppKit draws the title bar, window buttons, shadow and resize edges. The compositor draws the Linux client's buffer into the window's content area. The Linux app then gets a Dock tile, a ⌘-Tab entry, a Window menu entry and its name in the menu bar.
3. Route input by hit test: the content area goes to the Wayland client, and the frame goes to the bridge window through SkyLight. Turn an `NSWindow` resize into an `xdg_toplevel` configure, and size the frame to the client's next commit. Place `xdg_popup` menus relative to the bridge window.
4. Later, bridge the clipboard and drag and drop. Show the app's menus in the Mac menu bar when it exports them over DBusMenu.

GTK 3, GTK 4 and libadwaita apps draw their own frames and ignore server-side decorations, so they would get two frames. Hide the AppKit title bar for them, using a full-size content view without a title. Qt and KDE apps, Firefox, Electron, and SDL or GLFW apps through libdecor accept server-side frames.

**Done:** A Qt app such as Kate and Calculator are on screen together, and the Linux window has an Aqua title bar. The window buttons close, minimize and zoom it, and dragging moves and resizes it. Focus, the menu bar and ⌘-Tab switch between the two apps, and typed text lands in the focused app.

### 12. Notifications

In Big Sur, apps post notifications through the UserNotifications framework to the `usernoted` daemon. NotificationCenter.app draws the banners and the panel with notifications and widgets, which opens from the clock in the menu bar. ControlCenter owns that clock, so this goal follows milestone 7's ControlCenter evaluation.

1. **Mac apps to Notification Center.** Run `usernoted` and NotificationCenter.app. A test app asks for permission, posts a banner with an action button, and receives the click. Do Not Disturb, and widgets (which need `chronod` and WidgetKit), come after banners and the panel work.
2. **Linux apps to Notification Center.** A host service owns the freedesktop notification D-Bus name (`org.freedesktop.Notifications`) and forwards each notification into Darling. There it is posted under the Linux app's [bridge app](#11-linux-apps-beside-mac-apps) from goal 11, so the banner shows the app's name and icon and appears in its own group in the panel. Clicks and action buttons go back as D-Bus `ActionInvoked` and `NotificationClosed` signals. Apps that use the GTK or KDE notification portals reach the same D-Bus name.
3. **Fallback.** If NotificationCenter.app can't run yet, forward Mac notifications out to a Linux notification daemon instead, so apps that rely on them stay usable.

**Done:** A Mac test app and a Linux app (`notify-send`, then a real app such as Thunderbird) both show banners in Apple's style. Clicking one activates the right app, an action button reaches the app that posted it, and both stay in the panel grouped by app.

### 13. Linux tray icons in the menu bar

Linux apps put status icons in the system tray, such as a chat app's unread badge, a download client or a VPN toggle. They should appear as menu extras on the right of the Mac menu bar, beside Apple's own.

Mac apps' own status items (`NSStatusItem`) come first. They are small windows in the menu bar that SkyLight places, so they arrive with milestone 7's menu extras work. Linux tray icons then use the same mechanism:

1. **Tray host.** A host service registers as the freedesktop tray watcher and host (StatusNotifierItem over D-Bus, `org.kde.StatusNotifierWatcher`). KDE and Qt apps, Electron apps and GTK apps through libayatana-appindicator use it. Old X11 tray icons (XEmbed) from Xwayland apps go through a converter such as KDE's `xembedsniproxy`.
2. **One status item per icon.** Each tray icon becomes an `NSStatusItem`, owned by the app's [bridge app](#11-linux-apps-beside-mac-apps) from goal 11. Tray-only apps without windows get a bridge app with no Dock tile. Icons arrive as theme icon names or raw pixels. Turn monochrome "symbolic" icons into template images so they match the menu bar's light and dark appearance, and keep colored icons as they are.
3. **Clicks and menus.** A left click sends `Activate`, and scrolling sends `Scroll`. The item's menu comes from DBusMenu and is rebuilt as an `NSMenu`, with submenus, check marks, radio items, disabled items and icons, and it updates live when the app changes it. Tooltips, and "needs attention" icons, are passed through. Passive items are hidden, as Linux trays do.
4. **No duplicates.** Linux applets that repeat Apple's own extras, such as the network or volume applet, would show twice once [goal 14](#14-settings-and-menu-extras-control-linux) connects Apple's extras. Hide those by default and let the user choose.

**Done:** A Mac app's status item appears and opens its menu. A Linux tray app, for example a chat or download client, shows its icon in the menu bar. Its menu opens with working check marks and submenus, a menu change appears without restarting, and clicking the icon raises its window. The icon follows light and dark menu bar appearance, and quitting the app removes it.

### 14. Settings and menu extras control Linux

Apple's System Preferences panes and ControlCenter's menu extras should change and show the Linux settings behind them, so the session needs no Linux settings app. Implement each setting once, at the macOS service the panes, menu extras and other apps all read, rather than inside one pane:

| Setting | macOS side | Linux side |
| --- | --- | --- |
| Displays: resolution, scaling, arrangement | SkyLight's display configuration calls | `sugarplum-windowserver` outputs and DRM modes |
| Keyboard layout and input sources | HIToolbox input sources | The HIToolbox preferences that the harness and the session launcher write from an XKB layout name |
| Sound: volume, output device | CoreAudio, through Darling's audio backend | PipeWire |
| Battery and power | IOKit power sources | UPower and logind |
| Network and Wi-Fi | SystemConfiguration (`configd`) | NetworkManager |
| Date and time | The time zone and clock settings | systemd-timedated |
| Bluetooth | IOBluetooth | BlueZ |

Go roughly in table order: the compositor already owns displays and keyboard layouts, and Bluetooth has the largest private API. Changes made on the Linux side must show up on the Mac side without a restart, and the other way round.

**A Sugarplum pane.** Settings that have no Apple equivalent get their own preference pane, an `sugarplum.prefPane` bundle installed in the prefix's `/Library/PreferencePanes`. System Preferences lists it with other third-party panes. It holds:

- Linux integration: which [tray icons](#13-linux-tray-icons-in-the-menu-bar) to hide, notification forwarding, and how [Linux app frames](#11-linux-apps-beside-mac-apps) are drawn, overall and per app.
- The default session for the [login screen](#16-loginwindow-is-the-login-screen).
- Display overrides that Displays can't express, such as the desktop scale on a fractional host.
- Diagnostics: log level, collecting logs into one archive, and an About section with the Darling commit, macOS build and cache identity.
- Repairing the install by running the [setup command](#18-install-from-your-own-macos-media) again.

Keep one configuration file on the Linux side, such as `~/.config/sugarplum/config.toml`, as the source of truth. The pane edits it, and the windowserver and bridges reload it without a restart. The same settings then also work from Linux without the Mac UI. Changes that need root, such as the login screen defaults, go through a Linux helper authorized by polkit. Settings that Apple's panes already cover stay in Apple's panes. On Big Sur, System Preferences loads third-party panes into its own process. Ventura's System Settings still lists them, but shows them from a separate process, which needs the same cross-process view hosting as SwiftUI's remote views.

**Done:** Changing the resolution in Displays changes the DRM mode. The ControlCenter volume slider changes PipeWire's volume, and a change made with `wpctl` moves the slider. The Wi-Fi menu lists networks and joins one. The battery percentage matches UPower on real hardware. The Sugarplum pane appears in System Preferences, and hiding a tray icon there removes it from the menu bar without a restart.

### 15. Finder and Linux share files and apps

Finder and Linux apps should treat the same disks, files and apps as one system.

1. **Drives.** Back DiskArbitration with udisks2. A USB drive shows up on the desktop and in Finder's sidebar under `/Volumes`, and ejecting it in Finder unmounts it on Linux.
2. **Trash.** Finder's Trash and the freedesktop Trash that Linux file managers use (`~/.local/share/Trash`) are the same Trash. Files deleted on either side can be restored on either side.
3. **Apps and file types.** Register Linux `.desktop` apps in LaunchServices, launching them through goal 11's bridge apps. Map MIME types to UTIs (uniform type identifiers) so file associations work both ways. Linux apps then appear in Launchpad, the Applications folder and "Open With", and Mac apps appear in Linux "Open with" menus through generated `.desktop` files.
4. **Search.** Spotlight finds Linux files and apps. Start with names and file types and add contents later.
5. **Metadata.** Check that Finder tags, comments and other extended attributes survive on Linux filesystems.

**Done:** A USB drive appears on the desktop, opens and ejects. A file deleted in Finder appears in Dolphin's Trash and the other way round. "Open With" for a text file lists Kate beside TextEdit, and an `.odt` file opens LibreOffice by default. Spotlight finds a Linux app by name and launches it.

### 24. Custom icons and appearance

Let the desktop use other icons, and follow the Linux theme's light or dark mode and colors. Apple's frameworks keep drawing the UI. Icons are converted on the user's machine from themes installed there, and the project ships no Apple files.

1. **System icons from a Linux theme.** Convert a freedesktop icon theme (Breeze, Papirus and so on) to `.icns` and use it for folders, document types, Trash and disks in the prefix's copy of `CoreTypes.bundle`. Keep Apple's originals, use them where the theme has no match, and restore them when theming is turned off.
2. **App icons.** Optionally replace a Mac app's icon with the theme's icon for its Linux counterpart, without editing Apple's app bundles if macOS custom icons are enough.
3. **Per-item custom icons.** Check that Apple's own way works: pasting an icon in Get Info on a file, folder or app, and `NSWorkspace`'s `setIcon:forFile:`, including after a relaunch.
4. **Icon cache.** Clear or invalidate the IconServices cache when icons change. IconServices has [only been verified in an isolated test prefix](archive/checkpoints.md#big-sur-iconservices-on-drm), and Finder still shows placeholders for text files, so both come first.
5. **Light and dark.** Map the Linux color scheme to `AppleInterfaceStyle`.
6. **Accent and highlight color.** Map the Linux accent color to the nearest of Big Sur's fixed accents (`AppleAccentColor`), and the selection color to `AppleHighlightColor`, which takes any RGB value.
7. **Settings.** Read the Linux values through the XDG desktop portal or the KDE and GNOME settings. The [Sugarplum session](#14-settings-and-menu-extras-control-linux) may have neither running, so `config.toml` can also set them. Running apps must update without a restart, which depends on Apple's distributed notifications working.

**Out of scope:** full color palettes, control shapes and window decorations from Qt or GTK themes, and replacing the sidebar and toolbar glyphs in Apple's asset catalogs.

**Done:** Switching the Linux icon theme changes Finder's folder and document icons and the Dock's Trash, and turning theming off restores Apple's. A custom icon pasted onto a folder survives a relaunch. Changing light or dark mode, the accent color and the highlight color on the Linux side updates open Finder and TextEdit windows without a restart.

### 16. loginwindow is the login screen

Replace the SDDM greeter with `sugarplum-windowserver` running loginwindow. Linux PAM must still check passwords, and Darling is not a security boundary, so keep the privileged part on Linux. Use [LightDM](https://github.com/canonical/lightdm) as the display manager and make the Darling side its greeter, running as an unprivileged greeter user. LightDM is chosen over greetd because it supports fast user switching and lists the installed sessions. A shim, such as an OpenDirectory node or an authorization plugin, sends the user name and password from loginwindow to a small Linux helper that speaks LightDM's greeter protocol. LightDM runs PAM and starts the chosen session, which for Sugarplum starts goal 10. This goal touches the most private services of any of them: SecurityAgent, authd, opendirectoryd and the FileVault UI.

1. **One user.** Log in, log out and return to loginwindow.
2. **Several users.** List Linux users and their AccountsService pictures in loginwindow's user list. Logging in as different users one after another mostly follows from step 1, but two parts are not automatic:
   - Each user gets their own Darling prefix. Share the extracted Apple files read-only between prefixes instead of copying several gigabytes per user.
   - The windowserver socket and window buffers use fixed paths in host `/tmp/sugarplum` ([`sugarplum-paths`](https://github.com/SugarplumProject/rust/blob/main/crates/paths/src/lib.rs)), so two sessions would collide and one user could read another's windows. Move them to each user's `XDG_RUNTIME_DIR`, readable only by that user.
3. **Fast user switching.** Choose another user from the user menu in the menu bar, or from loginwindow's "Switch User". LightDM starts a greeter on a new VT and the first session keeps running. Each user's session runs its own `sugarplum-windowserver` on its own VT, and logind hands over the display on each switch, which the [DRM backend](../ROADMAP.md#owned-display-stack) already handles by pausing while inactive.
4. **Choosing the desktop.** loginwindow has no session chooser, so add one as a menu extra in its menu bar, next to the input source menu. It lists LightDM's sessions (Sugarplum, KDE Plasma and any other installed Wayland or X11 session) and remembers each user's last choice. If the menu extra can't be added, inject a pop-up button below the password field with an inserted library, the way the [startup probe](https://github.com/SugarplumProject/compat/blob/main/src/app_startup_metadata_probe.c) is inserted. When a user picks another desktop, the greeter's windowserver releases the display and LightDM starts that session. Logging out of it returns to loginwindow.

**Done:** The VM boots to loginwindow's user list. A wrong password shakes the field, and the right one opens the desktop. Two users log in at the same time, switch back and forth without either session closing, and neither can open the other's windowserver socket or window buffers. One user picks KDE Plasma from the session menu and the other picks Sugarplum. Log Out returns to loginwindow. A text console login still works if the greeter crashes.

### 17. Apple boot screen

Mac firmware and `boot.efi` draw the boot screen before macOS runs, so there is no macOS code to run here. Recreate its look instead. A Plymouth theme shows the logo and progress bar. It then hands the display to `sugarplum-windowserver` without a blank frame (`plymouth quit --retain-splash`, as display managers do), so the logo stays up until loginwindow appears. Hide the boot loader menu and kernel messages. Extract the logo from the user's own installer media at install time, as [extract-media.sh](../scripts/extract-media.sh) does for other Apple resources, and never commit it.

**Done:** From power-on the screen shows the logo and progress bar, then loginwindow, with no text console or flicker.

### 18. Install from your own macOS media

**Status:** planned on December 24, 2026, not started ([#17](https://github.com/SugarplumProject/sugarplum/issues/17), first version [#23](https://github.com/SugarplumProject/sugarplum/issues/23)). Nothing below has been tested yet; step 0 checks the assumptions.

Turn a Debian machine into a Sugarplum machine from the user's own `InstallAssistant.pkg`, so the project never distributes Apple files, and update it later without touching user data. This replaces the hand staging in [HANDOFF.md](../HANDOFF.md).

**Why not package today's setup:** a prefix mixes Apple's files, our overlays and user files, so rebuilding a stale one deletes the user's. The login session runs scripts from the test harness, `just deploy` replaces files one by one with no version or rollback, and Darling is installed globally in `/usr/local`.

**Layout: immutable images and a thin prefix.**

| Path | Holds |
| --- | --- |
| `/opt/sugarplum/payload/` | What the package ships: Darling, overlays, `sugarplum-windowserver`, session files. No Apple files. |
| `/opt/sugarplum/apple/<build>/` | What setup extracts from the user's installer, including the shared cache |
| `/opt/sugarplum/images/<id>/` | A complete read-only system made from the two above, hard-linked to save space |
| `/opt/sugarplum/current` | Link to the active image |
| `~/.local/share/sugarplum/prefix/` | Each user's prefix: only what the user and the running system write |
| `$XDG_RUNTIME_DIR/sugarplum/` | Sockets and window buffers, as [goal 16](#16-loginwindow-is-the-login-screen) needs. Not possible before December 26, because the pinned build of our own SkyLight used `/tmp/sugarplum`. |
| `/etc/sugarplum/dsmos-key` | The decryption key |

Darling already mounts its system directory as the read-only lower layer under the prefix. With the complete system in that layer, an update switches the layer and keeps the prefix. This needs Darling built with `CMAKE_INSTALL_PREFIX=/opt/sugarplum/current` and, as far as we know, no new patch. The setuid launcher only uses its compiled-in path, so a machine has one active image. Leave Darling's `binfmt.d` files out of the package.

**Package and command.** A Debian package, `sugarplum-desktop`, installs without questions. One `sugarplum` command has `setup`, `set-key`, `status`, `update`, `rollback`, `report` and `uninstall`.

**Setup** checks the installer's build and the cache identity, extracts, builds the image and registers the login session. Running it again repairs a broken install or takes a newer installer. A system service does the work after an administrator authorizes it, so logging out does not stop it and an interrupted run resumes. It reads the installer in an unprivileged sandbox and uses root only to install checked files. Setup has three front ends:

1. `sugarplum setup` in a terminal (0.1.0 alpha). It adds the login entry only once it has succeeded.
2. The same setup as a window on the user's existing desktop, where the browser and clipboard work (later alphas).
3. The same app in full screen when Sugarplum is chosen at login and is not set up, needs repair or needs a newer installer. When it finishes, the desktop starts without a logout, and the package can add the login entry at install time. It waits for [step 1 of goal 11](#11-linux-apps-beside-mac-apps). [Goal 22](#22-mirabelle-live-image) reuses it.

**Decryption key.** Setup asks for it with hidden input, or reads `--dsmos-key-file PATH` (`-` for stdin). There is no option that takes the key itself, which would put it in shell history and the process list. Setup checks it at once by decrypting a page of the extracted Finder. Every user of the desktop must be able to read the stored key, so it is not secret from them; keep it out of packages, logs and `sugarplum report`. A launch helper inside Darling reads the file, sets `DARLING_DSMOS_KEY` and executes the app, instead of passing the key as an argument to `env` as the session does today.

**Updates.**

1. **Stage** the new image beside the old one and verify it against its manifest.
2. **Activate** it only while no session runs, otherwise at the next boot. The launcher finds its running server through the install path, so a switch during a session would break it.
3. **Migrate** the prefix, which records a state version. A migration backs up what it changes. Caches such as the LaunchServices database are rebuilt.
4. **Roll back** to the previous image, which is kept, and restore the backup if the state version changed.

A development build is an image too, and `just deploy` activates it the same way.

**Steps.**

| Step | Work | Done when |
| --- | --- | --- |
| 0. Spike | Build Darling for `/opt/sugarplum/current` and assemble one image by hand | `paired` and `finder-browse` pass on a nearly empty prefix, and a file and a preference survive an image switch |
| 1. Separate the session | Move `session`, `compat/shims` and the launch code to `runtime/` | Login works with no harness files on the VM |
| 2. Image builder | One manifest replaces the prefix layers and overlay lists; `just deploy` and `just vm-test` use images | A deploy never changes a live image or deletes user data |
| 3. Setup and package | Finish extraction on Linux (`ota-source.sh` and `extract-bootstrap-media.sh` need macOS tools), then the setup service, the command and the package | The clean-VM test below passes |
| 4. Updates | Activation, migrations, rollback | Updating, failing halfway and rolling back each leave a working login |
| 5. Releases | Version tags, CI builds, a signed apt repository | `apt upgrade` moves a VM from one release to the next |

Step 0 and the extraction work can start now. Steps 1 and 2 wait for [goal 27](#27-apples-skylight-as-the-client), which changes the same launch scripts, and come before goals 29 and 31. The 0.1.0 alpha needs steps 0–3 and a basic rollback.

**Risks.** A system file that the prefix has already overwritten hides the updated one, so activation checks for this and allows only a declared list of paths. Overlayfs allows a changed lower layer only while unmounted and with some features off, which step 0 has to prove on Debian 13.

**Done:** On a freshly installed Debian 13 VM, installing the package and running setup with the installer file leads to a working session after reboot. The startup controls and `finder-browse` pass. Updating the package and running setup again with a newer installer both keep user data, and a rollback returns to a working session. Uninstalling leaves no Sugarplum files behind except, unless asked to remove them, the users' prefixes, and a scan of the package finds no Apple files.

### 22. Mirabelle live image

Mirabelle, the [Linux distribution built around Sugarplum](#names-and-releases), is a Debian stable live image that contains no Apple files. It waits for [goal 11](#11-linux-apps-beside-mac-apps), so that our compositor can show Linux apps before any Apple files exist, and for the setup command from [goal 18](#18-install-from-your-own-macos-media).

1. Build the image from Debian stable with the packages from goal 18.
2. Boot into a full-screen setup app: language, keyboard and network, then a check of graphics, memory and space before anything large is downloaded.
3. Take the user's `InstallAssistant.pkg` and decryption key, check that the build is supported, and prepare the desktop with goal 18's setup service. The app is goal 18's full-screen setup app with the checks from step 2 added.
4. Offer **Try it** or **Install now**. Try mode runs from the stick and keeps an install icon on screen.
5. Install to disk with an existing installer such as [Calamares](https://calamares.io/) instead of our own partitioner. Reuse the prepared files, and leave the internal disk alone until the user confirms. If the stick is too small, ask for a second drive.

**Done:** On a blank VM, the image boots, takes the installer and key, and reaches a working session in try mode. After a reboot it doesn't prepare the files again. Installing from that session leads to a working session on the VM's disk, and a scan of the image finds no Apple files.

### 19. GPU acceleration

Today the compositor is GPU-accelerated (GLES through EGL on virgl), but Mac apps draw on the CPU. CoreGraphics renders into shared memory, Core Animation layers are flattened through `renderInContext:`, and the compositor uploads every frame as a texture. Apple's own OpenGL and Metal frameworks can't be used, because they load GPU driver bundles that talk to Apple's kernel drivers. Darling's own implementations have to stand in for them, backed by the Linux GPU stack. Do this in stages, and measure before each one.

1. **Measure.** Record frame times, `renderInContext:` cost and upload cost on the VM and on real Linux hardware. If the CPU path keeps up, the remaining stages are for features, not speed.
2. **Shared GPU buffers.** Back IOSurface with dmabuf (GBM buffer objects) so a window's pixels reach the compositor without a copy. Dock's live window previews (`CALayerHost`) need IOSurfaces shared between processes anyway, so milestone 6 may pull this stage forward.
3. **OpenGL for apps.** Back CGL, the API under `NSOpenGLView`, with desktop OpenGL from host Mesa through EGL, using Darling's mechanism for calling Linux libraries. Start from what upstream Darling's OpenGL framework already does. Test with a small `NSOpenGLView` app before Apple's apps.
4. **Core Animation on the GPU.** Render each window's layer tree with `CARenderer` on a CGL context into a dmabuf-backed texture, in place of `renderInContext:`. That also draws the filters and effects the software path drops.
5. **Metal.** Use upstream Darling's Metal-on-Vulkan and its Metal shader compiler in place of Apple's Metal. This is the largest stage: Apple's frameworks (`CAMetalLayer`, SceneKit, Metal Performance Shaders) use private Metal calls that the replacement must also answer. The VM's virgl GPU offers OpenGL but probably not Vulkan, so check correctness with Mesa's software Vulkan (lavapipe) and check speed on real hardware.

**Triggers to start sooner:** stalls or dropped frames traced to CPU drawing or upload, Dock needing cross-process window surfaces, or an app that won't draw without OpenGL or Metal.

**Done:** All startup controls and `finder-browse` pass with GPU-backed windows. A test OpenGL app and a test Metal app render correctly, and frame times beat the measurements from stage 1.

### 20. Newer macOS, one release at a time, up to Tahoe

macOS 26 Tahoe is the last macOS with Intel builds, so it is the newest version this x86_64 design can ever run. The [analysis](analysis/ANALYSIS.md) advised against switching. This goal replaces that advice, but the costs it lists still apply.

Move one release at a time: Big Sur 11, Monterey 12, Ventura 13, Sonoma 14, Sequoia 15, Tahoe 26. Each step then breaks a smaller set of things, and a failure can be traced to the one release that caused it, much as `git bisect` narrows a regression to one commit. Expected heavy points:

| Step | Main expected work |
| --- | --- |
| Monterey 12 | Loader: the new dyld and the shared cache split across several subcache files. The pinned Darling dyld and the [cache probe](https://github.com/SugarplumProject/darling-dyld/tree/cache-probe) only read a single Big Sur cache. |
| Ventura 13 | The cache moves into the OS cryptex. System Settings, rewritten in SwiftUI, replaces System Preferences, which affects [goal 14](#14-settings-and-menu-extras-control-linux). |
| Sonoma 14 | Desktop widgets, and a redesigned login and lock screen for [goal 16](#16-loginwindow-is-the-login-screen). |
| Sequoia 15 | Window tiling, and further SkyLight changes. |
| Tahoe 26 | Liquid Glass builds the whole look on backdrop effects, which needs stages 4 and 5 of [GPU acceleration](#19-gpu-acceleration). Finder, Dock and ControlCenter use much more SwiftUI and many more private frameworks. |

Every step also needs:

- **Libraries:** newer frameworks will probably need symbols that the pinned Darling libSystem, libobjc, libdispatch and libxpc don't have.
- **SkyLight:** regenerate the message table and check the handlers and the layouts they decode against the new release ([goal 27](#27-apples-skylight-as-the-client)), and the ABI of the calls the [readback library](https://github.com/SugarplumProject/rust/blob/main/crates/layer-readback/src/lib.rs) replaces.
- **Media and pins:** extract that release's installer and pin its cache identity in the probe.

Each intermediate release is a stepping stone, not a supported target. Support one macOS version at a time, as the analysis recommends. At each step, get the startup controls and `finder-browse` passing, then the goals reached so far, then move on. Don't fix problems that only matter for that release's own polish. If a step passes quickly, try skipping the next release. If it fails, step back to the skipped release.

Start once goals 8–19 work on Big Sur. Until then, keep Big Sur-specific details in SkyLight behind clear boundaries, such as display mode layouts and private call signatures, so each release can replace them without a rewrite. Make the remaining goals rely on macOS services rather than on particular apps or panes, so they survive changes such as the move to System Settings.

**Done for each step:** the startup controls and `finder-browse` pass on that release, then the goals reached so far, with the blockers found recorded in the handoff. **Done:** the same on Tahoe.

### 21. macOS 27 Golden Gate on ARM64

macOS 27 Golden Gate runs only on Apple Silicon, so it is not one more step of goal 20. It also moves the whole project to a second architecture: ARM64 Linux running Apple's arm64e binaries. Apple's system apps are already universal (`x86_64 arm64e`) in Big Sur, and Tahoe still ships both, so change one thing at a time:

1. **New architecture, same release.** Run Tahoe's arm64e build on ARM64 Linux until the startup controls, `finder-browse` and the goals reached so far pass, as they already do on x86_64.
2. **Same architecture, new release.** Then move to Golden Gate the way goal 20 moves between releases.

What the ARM64 port needs:

- **An ARM64 Darling.** Upstream support is experimental, though Darling has shown Xcode running on ARM64 Linux ([analysis](analysis/ANALYSIS.md#where-darling-stands-2026-12-07)). Rebase [our fork's commits](https://github.com/SugarplumProject/darling/tree/sugarplum) and the loader work onto it.
- **arm64e and pointer authentication.** Apple's system binaries are arm64e and use pointer authentication instructions. Some of those fault on CPUs without the feature, so the Linux machine needs an ARMv8.3 or newer CPU with pointer authentication, such as Apple Silicon. Check how Linux's per-process keys work with dyld signing pointers in the private shared region.
- **16 KB pages.** Apple Silicon macOS uses 16 KB pages. Darling must report 16 KB even on Linux kernels with 4 KB pages, and every mapping must keep 16 KB alignment.
- **Our own code on ARM64.** Build the SkyLight overlay as arm64e. Rust has only tier 3 support for `arm64e-apple-darwin`. Build the C overlays, the cache probe and `sugarplum-windowserver` for `aarch64-unknown-linux-gnu`, and port [build-compat-overlays.sh](https://github.com/SugarplumProject/compat/blob/main/build-overlays.sh) and the cross-build container.
- **Test machines.** An ARM64 Debian VM on the Apple Silicon host runs natively rather than emulated, so it should be much faster than the current x86_64 VM. Real hardware could be an Apple Silicon Mac running Asahi Linux, where Asahi's GPU drivers could also serve [GPU acceleration](#19-gpu-acceleration).
- **Older Intel apps.** Golden Gate has no x86_64 slices. Running Intel Mac apps on the ARM64 build would go through upstream Darling's FEX path. Keep the x86_64 build on Tahoe as its own supported line, rather than dropping it.

**Done:** On ARM64 Linux, Tahoe's arm64e build passes the startup controls and `finder-browse`, then Golden Gate passes them, followed by the goals reached so far. The x86_64 build on Tahoe still passes its controls.

## Apple's bundled apps

Not every app that ships with macOS is a target. Each bundled app belongs to one of four tiers.

| Tier | Apps | Effort | A regression |
| --- | --- | --- | --- |
| 1. Required | The shell: loginwindow, Finder, Dock, SystemUIServer, ControlCenter, NotificationCenter, System Preferences and Spotlight. The test apps Calculator and TextEdit. | The goals above. | Blocks merges and releases. |
| 2. Supported | Preview, Terminal, Activity Monitor, Archive Utility, Screenshot, Console and Font Book. | Planned work with a defined check per app, ranked below the goals and tier 1. A fix in shared runtime ranks higher, because it probably affects tier 1 too. | A bug to fix before the next release. It does not block day-to-day merges. |
| 3. Emergent | Every other bundled app that doesn't need Apple services, such as Safari, QuickTime Player, Notes, Mail, Calendar, Contacts, Photos, Stickies, Dictionary, Chess and Grapher. | None planned. Whatever works because of tiers 1 and 2 works. | Recorded by the smoke test only. |
| 4. Not supported | Apps that need an Apple account (App Store, FaceTime, Messages, Find My, iCloud, Siri), FairPlay DRM (playback in Music, TV and Podcasts) or Mac hardware and disk management (Boot Camp Assistant, Startup Disk, Migration Assistant, the macOS installer, Touch ID, Disk Utility partitioning). | None. | Allowed to fail. |

Tier 2 stays short. [Linux apps](#11-linux-apps-beside-mac-apps) fill most gaps, such as Firefox for browsing and LibreOffice for documents, so a Mac app earns tier 2 only if it is core to the Mac experience or has no good Linux equivalent. Promoting an app from tier 3 to tier 2 means giving it a defined check and adding it to the regression tests. Safari is the likeliest candidate, but WebKit is a large effort.

Tier 2 checks, first version:

| App | Check |
| --- | --- |
| Preview | Opens a PDF and a PNG. |
| Terminal | Runs a shell and a command. |
| Activity Monitor | Lists running processes. |
| Archive Utility | Unpacks a zip archive. |
| Screenshot | Saves a screenshot of a window. |
| Console | Shows log messages. |
| Font Book | Lists installed fonts. |

**Every tier must fail contained.** Any bundled app may fail to work, but it must not crash or hang the windowserver, the Dock or other apps, and it must quit cleanly.

**Smoke test.** A runner launches each bundled app in turn, checks that it draws a window, quits it and confirms the session is still healthy. Its results go into a compatibility table in the handoff, which shows each app's tier and status. Add the runner to [`harness/`](../harness/README.md) once milestone 7 gives a full session to test in.


## After the goals

### Feature complete

The project is feature complete when every goal's **Done** test passes, `just vm-test suite` passes for each supported setup, the [installer](#18-install-from-your-own-macos-media) works on a clean machine, every [tier 1 and tier 2 app](#apples-bundled-apps) passes its check, and the regression tests run automatically on every merge. From then on the project is in maintenance until the next macOS release.

### Supported releases

Support one macOS release per architecture:

- **x86_64:** Tahoe, permanently. No later macOS has Intel builds, so this line never needs another port.
- **ARM64:** the current macOS release. It moves forward once a year.

Two releases are supported at once only because there are two architectures. During a switch, the outgoing ARM64 release stays supported until the incoming one passes. Running several releases on the same architecture is not planned. SkyLight's private calls change every release, so each extra release adds version branches throughout SkyLight and another full test run.

### Code layout

Keep one `main` branch that builds every supported setup. Most of the project is the same for every release: the windowserver, launchservicesd, the Linux bridges and the installer. Keep the version-specific layer thin, in one module per release: SkyLight's private call signatures, display mode layouts, cache pins and service shims. Choose the module at build time. Do not keep a long-lived branch per release, because the permanent Tahoe line would make every shared fix a cherry-pick between branches that drift further apart each year.

After [goal 29](#29-split-into-repositories-under-sugarplumproject) this holds for each repository, and the metarepo's `main` pins the combination that builds every supported setup. A port's branch and tag in the [release workflow](#release-workflow) are then made in the metarepo and in each repository the port changes.

### Maintenance

Maintenance covers:

- **Linux updates.** New Debian releases, kernels, Mesa, Smithay, PipeWire and Wayland protocols can break things without any macOS change. The automated tests should catch this on the next merge.
- **Darling updates.** Rebase our Darling changes ([the fork branches](DARLING_FORKS.md)) onto newer Darling from time to time, and upstream them to keep that cheap. A new macOS release may also need a newer Darling, which then becomes part of the port.
- **Point updates.** Follow the current ARM64 release's security updates. Each one means extracting the new media, checking its cache identity and running the paired test and `finder-browse`. Frozen releases stay at their last point release, so network-facing apps such as Safari don't run with known holes.
- **App compatibility.** Keep the [Apple app tiers](#apples-bundled-apps) current through the smoke test. Fix missing calls and services as third-party Mac apps turn them up, within the [Darling scope rules](../AGENTS.md#darling-changes). This work never ends, but it is fixes, not features.

### Release workflow

The example assumes `main` supports Tahoe on x86_64 and macOS 28 on ARM64, and macOS 29 has just been released.

1. **During the beta (optional).** Late in the beta, run a short test of 29 and record the blockers in the handoff. Don't fix anything yet, because betas still change.
2. **Get the media.** Download the 29.0 `InstallAssistant.pkg` and extract it, updating [extract-media.sh](../scripts/extract-media.sh) if needed. Record the build number and the cache identity.
3. **Make a symbol checklist.** Compare the private functions in 28's and 29's caches, especially SkyLight's: what was added, removed or changed size. Keep the script that does this in [`harness/`](../harness/README.md).
4. **Branch.** Create `macos-29` from `main`. Copy the `macos28` module to `macos29` and update its pins. Set up a separate 29 prefix on the ARM64 VM, and leave the 28 prefix as it is.
5. **Port.** On `macos-29`, work in roadmap order: the loader and cache probe, Calculator, the paired test and `finder-browse`, then each reached goal. Fix one demonstrated blocker at a time and record checkpoints in the handoff. Merge `main` into `macos-29` regularly so shared fixes arrive there.
6. **Keep 28 supported meanwhile.** 28 stays the ARM64 release, and `main` keeps following its point updates. The port has no deadline.
7. **Switch, around 29.1.** When 29 passes everything 28 did, including `suite`:
   1. Tag the last `main` commit that supports 28 as `macos-28-final`.
   2. Merge `macos-29` into `main` and delete the `macos28` module.
   3. Update [AGENTS.md](../AGENTS.md), [HANDOFF.md](../HANDOFF.md) and this roadmap to name 29 as the target, and make the installer accept 29 media.
   4. Users upgrade by running setup again with the 29 installer, which keeps their data. Anyone who still needs 28 builds from the tag.
8. **After the switch.** Follow 29's point updates, re-extracting, re-pinning and running the paired test and `finder-browse` for each.

The Tahoe line is not affected by any of this. It only has to keep passing its tests on every merge to `main`.


## Names and releases

The project chose the Sugarplum and Mirabelle names on December 13, 2026. Development builds and documentation use Sugarplum.

### Decided

- **Sugarplum** is the desktop environment and the project's name.
- **Mirabelle** is the Linux distribution built around it.
- A new Mirabelle major release goes with a new major macOS release.
- Sugarplum and Mirabelle ship together. Their major numbers need not match, so Sugarplum can make a major release for breaking changes that don't come from a new macOS.
- Mirabelle stays on Debian stable.
- The user provides the decryption key.
- Mirabelle codenames are dog breeds in A to Z order, starting with Akita, and a new cycle starts after Z. Point releases keep the codename. The list is kept out of Git.
- The project stays non-commercial and never distributes Apple's files. Mirabelle asks the user for a legitimate Apple installer: `InstallAssistant.pkg` for Intel, and probably an IPSW for [ARM64](#21-macos-27-golden-gate-on-arm64).

### Name checks before release

- Debian 13 already ships a [`sugarplum` spam trap](https://packages.debian.org/en/trixie/sugarplum). Use a qualified name such as `sugarplum-desktop` for a future Debian package.
- A preliminary search on December 14, 2026 found [U.S. SUGARPLUM registration 4610398](https://uspto.report/TM/85794707) for Ballet Beauty's instructional dance videos and [EU MIRABELLE filing 019255708](https://www.trademarkelite.com/europe/trademark/trademark-detail/019255708/MIRABELLE) covering financial management software among other goods and services. The owner accepted both names on December 26, 2026 (#26). See the [USPTO search guidance](https://www.uspto.gov/trademarks/search/federal-trademark-searching).

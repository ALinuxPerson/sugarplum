# AGENTS.md

Guidance for coding agents working on Sugarplum.

## Start Here & Project Goal

- Read [`HANDOFF.md`](HANDOFF.md) first for the latest logs and verified framework state, [`ROADMAP.md`](ROADMAP.md) for priorities and acceptance tests, and [`ANALYSIS.md`](docs/analysis/ANALYSIS.md) for overall architecture context.
- **Objective**: Run unmodified Apple macOS Big Sur 11.7.11 (`20G1443`, Intel `x86_64`) desktop apps (`Calculator.app` first, then `Finder`, `Dock`, etc.) through Apple's frameworks on Darling (`24865bfc2675469af58f894c72dc68db4a6c2bd1` + [`patches/darling/series`](patches/darling/series)) on Linux (`Debian 13` `x86_64`), backed by a native Wayland compositor daemon without X11/Xephyr.
- **Working control**: Original Big Sur Calculator displays `5` after `2 + 3 =` on the Debian 13 VM with Apple AppKit and native Wayland. Preserve the [standalone control](docs/archive/checkpoints.md#big-sur-calculator-on-the-debian-13-vm) and the [paired workflow](docs/archive/checkpoints.md#paired-startup-lock-cycle-on-the-debian-13-vm).

## Agent Roles (Orchestrator / Coder)

- **Orchestrator**: does research, writes the spec, runs VM tests, and reviews results against [`HANDOFF.md`](HANDOFF.md). It owns evidence and handoff updates.
- **Coder**: writes the project code (Rust crates, overlays, harness scripts) to the orchestrator's spec. It follows every build, verification, dependency, and harness convention in this file.
- **Pick the roles by the model running the session**:
  - **Claude Sonnet** is the main session: it plays both roles. Write code inline. Do **not** spawn a code-writing subagent.
  - **Any other Claude model** (for example Opus or Fable) is the main session: it acts as orchestrator and delegates code writing to **one** reused Sonnet subagent. Reuse that subagent for follow-ups instead of spawning a new one.
  - **GPT 6.3 Astra** is the main session: it acts as orchestrator, and **GPT 6.2 Sol** acts as coder.
  - **GPT 6.2 Sol** is the main session: it is the coder and writes code inline.
  - **Any other model**: write code inline unless the user assigns roles.
- **Handing off to the coder**: give it the exact files, the ABI or contract to meet, and the checks to run (see [Build & Verification Workflows](#build--verification-workflows)). The coder reports what it changed and what it verified. The orchestrator reviews the diff before committing.
- The user can override any of this per task.

## Repository Layout

- [`HANDOFF.md`](HANDOFF.md) — Active VM workflow, evidence links, and next step.
- [`flake.nix`](flake.nix) — Nix dev shell (`nix develop`, macOS keeps Apple's clang/`ar`/`otool`) and the Linux `sugarplum-windowserver` package; `.envrc` runs `use flake`.
- [`Cargo.toml`](Cargo.toml) — Rust 2024 workspace for `crates/*`, following [`docs/RUST_STYLE.md`](docs/RUST_STYLE.md). Crates use the `sugarplum-` prefix; never name a crate, module, or directory `core`.
- Inherit workspace lints with `[lints]` and `workspace = true` in every member manifest. `unsafe` is allowed only in `sugarplum-sys`, `sugarplum-skylight-ffi`, `sugarplum-layer-readback` (its two C-ABI entry points and the pointer reads and writes in them, allowed per item), and the small smithay/`mmap` calls in `sugarplum-windowserver` (one unsafe op per block with `// SAFETY:`, enforced by clippy); every other crate uses `#![forbid(unsafe_code)]`.
- [`crates/skylight/`](crates/skylight/Cargo.toml) — The SkyLight overlay (`sugarplum-skylight`): windows, shared-memory backing, input, native events, and AppKit activation. [`crates/skylight-ffi/`](crates/skylight-ffi/src/lib.rs) exports its C ABI, limited to the symbols in [`exports.txt`](crates/skylight-ffi/exports.txt). [`crates/layer-readback/`](crates/layer-readback/src/lib.rs) (`sugarplum-layer-readback`) is the small library inserted into apps that run on Apple's SkyLight: it interposes only the symbols of [`interposed.txt`](crates/layer-readback/interposed.txt) and reads layers back for pixels (reusing `sugarplum-skylight`'s `bitmap`). Darwin bindings live in [`crates/sys/`](crates/sys/src/lib.rs), logging in [`crates/logging/`](crates/logging/Cargo.toml) (`sugarplum-logging`), shared value types in [`crates/models/`](crates/models/src/lib.rs) (`sugarplum-models`), and the IPC wire format in [`crates/protocol/`](crates/protocol/src/lib.rs) (`sugarplum-protocol`).
- [`crates/windowserver-base/`](crates/windowserver-base/src/lib.rs) — The WindowServer state machine (`sugarplum-windowserver-base`): windows, stacking, Spaces, input routing and sessions, with no I/O. It builds and tests on macOS. [`crates/mig/`](crates/mig/src/lib.rs) (`sugarplum-mig`) is Big Sur WindowServer's Mach (MIG) wire format, routine table and typed handshake routines, and [`crates/mach-relay/`](crates/mach-relay/src/lib.rs) the relay that forwards Mach messages to the compositor from inside Darling.
- [`crates/windowserver/`](crates/windowserver/Cargo.toml) — Rust `smithay` (pinned `master` commit in [`Cargo.toml`](Cargo.toml)) nested Wayland compositor (`sugarplum-windowserver`) around it: [`ipc.rs`](crates/windowserver/src/ipc.rs) sockets, the winit and DRM backends and rendering, plus [`Dockerfile.build`](crates/windowserver/Dockerfile.build).
- [`scripts/build-windowserver.sh`](scripts/build-windowserver.sh) — Cross-compiles `sugarplum-windowserver` to `x86_64-unknown-linux-gnu` ELF inside OrbStack Docker (`dist/windowserver/sugarplum-windowserver`).
- [`scripts/cross-build-darling.sh`](scripts/cross-build-darling.sh) — Cross-builds pinned Darling in `sugarplum/cross-build:debian13` ([`scripts/container/Dockerfile.cross`](scripts/container/Dockerfile.cross), [`scripts/container/cross-build-inner.sh`](scripts/container/cross-build-inner.sh)).
- [`scripts/extract-media.sh`](scripts/extract-media.sh) — Extracts Big Sur `20G1443` `dyld_shared_cache_x86_64` and system apps/resources from `InstallAssistant.pkg`. `just vm-bootstrap` ([`harness/vm/vm-bootstrap.sh`](harness/vm/vm-bootstrap.sh)) sets up a clean VM from the installer and the Darling archive; VM prefixes are assembled from scratch by [`sugarplum-vm-prefix.sh`](harness/tests/sugarplum-vm-prefix.sh), never copied from another prefix.
- [`scripts/bootstrap-debian13.sh`](scripts/bootstrap-debian13.sh) — Installs Darling on Debian 13 and runs a CLI smoke test.
- [`config/cache-allowlists/`](config/cache-allowlists/) — Verified Big Sur shared-cache image allowlists ([`calculator-boundary-selection.txt`](config/cache-allowlists/calculator-boundary-selection.txt), `dock-images.txt`, `finder-images.txt`, `systemuiserver-images.txt`, `controlcenter-images.txt`); [`config/skylight-mig/`](config/skylight-mig/20G1443.tsv) holds the generated WindowServer MIG table.
- [`patches/dyld/`](patches/dyld/) — [`build-probe.sh`](patches/dyld/build-probe.sh) & [`cache-probe-verified.patch`](patches/dyld/cache-probe-verified.patch) build `dist/dyld-cache-probe` using fast pinned header magic + 16-byte cache UUID (`189a6052-c484-3fd5-80ef-60e6747735c8`) + exact file size (`2449473536` bytes).
- [`overlays/`](overlays/) — [`build-compat-overlays.sh`](overlays/build-compat-overlays.sh) builds `x86_64` Mach-O overlays into `dist/overlays/`. `SkyLight` (layered over `SkyLightStock`) comes from the Rust crate. Other overlays come from [`overlays/src/`](overlays/src/crash_trace.c):
  - [`libsystem_eligibility_compat.c`](overlays/src/libsystem_eligibility_compat.c) — Eligibility stubs for Big Sur frameworks.
  - [`crash_trace.c`](overlays/src/crash_trace.c) — `SA_ONSTACK` signal backtraces, `SIGTERM` handler, and per-thread `tl_in_os_log` recursion guard.
  - [`SystemVersion.plist`](overlays/src/SystemVersion.plist) — Big Sur `11.7.11` (`20G1443`) identity inside experimental prefixes.
  - [`app_startup_metadata_probe.c`](overlays/src/app_startup_metadata_probe.c) — Opt-in startup probe for the paired workflow.
  - [`iosurface_service_probe.c`](overlays/src/iosurface_service_probe.c) — Standalone `IOSurfaceRoot` lookup diagnostic. [`iosurface_limits_probe.c`](overlays/src/iosurface_limits_probe.c) is the superseded limit override, kept for the archive. [`memory_entry_probe.c`](overlays/src/memory_entry_probe.c) — Two-process Mach memory-entry sharing probe (`just vm-test memory-entry`).
- [`harness/`](harness/README.md) — Organized into `vm/`, `tests/`, `shims/`, `tools/`, and `session/`. The README describes each script.
- [`docs/internals/`](docs/internals/README.md) — Notes on macOS internals.
- `logs/` — Gitignored local runtime (`logs/vm/`) and build (`logs/build/`) logs and screenshots.
- **Gitignored (never commit)**: `media/`, `logs/`, `*.pkg`, `*.dmg`, `*.ota.zip`, `*.xwd`, `*.shm`, `*.sock`, `**/target/`, `dist/windowserver/`, `dist/overlays/`, `dist/dyld-cache-probe`, `dist/mldr/`, `dist/*.tar.zst`.

## Build & Verification Workflows

**After modifying Rust code, run Clippy** with warnings as errors before reporting the work done: `just check` for the macOS-buildable crates, and `just build-windowserver --check` for the compositor or a crate it builds with (`sugarplum-windowserver`, `sugarplum-windowserver-base`, `sugarplum-mig`, `sugarplum-models`, `sugarplum-protocol`, `sugarplum-logging`).

1. **Offline Checks (run locally on macOS)**:
   ```bash
   just check
   ```
   - Runs `cargo fmt --all -- --check`, `cargo clippy` (`-D warnings`), `cargo test` and `cargo doc` (`-D warnings`) for macOS-buildable crates, `python3 scripts/check-md-links.py`, and the harness's offline tests (the self-tests of `skylight-mig-table.py`, `mig-samples.py`, `mig-fixture.py` and `symbolize-frames.py`, and `test-relay-harness.sh`, `test-readiness.sh` and `test-vm-forward.sh`; they need Bash 5).

2. **Mach-O Overlays (run locally on macOS)**:
   ```bash
   bash overlays/build-compat-overlays.sh
   cargo test --target x86_64-apple-darwin -p sugarplum-skylight -p sugarplum-sys
   ```
   - The tests run under Rosetta. If GNU binutils precedes Apple's tools in `PATH`, set `AR=/Library/Developer/CommandLineTools/usr/bin/ar`.
   - `build-compat-overlays.sh` compiles with `-arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains`.
   - **Verify every rebuild**:
     - `LC_DYLD_INFO_ONLY` is present and `LC_DYLD_CHAINED_FIXUPS` is **absent** (`otool -l .../SkyLight`). Darling's pinned `dyld` fails on chained fixups.
     - New/overridden SkyLight symbols are local `T` exports (`nm -gU .../SkyLight`), **not** `[re-export]` stubs delegating to `SkyLightStock`. Add each new one to [`exports.txt`](crates/skylight-ffi/exports.txt); the build fails if the two differ.
     - Check symbol ABIs against Big Sur `dyld_shared_cache_x86_64` before implementing (return widths and out-pointer widths like 1-byte `uint8_t *` vs 4-byte `int32_t *` matter).

3. **Smithay Nested Wayland Compositor (`sugarplum-windowserver`)**:
   ```bash
   bash scripts/build-windowserver.sh
   ```
   - Cross-compiles inside native `arm64` Docker (`sugarplum/cross-build:debian13` base image) to `--target x86_64-unknown-linux-gnu` using `--network=host` (avoids BuildKit bridge download stalls).
   - Output ELF goes to `dist/windowserver/sugarplum-windowserver` (~9 MB).
   - After changing the compositor, also run it with `--check` (Linux Clippy, rustdoc and test binaries) or `--test` (`just test-linux`: the same, then every test binary in a `linux/amd64` container, nonzero exit on a failure); `just check` does not build that crate.

4. **Experimental `dyld-cache-probe`**:
   - Rebuilt via `just build-dyld-probe` ([`scripts/build-dyld-probe.sh`](scripts/build-dyld-probe.sh), which runs `patches/dyld/build-probe.sh` against the Darling volumes).
   - Deploy **only** into the isolated experiment prefix (`$DPREFIX/usr/lib/dyld`), never into `/usr/local/libexec/darling/usr/lib/dyld`.

## Wayland & IPC / SHM Contract

- **State ownership**: state that more than one process can see or change (window list and geometry, stacking, Spaces, pointer, modifiers, display configuration, menu bar layout) belongs in WindowServer (`sugarplum-windowserver-base`). SkyLight may cache it but not decide it. If the protocol can't carry it yet, extend the protocol; if that is too big for the task, say so and record the shortcut in an issue instead of adding it silently.
- **64-byte `Frame`**: Little-endian, `magic = 0x41515541U`, with compile-time size and alignment asserts. SkyLight and the compositor both use [`sugarplum-protocol`](crates/protocol/src/frame.rs).
- **Socket & SHM path mapping across Darling chroot**:
  - Resolve every runtime path through [`sugarplum_models::paths`](crates/models/src/paths.rs); everything shared is under host `/tmp/sugarplum/` (mode 1777).
  - Host Linux `/tmp/sugarplum/windowserver.sock` <-> Darling `/Volumes/SystemRoot/tmp/sugarplum/windowserver.sock`.
  - Window buffers are `surfaces/<pid>-<wid>.shm`, debug pixel dumps `dumps/<wid>.bgra` and SkyLight logs `logs/skylight-<pid>.log` in the same directory.
  - Note: Darling's `/tmp` resolves inside the prefix at `$DPREFIX/private/tmp`, whereas `/Volumes/SystemRoot/tmp` accesses host Linux `/tmp` directly.
- **Pixel format**: `CGBitmapContextCreate(..., 8, w * 4, srgb, 0x2002)` (`kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`) = Wayland `Fourcc::Argb8888`. `winit` GLES framebuffer compositing uses `Transform::Flipped180` in `renderer.render(...)` so `(0, 0)` maps top-left.
- **QuartzCore readback**: `SLSSetWindowLayerContext(cid, wid, CAContext *)` passes an Objective-C `CAContext *` directly; software readback renders `[[ca_ctx layer] renderInContext:cg_ctx]` with a thread-local reentrancy guard in [`window.rs`](crates/skylight/src/window.rs).

## VM Test Constraints

- **Native Wayland only**: Launch `sugarplum-windowserver` directly on KDE Wayland with `env -u DISPLAY XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-0 WINIT_UNIX_BACKEND=wayland`. Capture screenshots using `QT_QPA_PLATFORM=wayland spectacle -b -n -o ...`. With `SUGARPLUM_HARNESS_BACKEND=drm`, the runners instead start it with `--backend drm` on vt8 under seatd (KDE stays on its own VT, which the harness finds at run time: tty2 under SDDM auto login, otherwise tty1), take screenshots through its `OP_SCREENSHOT` IPC, and must restore KDE's VT on every exit path through [`sugarplum-vm-vt.sh`](harness/tests/sugarplum-vm-vt.sh).
- **Match the VM run to the change**: run the smallest set of `just vm-test` modes that exercises what changed. Do not run `suite` as a routine check before committing or handing off.
  - Docs, comments, or Mac-side or offline-testable harness changes: no VM run. Run the offline checks.
  - Changes confined to one app's runner or overlay (for example Finder): that app's mode only.
  - Shared runtime changes (SkyLight, launchservicesd, compositor, dyld probe): one `paired` run. Add `calculator` or `layout-de` only if the change touches standalone launch or keyboard layout.
  - `suite`: only when the user asks for it, or to accept a change meant to improve startup reliability (see [`ROADMAP.md`](ROADMAP.md)). Do not repeat it on a build that already passed.
  - Say which modes ran. A single pass shows that the change works, not that startup is reliable.
- **Verify after every remote run**: compare the `/usr/local/libexec/darling/usr/lib/dyld` mtime before and after the test.
- Keep probes bounded and clean up their background processes and sockets.
- **Collect VM garbage**: after a task's VM runs, once the evidence you keep is in `logs/vm/`, and before a run if the VM has under 10 GB free, run [`sugarplum-vm-gc.sh`](harness/tests/sugarplum-vm-gc.sh) (`harness/vm/vm-ssh.sh 'bash ~/sugarplum-work/stage/sugarplum-vm-gc.sh'`; `just vm-stage` stages it). It only lists by default: check the list, then add `--apply`. Put a `.keep` file in a directory that must survive, add a runner's new prefix to its `keep_prefixes`, and delete your one-off copies when done.
- **Check the host's thermal state**: The VM runs on a Mac (macOS) that throttles under thermal pressure, which slows the VM and everything in it. Use [`harness/host-thermal.sh`](harness/vm/host-thermal.sh) on the Mac for this. **Do not write your own thermal check or sampler**; if it is missing something, extend it. Run it before a run (no arguments for the full report) and note the state (`nominal`, `fair`, `serious`, `critical`). `just vm-test` already uses it to stream the state to the VM during the run; for other long runs use `--watch`. `nominal` and `fair` are not blockers: run, and do not wait or rerun just to reach `nominal`. Only `serious` and `critical` are significant: use `--wait` before starting or rerunning, which backs off exponentially until the state is `fair` or better, or times out. Do not read a timeout, slow startup, or missed deadline as a product failure, or a pass under light load as proof of reliability, without that context. If the state reached `serious` or `critical`, record it with the result, and rerun after the host cools before concluding a regression or a fix. Raw-run evidence in [`HANDOFF.md`](HANDOFF.md) should say what the thermal state was.
- **Isolation**: Keep all experimental binaries, frameworks, resources (`Resources -> Versions/Current/Resources` symlinks), and logs inside `$DPREFIX` and `~/sugarplum-work/`.
- **Required runtime settings for Big Sur AppKit**:
  - `DYLD_SHARED_REGION=private`, `DYLD_SHARED_CACHE_DIR=.../media/20G1443/dyld`, `DARLING_DYLD_CACHE_PROBE_IMAGE=...`, `OBJC_DISABLE_PREOPTIMIZATION=YES` (never set `OBJC_DISABLE_TAGGED_POINTERS`), `DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib`.
- **Development VMs**: a Debian 13 VM for Darling runs (the default) and an x86_64 Big Sur VM with SIP and AMFI off for reference and debugging. Their folders, SSH endpoints and logins are in the gitignored `DEVELOPMENT_VM.md` and `.env`; select one with `SUGARPLUM_HARNESS_VM` or `--vm` (see [`harness/README.md`](harness/README.md)). Never commit VM credentials.

## Replacing Apple Components

- **Try Apple's binary first.** Before writing a replacement for an Apple daemon, framework or app, run Apple's own from the Big Sur media in an isolated prefix. Extract it from the installer if `media/` does not have it: standalone daemons are not in the dyld shared cache, and [`scripts/extract-media.sh`](scripts/extract-media.sh) does not extract them by default.
- **Record what blocks it** in [`HANDOFF.md`](HANDOFF.md). If you write a replacement, note which blockers it avoids, and try Apple's again once they are cleared.

## Darling Changes

Sugarplum runs Apple's own frameworks and apps on Darling's runtime. Darling work is in scope only where that path needs it. Keep the [patch series](patches/darling/series) small and temporary, because every patch makes each Darling rebase more expensive.

- **In scope**: a Darling bug or gap that stops Apple's binaries in one of our runners, such as the `mldr` loader, darlingserver, kernel emulation or system daemons like `iokitd`. Every patch in the series is like this.
- **Out of scope**: Darling's own replacements for Apple frameworks and apps that this project bypasses: its Cocotron-based AppKit, stub SkyLight, Finder, System Preferences and X11/Wayland window path. If Darling's version of a library loads where Apple's should, fix the image list ([`calculator-boundary-selection.txt`](config/cache-allowlists/calculator-boundary-selection.txt) or an app's own list), not Darling.
- **Deciding where a fix goes**, in order:
  1. If it can be done outside Darling, do it there: an overlay library, one of our Rust services, an inserted library or the harness. This is why SkyLight is a crate here, not a Darling patch.
  2. If it must change Darling's core, add one minimal patch per issue to the series with a one-line reason. Write it so upstream could accept it, offer it upstream, and drop it when a pin bump brings in the fix.
  3. If it is a whole Darling subsystem, such as the ARM64 port, Metal on Vulkan or XPC shared memory, use upstream's work, patch only the blockers our runners hit, and record the dependency in [`ROADMAP.md`](ROADMAP.md). Taking over such a subsystem is a deliberate decision recorded in the roadmap, made only if upstream stalls and the roadmap cannot move without it.
- **Third-party Mac apps** follow the same rules: a failure in a shared runtime piece our session depends on is in scope, preferably fixed upstream. A failure only in a Darling component we bypass is not.

## Cargo Dependencies

- Declare all dependencies in the root [`Cargo.toml`](Cargo.toml) under `[workspace.dependencies]`, including every workspace crate (`sugarplum-*`) and any build, dev, and target-specific dependencies. Sort the workspace crates alphabetically first, then add one blank line and sort the third-party crates alphabetically.
- In member manifests, inherit dependencies with `workspace = true` in the appropriate dependency table. Put shared paths, versions, and feature settings in the root declaration.

## Runtime Logging

- Use `tracing` with structured fields for Rust runtime diagnostics. Initialize `tracing-subscriber` through [`sugarplum-logging`](crates/logging/src/lib.rs) at executable entry points. Embedded libraries such as SkyLight use a scoped dispatch so they preserve the host application's subscriber.
- Send the same events to stderr and an append-only file. Use `SUGARPLUM_LOG` to filter both outputs, with `info` as the default. Set `SUGARPLUM_WINDOWSERVER_LOG_FILE` or `SUGARPLUM_SKYLIGHT_LOG_FILE` to override that component's log file. Put routine lifecycle events at `info` and per-request, input, and frame diagnostics at `debug`.
- WindowServer defaults to `$XDG_STATE_HOME/sugarplum/windowserver.log`. SkyLight uses a per-process host `/tmp/sugarplum/logs/skylight-<pid>.log`. Use the VM harness run directory for explicit file overrides.

## GitHub Issues & Project

The private [Sugarplum project](https://github.com/users/ALinuxPerson/projects/13) tracks status. [`ROADMAP.md`](ROADMAP.md) and its backlog still own plans and **Done** tests. The orchestrator keeps issues current with `gh`.

- **Working**: set the issue **In progress** when you start and reference it in commits (`Refs #n`). Close it (or use `Closes #n`) only after its **Done** test is verified, with a short comment on what ran. Then move issues it was blocking out of **Blocked**.
- **New work or defects**: check for an existing issue first. Give a new one a milestone (`0.1.0 Alpha`, `1.0.0-beta.1`, `After 1.0`; none for unscheduled defects), labels (`goal`, `release-gate`, `bug`, `enhancement`, `documentation`, `area:*`), and in the project a Status (Backlog, Ready, In progress, Blocked, Done), Priority (P0 current milestone, P1 next release requirement, P2 the rest), Size and, for goals, Roadmap order. Use sub-issues and "blocked by" for dependencies, and split a goal only when work on it starts.
- **Roadmap changes**: update the matching issues, milestones, order and dependencies in the same task.
- **"Finish session"**: when the user says this (or something like it) after a task or goal, wrap up: run the offline checks, commit and push the changes, then do the GitHub routine above: close, open or update the affected issues, milestones and project fields. Report what was pushed and what changed on GitHub.
- Never put Apple files, raw logs or credentials in issues. Ask before deleting issues, milestones, labels, fields or views.

## Tooling & Repo Conventions

- **Remove superseded code paths.** Once the replacement passes the relevant acceptance tests, remove the old implementation in the same change, including any switches, bindings, harness modes and tests used only by that path. Preserve regression coverage for supported behavior and update the active documentation.
- **Environment variables**: name them after whatever reads them. Every variable is listed in [`docs/ENVIRONMENT_VARIABLES.md`](docs/ENVIRONMENT_VARIABLES.md); update it with any change.
  - Read by Darling, including our patches to it: `DARLING_*` (`DARLING_DSMOS_KEY`, `DARLING_DYLD_CACHE_PROBE_IMAGE`).
  - Read by Sugarplum: `SUGARPLUM_<CONSUMER>_*`, where the consumer is `WINDOWSERVER`, `SKYLIGHT`, `RBS` (the RunningBoard shim), `MACH_RELAY`, `LAYER_READBACK` (the readback library), `HARNESS` (`harness/`), `BUILD` (the overlay build) or `CROSS_BUILD` (the Darling cross-build container). A runner that only passes a component's variable through keeps the component's name.
  - Shared by the Rust components: `SUGARPLUM_LOG`, the log filter.
  - Rust crates read every variable through [`sugarplum_models::env`](crates/models/src/env.rs).
  - Names owned by others stay as they are: `DPREFIX`, `STUB_VERBOSE` (Darling's stock stubs), `DYLD_*`, `XKB_*` and so on.
- **Git on macOS**: Invoke `/Library/Developer/CommandLineTools/usr/bin/git` in agent/sandbox shells if `/usr/bin/git` fails with `xcrun_db` permission errors. Local repo has `commit.gpgsign=false`.
- **Inspecting Big Sur shared cache**:
  - `ipsw dyld symaddr <cache> <symbol>` resolves **one** symbol per invocation (extra symbol arguments are silently ignored).
  - `ipsw dyld disass` only supports `arm64` caches; for `x86_64`, read raw bytes using the `dyld_shared_cache_x86_64` mapping table and disassemble with `/opt/homebrew/opt/binutils/bin/objdump -D -b binary -m i386:x86-64 -M intel --adjust-vma=<vma>`.
- **Harness scripts**: When you write a script during your work that would help automate the workflow later (a VM runner, a sampler, a deploy or log-collection helper), put it in [`harness/`](harness/README.md) rather than leaving it in a scratch directory or only on the VM. Give it a header comment and add a line for it to [`harness/README.md`](harness/README.md), which describes the harness's purpose and every script in it. Do not put VM credentials in committed docs; they belong in `DEVELOPMENT_VM.md`.
- **Documentation integrity**: Save VM probe logs and screenshots locally under gitignored `logs/vm/` (never commit logs or evidence to Git; the owner's one exception is the recorded data in `crates/mig/src/recorded/` and the `sugarplum-windowserver-base` replay fixture, tracked in #108), record only observed facts, and verify **0 broken local Markdown links** (`python3 scripts/check-md-links.py`) before committing.
- **macOS internals notes**: when you learn something about how macOS works that is interesting or likely to help later development, write it up in [`docs/internals/`](docs/internals/README.md) in the same task, following its README. This applies to every role; a coder that only reports back passes the finding to the orchestrator.
- **Are We Desktop Yet?**: when a change to the [`ROADMAP.md`](ROADMAP.md) status affects what a user can do, update [`docs/ARE_WE_DESKTOP_YET.md`](docs/ARE_WE_DESKTOP_YET.md) and its date in the same change. Keep it in plain language and claim only verified behavior. Its headline and "But" line are repeated in [`README.md`](README.md), so change both together. The headline stays "No" until 1.0.
- **Screenshots**: [`README.md`](README.md) shows a short curated list from `docs/screenshots/`. When a user-visible feature starts working or looks clearly different, copy the best real VM capture from `logs/vm/` there (the one exception to not committing evidence), replacing the old image. Use unedited captures without error dialogs, host windows or personal data. A listed feature with no usable capture shows `docs/screenshots/placeholder.svg`; never mock one up.
- **Preventing Markdown bloat**: Keep root docs short and scannable; do not paste raw logs or append chronological histories to them:
  - [`HANDOFF.md`](HANDOFF.md) (~100-line soft cap): update **in place** to reflect only the current state, active workflow, and next step. When a checkpoint is superseded or detailed notes are worth keeping, archive them to [`docs/archive/checkpoints.md`](docs/archive/checkpoints.md) (the designated append-only archive) and leave a one-line summary + link in `HANDOFF.md`.
  - [`ROADMAP.md`](ROADMAP.md) (~200-line soft cap): keep milestones, release stages, and near-term engineering notes here. Put detailed post-milestone-7 or speculative plans in [`docs/roadmap-backlog.md`](docs/roadmap-backlog.md).
  - [`AGENTS.md`](AGENTS.md) (~160-line soft cap): keep only current conventions and layout; prune obsolete workarounds as soon as they are resolved.

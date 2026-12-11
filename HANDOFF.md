# aqua4darling handoff

## Where to resume

The Apple Silicon-hosted Debian 13 x86_64 VM is the development host for the [paired Big Sur TextEdit and Calculator workflow](#paired-startup-lock-cycle-on-the-debian-13-vm). Run it with the opt-in startup metadata probe and the [patched `iokitd`](#iosurfaceroot-service-wait-on-the-debian-13-vm) in the isolated Darling prefix. The IOSurface limit override is no longer needed. [Compositor app activation](#app-activation-on-the-debian-13-vm) now decides which app's menubar is drawn. The VM also passed the [standalone Calculator control](#big-sur-calculator-on-the-debian-13-vm).

The [December 10 bring-up archive](docs/archive/debian13-laptop.md) contains the original host setup, compatibility experiments, and checkpoints 1–32.

The project runs unmodified Big Sur desktop apps through Darling. Smithay's [`aqua-windowserver`](windowserver/Cargo.toml) presents their windows over native Wayland using a [SkyLight overlay](dist/experiments/big-sur-cache/overlays-src/skylight_compat.c), Unix socket IPC, and ARGB8888 shared-memory buffers. Finder and the rest of the desktop shell are later milestones.

| Item | Pinned value or status |
| --- | --- |
| Runtime host | Apple Silicon-hosted Debian 13 x86_64 VM with KDE Wayland and `virgl (Apple M3)`. |
| Build host | Apple Silicon Mac, native arm64 Debian 13 container in OrbStack, cross-compiling to x86_64. |
| Darling | `24865bfc2675469af58f894c72dc68db4a6c2bd1` plus [the pinned patch series](patches/darling/series). |
| Apple media | Big Sur 11.7.11 (`20G1443`), Intel x86_64 slice. |

## Active runtime workflow

- Jump to the [paired VM workflow](#paired-startup-lock-cycle-on-the-debian-13-vm) for the staged test and startup metadata probe. The installed compositor is at `~/aqua4darling-work/bin/aqua-windowserver`. New evidence goes in [`dist/logs/debian13-vm/`](dist/logs/debian13-vm/).
- Keep the [verified cache selection](dist/experiments/big-sur-cache/calculator-boundary-selection.txt), [patched dyld](dist/experiments/big-sur-cache/cache-probe-verified.patch), overlays, and Apple UI and ICU/ATS resources together in the isolated runtime setup. The cache probe checks the pinned x86_64 cache UUID and exact size. The configured VM uses `~/aqua4darling-work/prefix-calculator-vm`.
- Install the `iokitd` built with the [IOSurfaceRoot patch](patches/darling/src/external/iokitd/0001-iosurfaceroot-keep-service-send-right.patch) as `usr/sbin/iokitd` in the isolated prefix. The stock `/usr/local/libexec/darling` copy stays unchanged. The paired runner injects only the crash tracer and startup metadata probe.

## Build and packaging

The final build completed on December 7, 2026 in 2,533 seconds with eight jobs after reusing intermediate outputs. The archive is about 135 MB. Its checksum is `f054f42bc6ee233a653647f116339563aeac42d6ad58991ab78bc913f609a13c`. The archive has 41,992 entries rooted at `usr/local`. The launcher, server, and loader are x86_64 ELF binaries, the launcher is owned by root with mode `4755`, and the package contains Darling's TextEdit and `fseventsd`. The manifest records the commit, patch hash, submodules, toolchain, and install capability. Build diagnostics are in `dist/full-build-console.log` and `dist/logs/`.

| Build issue | Fix carried forward |
| --- | --- |
| Darling's compiler probe bypassed the configured target, and build-time tools needed the host toolchain | The container wraps clang for x86_64 target compilation and selects the target assembler. Host tools use the native compiler and native OpenSSL headers. |
| First full attempt failed on missing `EXC_I386_*` | The darlingserver test generated its exception-code header for the build host. The patch passes the target architecture to the generator. The patched test compiled and reported `PASS exception codes` under Rosetta. |
| Second attempt stopped near 25% at `bits/wordsize.h` | A build step uses `-I/usr/include`. The container installs `libc6-dev-i386:amd64` for the expected header layout and adds the `/usr/include/asm` link explicitly. The Security target then compiled and linked. |

Rebuilds use `scripts/cross-build-darling.sh`. The wrapper and `scripts/container/` hold the image, configuration, build, ELF checks, and packaging logic. OrbStack keeps source, build state, and ccache in `aqua4darling-src`, `aqua4darling-build`, and `aqua4darling-ccache`. Useful options include `--configure-only`, `--targets "darling darlingserver mldr"`, and `--rebuild-image`. `--clean-build` removes the build volume. The build targets only x86_64 and omits Darling's Swift-based components for lack of a Swift toolchain.

Both the cross-build and native Debian build use `scripts/lib/darling-patches.sh` and `patches/darling/series`. Running `scripts/bootstrap-debian13.sh` without the tarball is the implemented native-build fallback. An amd64 Debian 13 container under OrbStack/Rosetta was discussed as a build fallback. The session selected the native arm64 cross-build and shipped the tarball. It did not implement the proposed `.deb` workflow.

## Extracted Big Sur media

- The local `InstallAssistant.pkg` is the Apple-signed 11.7.11 installer. This corrected the earlier suggestion to use 11.7.10.
- `media/20G1443/` contains the 2.45 GB Intel dyld shared cache, complete bundles for Calculator, TextEdit, Finder, Dock, SystemUIServer and ControlCenter, and the WindowServer executable. The binaries contain x86_64 slices. The media manifest records the installer hash and the checksums for the initial extraction. The separately extracted TextEdit executable is recorded in the [TextEdit checkpoint](docs/archive/debian13-laptop.md#apple-textedit-on-wayland).
- The source payload is an OTA-style ZIP in `SharedSupport.dmg`. Its 27 payload chunks use pbzx-compressed Apple Archive records. `scripts/extract-media.sh --media InstallAssistant.pkg` extracted the media on macOS using `ipsw` 3.1.750. The script gives `ipsw` a temp directory on the output filesystem and uses a temporary mount point for the image. The existing manifest predates a cosmetic whitespace fix in the extractor.
- The Debian extraction path `scripts/extract-media.sh --install-deps --media InstallAssistant.pkg` was implemented and remains untested. Keep Apple files and installers local as planned. The workspace's `.gitignore` covers those files and `dist/`.

## VM verification

### Debian 13 VM compositor smoke

33. **Smithay presents shared-memory pixels on the Apple Silicon-hosted VM (December 11, 2026)**
    - Deployed the existing x86_64 ELF to `~/aqua4darling-work/bin/aqua-windowserver` on Debian 13.8 (kernel `6.12.121+deb13-amd64`). SHA-256 matched the local artifact and `ldd` resolved all dependencies.
    - Launched in the VM’s KDE session on `wayland-0` with `DISPLAY` unset. Smithay selected `PLATFORM_WAYLAND_KHR` and Mesa reported OpenGL ES 3.0 with `virgl (Apple M3)`. The compositor logged startup about 173 ms after binding its socket in this run.
    - A synthetic client used the 64-byte IPC protocol and a 480×240 ARGB8888 shared-memory backing store. Smithay handled create, order, flush, and release. Spectacle captured the expected colors and orientation. The smoke run reported `NO_XEPHYR` and cleaned up its temporary compositor, socket, and backing file. [Compositor log](dist/logs/debian13-vm/windowserver-smoke-20261211.log) · [Cropped Wayland screenshot](dist/logs/debian13-vm/windowserver-smoke-20261211.png)
    - The guest had no installed Darling runtime at the time of the compositor smoke test.

### Big Sur Calculator on the Debian 13 VM

34. **Original Big Sur Calculator displays `5` after native Wayland input (December 11, 2026)**
    - Installed the checksummed pinned Darling archive on the VM and verified `darling shell uname -a`. The transferred Big Sur cache and original Calculator executable matched the media manifest. The patched loader, overlays, and resources were applied in `~/aqua4darling-work/prefix-calculator-vm`. The prefix reported macOS `11.7.11` (`20G1443`). [Setup log](dist/logs/debian13-vm/calculator-setup-20261211.log)
    - The first launch hit the known dyld private cache address reservation failure. The second mapped the cache, loaded both original Calculator plug-ins, and presented the keypad and menubar on Smithay using `virgl (Apple M3)`. Keyboard events sent through KDE Wayland changed the display from `0` to `5` after `2 + 3 =`. [Before input](dist/logs/debian13-vm/calculator-before-20261211.png) · [Result](dist/logs/debian13-vm/calculator-2-plus-3-20261211.png) · [Calculator log](dist/logs/debian13-vm/calculator-app-20261211.log) · [Compositor log](dist/logs/debian13-vm/calculator-wayland-20261211.log)
    - The run reported `NO_XEPHYR` and the installed dyld mtime matched before and after the test. The temporary compositor, Darling instance, socket, and shared-memory files were cleaned up.

### TextEdit and Calculator parity on the Debian 13 VM

35. **TextEdit interactions pass individually, paired startup remains blocked (December 11, 2026)**
    - Verified the original TextEdit executable against the [extraction checkpoint’s SHA-256](docs/archive/debian13-laptop.md#apple-textedit-on-wayland) and enabled the opt-in IOSurface size diagnostic. Tested both launch orders and bounded retries in the same Darling prefix, including a single-vCPU run. The second app failed to present a window in those runs. In one TextEdit-first attempt, Calculator mapped the Big Sur cache but never connected to Smithay. A main-thread sample resolved through Darling’s `__os_unfair_lock_lock_slow` and `__ulock_wait` during Big Sur’s `CFURLCopyResourcePropertyForKey` path, before the IOSurface diagnostic ran for Calculator. The sample identifies the wait site. [Paired compositor log](dist/logs/debian13-vm/paired-startup-wayland-20261211.log) · [Calculator startup log](dist/logs/debian13-vm/paired-startup-calculator-20261211.log) · [Stack sample](dist/logs/debian13-vm/paired-startup-calculator-stack-20261211.log)
    - In the sequential control, TextEdit accepted `aqua text` through KDE Wayland and resized from `586×476` to `670×544`. The text remained visible after the resize. After undoing the test typing, the red close button released the document window. The same compositor stayed up while Darling restarted. Calculator then accepted `2 + 3 =` and displayed `5`. [Typing](dist/logs/debian13-vm/textedit-typed-20261211.png) · [Resize](dist/logs/debian13-vm/textedit-resized-20261211.png) · [Close](dist/logs/debian13-vm/textedit-closed-20261211.png) · [Calculator result](dist/logs/debian13-vm/calculator-after-textedit-20261211.png) · [Compositor log](dist/logs/debian13-vm/textedit-sequence-wayland-20261211.log)
    - The sequential control reported `NO_XEPHYR`, matched the installed dyld mtime before and after, and cleaned up the test processes, socket, and shared-memory files. [Test harness log](dist/logs/debian13-vm/textedit-sequence-20261211.log)

### Paired startup lock cycle on the Debian 13 VM

36. **Confirmed a LaunchServices and URL metadata lock cycle, then reproduced the paired workflow on the VM (December 11, 2026)**
    - The stalled Calculator main thread held the app bundle URL resource-cache lock while `NSScreen` queried Finder magnification via `_HIMagnifiedMode`. It waited for the LaunchServices database lock. The Safari recommendation worker held the database lock while registering canonical names and waited for that same URL lock in `_LSGetMainBundleURL`. The futex words `0x2902` and `0x306` matched the other threads’ Mach TLS owners `0x2903` and `0x307` after masking the waiter bit. TextEdit showed the same cycle with database owner `0x2803`. An earlier sample also caught the asynchronous App Nap metadata lookup acquiring the URL lock before requesting the database. [Calculator lock owners and stacks](dist/logs/debian13-vm/paired-lock-cycle-calculator-20261211.log) · [TextEdit lock owners and stacks](dist/logs/debian13-vm/paired-lock-cycle-textedit-20261211.log)
    - Priming the LaunchServices database before AppKit sometimes allowed both apps to launch. Two later trials with the targeted warmup still stalled. Handling only the App Nap property also left the main-thread magnification lookup in the cycle. [Alternating control and warmup trials](dist/logs/debian13-vm/paired-startup-warmup-trials-20261211.log)
    - The [startup metadata probe](dist/experiments/big-sur-cache/overlays-src/app_startup_metadata_probe.c) answers `_NSURLApplicationNapIsDisabledKey` with true and `_NSURLApplicationHighResolutionModeIsMagnifiedKey` with false, forwarding other URL properties to Big Sur. Both apps logged both answers in three consecutive paired startups. Each startup presented both app windows on a single Smithay compositor. [Startup trials](dist/logs/debian13-vm/paired-metadata-startup-trials-20261211.log)
    - A fourth run used both probes and one Darling instance throughout. Calculator displayed `2` for `1 + 1 =`, TextEdit accepted `aqua text` and resized from `586×476` to `668×612`, then released its document after undoing the typing and clicking close. The original Calculator process accepted `2 + 3 =` and displayed `5` afterward. TextEdit’s menubar remained visible after keyboard focus returned to Calculator. TextEdit needed one retry for the known dyld cache address reservation failure. The test reported `NO_XEPHYR` and the installed dyld mtime matched before and after. [Both apps with typing](dist/logs/debian13-vm/paired-typed-20261211.png) · [Resize](dist/logs/debian13-vm/paired-resized-20261211.png) · [Close](dist/logs/debian13-vm/paired-closed-20261211.png) · [Calculator result](dist/logs/debian13-vm/paired-calculator-return-20261211.png) · [Compositor log](dist/logs/debian13-vm/paired-metadata-wayland-20261211.log) · [TextEdit log](dist/logs/debian13-vm/paired-metadata-textedit-20261211.log) · [Calculator log](dist/logs/debian13-vm/paired-metadata-calculator-20261211.log) · [Test harness](dist/logs/debian13-vm/paired-metadata-harness-20261211.log)

To reproduce on the configured VM, run `bash ~/aqua4darling-work/stage/aqua-vm-paired-metadata.sh` while KDE Wayland is active. The test runner already stages the probe in `~/aqua4darling-work/prefix-calculator-vm/usr/lib/`. To rebuild it on the Mac from the project root:

```sh
clang -arch x86_64 -mmacosx-version-min=11.0 -O2 -dynamiclib \
    -Wl,-no_fixup_chains -Wl,-not_for_dyld_shared_cache -framework CoreFoundation \
    -install_name /usr/lib/libaqua-app-metadata-test.dylib \
    dist/experiments/big-sur-cache/overlays-src/app_startup_metadata_probe.c \
    -o /tmp/libaqua-app-metadata-test.dylib
```

Install it into the isolated prefix’s `usr/lib` and append `/usr/lib/libaqua-app-metadata-test.dylib` to `DYLD_INSERT_LIBRARIES` for both apps, after the crash tracer. Checkpoint 37 replaces the IOSurface probe used in this run. Verify `LC_DYLD_INFO_ONLY` with `otool -l`. The probe is opt-in and scoped to the pinned Big Sur stack.

### IOSurfaceRoot service wait on the Debian 13 VM

37. **Fixed Darling `iokitd` dropping its `IOSurfaceRoot` port right, and removed the IOSurface override (December 11, 2026)**
    - Without the override and with stock `iokitd`, TextEdit presented while Calculator connected to Smithay but drew nothing. Calculator’s main thread slept in the kernel at `0x7fff284dc66e`, the `sleep(1)` retry in Big Sur’s `_iosConnectInitalize`. That loop calls `IOServiceGetMatchingService(IOServiceMatching("IOSurfaceRoot"))` up to 241 times while the result is 0. `iokitd` was idle in its dispatch loop. Calculator presented about 1.3 seconds after TextEdit was killed. [Stacks and timeline](dist/logs/debian13-vm/iosurface-wait-stock-iokitd-20261211.log) · [Compositor log](dist/logs/debian13-vm/iosurface-wait-stock-iokitd-wayland-20261211.log)
    - Darling’s `IOSurfaceRoot` returns itself from `newUserClient`, and `is_io_service_open_extended` then released the user client. That dropped `iokitd`’s only send right to the registered service port. Matching replies copy that port (MIG disposition `MACH_MSG_TYPE_COPY_SEND`), so other clients received no service until no-senders deleted the static object and launchd restarted `iokitd`. A [standalone probe](dist/experiments/big-sur-cache/overlays-src/iosurface_service_probe.c) under the Big Sur cache reproduced it in one process: after one open and close, each later lookup took 7.8–8.8 seconds. [Stock probe log](dist/logs/debian13-vm/iosurface-service-stock-iokitd-20261211.log)
    - The [`iokitd` patch](patches/darling/src/external/iokitd/0001-iosurfaceroot-keep-service-send-right.patch) keeps the right when the user client is the service itself and adds the `iosurfaceroot-shared-client` guest test. Only `iokitd` was rebuilt with `scripts/cross-build-darling.sh --targets iokitd`, and it was installed in the isolated prefix. The same probe then completed every lookup in under 6 ms, and `iokitd` kept one PID across three probe processes. In the paired startup, Calculator presented about 1.8 seconds after connecting while TextEdit stayed up. [Patched probe log](dist/logs/debian13-vm/iosurface-service-patched-iokitd-20261211.log) · [Paired startup](dist/logs/debian13-vm/iosurface-wait-patched-iokitd-20261211.log)
    - The full paired workflow then passed without `libaqua-iosurface-test.dylib`. Neither app logged the override. Calculator displayed `2`, TextEdit accepted `aqua text` and resized from `586×476` to `668×544`, then released its document. Calculator displayed `5` afterward. Calculator needed one retry for the known dyld cache address reservation failure. The run reported `NO_XEPHYR` and the installed dyld mtime matched before and after. [Typing](dist/logs/debian13-vm/paired-iokitd-typed-20261211.png) · [Resize](dist/logs/debian13-vm/paired-iokitd-resized-20261211.png) · [Close](dist/logs/debian13-vm/paired-iokitd-closed-20261211.png) · [Calculator result](dist/logs/debian13-vm/paired-iokitd-calculator-return-20261211.png) · [Compositor log](dist/logs/debian13-vm/paired-iokitd-wayland-20261211.log) · [TextEdit log](dist/logs/debian13-vm/paired-iokitd-textedit-20261211.log) · [Calculator log](dist/logs/debian13-vm/paired-iokitd-calculator-20261211.log) · [Test harness log](dist/logs/debian13-vm/paired-iokitd-harness-20261211.log)

To reproduce, copy the built `iokitd` from the `aqua4darling-build` volume (`src/external/iokitd/iokitd`) to `~/aqua4darling-work/stage/iokitd-patched` on the VM. Stage the [harness](harness/README.md) with `harness/vm-stage.sh`, then run `aqua-vm-paired-iokitd.sh` from `~/aqua4darling-work/stage/` while KDE Wayland is active. It installs `iokitd` into the prefix and uses `SUDO_ASKPASS` for the input helpers. A new Darling tarball from the patch series will include the fix.

### App activation on the Debian 13 VM

38. **Compositor activation follows keyboard focus, and only the active app's menubar is drawn (December 11, 2026)**
    - `aqua-windowserver` tracks one active app. It activates an app when the app maps its first non-menubar window, when the user left-clicks one of its windows, and when keyboard input goes to it. If the active client disconnects, the app with the topmost remaining window becomes active. Releasing its last window does not deactivate an app. Each change sends the new opcode `OP_APP_ACTIVATE` (103, `wid=0`, `arg0` 1 or 0) to the old and new app. `visible_windows()` keeps a menubar only when its owner is active, so other apps' menubars are neither drawn nor hit-tested.
    - The SkyLight reader passes op 103 to `aqua_appkit_set_active`. Calling `activateIgnoringOtherApps:` and `deactivate` left `NSApp.active` unchanged in both apps: TextEdit stayed at 1 and Calculator at 0. The compositor still removed TextEdit's menubar after the final Calculator click. That mode is kept behind `AQUA_ACTIVATION_MODE=api`. [Per-app activation log](dist/logs/debian13-vm/activation-api-apps-20261211.log) · [Calculator return](dist/logs/debian13-vm/activation-api-calculator-return-20261211.png) · [Compositor log](dist/logs/debian13-vm/activation-api-wayland-20261211.log)
    - The default mode sends `NSApp` an `NSEventTypeAppKitDefined` event with the `ApplicationActivated` or `ApplicationDeactivated` subtype. The paired harness then logged four activations, in order: TextEdit at launch, Calculator at launch, TextEdit on click, Calculator on the final click. `NSApp.active` followed each change in both apps, and the key window became `106` for TextEdit and `100` for Calculator. TextEdit moved in front of Calculator when clicked. The inactive window's traffic lights were grey and the active window's were colored. TextEdit accepted typing, resized to `670×544`, and released its document. Calculator then displayed `5` with only its own window on screen. Calculator needed three retries for the known dyld cache reservation failure. The run reported `NO_XEPHYR`, and the stock dyld mtime was the same before and after. [Typing](dist/logs/debian13-vm/activation-event-typed-20261211.png) · [Resize](dist/logs/debian13-vm/activation-event-resized-20261211.png) · [Close](dist/logs/debian13-vm/activation-event-closed-20261211.png) · [Calculator return](dist/logs/debian13-vm/activation-event-calculator-return-20261211.png) · [Compositor log](dist/logs/debian13-vm/activation-event-wayland-20261211.log) · [TextEdit log](dist/logs/debian13-vm/activation-event-textedit-20261211.log) · [Calculator log](dist/logs/debian13-vm/activation-event-calculator-20261211.log) · [Test harness log](dist/logs/debian13-vm/activation-event-harness-20261211.log)
    - Calculator never created a `Menubar` window or called `SLSSetMenuBars` in the paired run, including while active. TextEdit created its menubar windows during launch, before any activation. [`launchservicesd_compat.c`](dist/experiments/big-sur-cache/overlays-src/launchservicesd_compat.c) makes the first app to check in the front app and `LSMenuBarOwnerASN` permanently, and it never sends notifications. In the standalone run, Calculator was the first app and created its menubar.

To reproduce, build with `scripts/build-windowserver.sh` and `build-compat-overlays.sh`. Install the compositor as `~/aqua4darling-work/bin/aqua-windowserver` and the SkyLight overlay as `System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight` in the prefix, then run `aqua-vm-paired-iokitd.sh`. The previous builds are kept in `~/aqua4darling-work/backup-pre-activation/` on the VM.

### Next step

- Make LaunchServices front-app and menubar ownership follow compositor activation so that the second app builds its own menubar.
- Extend the single-app event bridge to native SkyLight event-port delivery and broader keyboard layouts. The arithmetic tests exercise Calculator’s Basic keypad and US ANSI input.

### Draft question for Darling upstream

> Hi! I'm working on a separate experiment to get Intel Big Sur's Calculator, and eventually Finder and Dock, drawing windows under Darling with a Linux-backed SkyLight shim. In your December 3 post about Notes and Xcode 26.3, is the “macOS library cache” Apple's dyld shared cache or a different mechanism? Which libraries did the Notes demo take from macOS, and did it use Apple's AppKit or Darling's Cocotron AppKit? Does the approach support a Big Sur 11.7 x86_64 cache, or does it depend on newer macOS or ARM64? Is the code available or planned for publication?

The transcript records the draft and no posting or reply.

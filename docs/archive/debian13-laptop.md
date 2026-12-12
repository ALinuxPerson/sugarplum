# Debian 13 laptop bring-up archive

The December 10, 2026 bring-up used a physical Debian 13 x86_64 host. The current development host and reproduction instructions are in [the handoff](../../HANDOFF.md). The recorded logs and screenshots live in [the original evidence directory](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop`).

The final checkpoint on this host was **Apple TextEdit and Calculator interactive in one native Wayland compositor session** with an opt-in IOSurface diagnostic. TextEdit accepted typing, resized, and closed. Calculator accepted keyboard input before and after the TextEdit interaction and displayed `5` for `2 + 3 =`. See [checkpoint 32](#paired-app-resize-and-close) for the successful run and [checkpoint 31](#paired-app-startup-and-input) for the startup traces. See [checkpoint 30](#apple-textedit-on-wayland) for standalone TextEdit and [checkpoint 29](#normal-calculator-plug-in-loading) for Calculator’s normal `NSBundle` plug-in loading.

The Debian 13 x86_64 laptop has the pinned Darling build installed. On December 10, `uname` reported Darwin and Darling's bundled TextEdit opened in Xephyr on the laptop's Wayland desktop through XWayland. The Big Sur media is on the laptop in `~/aqua4darling/media/20G1443/`. All seven manifest checksums match.

Apple's Big Sur Calculator opens in Xephyr and returned `5` after the `2 + 3 =` button sequence. This control run used Apple Calculate and OAuth with Darling's Cocotron AppKit. Subsequent prefix-isolated runs initialized Git cleanly (baseline commit `d026502`, `.gitignore` excluding Apple media/tarballs/rebuilt binaries/ELF `dist/windowserver/`) and expanded the Intel cache selection to **273** entries ([calculator-boundary-selection.txt](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt), including `/usr/lib/libobjc.A.dylib`, `CoreServicesInternal`, unversioned `RunningBoardServices`, `/usr/lib/system/libcache.dylib`, and `vImage.framework/.../libCGInterfaces.dylib`) with prefix overlays built by [build-compat-overlays.sh](../../dist/experiments/big-sur-cache/build-compat-overlays.sh) (`libsystem_eligibility.dylib`, skylight_compat.c over `SkyLightStock`, clean-room `launchservicesd` XPC responder, Big Sur `11.7.11` `SystemVersion.plist`, and per-thread `SA_ONSTACK`, `tl_in_os_log`, and `SIGTERM` tracing in [crash_trace.c](../../dist/experiments/big-sur-cache/overlays-src/crash_trace.c)) plus Big Sur UI/ICU/ATS resources (`SystemAppearance.bundle`, `Fonts`, `ColorSync/Profiles`, `Keyboard Layouts`, `ATS`/`CF`/`Foundation` resources, framework `Resources` symlinks including `HIToolbox.framework/Resources/Extras2.rsrc`, and `/usr/share/icu/icudt66l.dat`). To remove all X11/Xephyr dependencies, [crates/windowserver/](../../crates/windowserver/Cargo.toml) implements a **Smithay `0.6` nested Wayland compositor daemon (`aqua-windowserver`)** cross-compiled via [build-windowserver.sh](../../scripts/build-windowserver.sh) on `aqua4darling/cross-build:debian13` (`x86_64-unknown-linux-gnu`) and bridged to skylight_compat.c over Unix socket `/tmp/aqua-windowserver.sock` + shared `mmap` ARGB8888 buffers. In the first live Wayland run on KDE `wayland-0` (`20261210-195025`, zero Xephyr/X11), `aqua-windowserver` opened a hardware-accelerated `PLATFORM_WAYLAND_KHR` GLES surface on Intel Iris Plus Mesa (`1280x800`) and composited **both Apple's Big Sur Calculator Menubar (`wid=101`, `1280x24`, ` Calculator File Edit View Convert Speech Window Help`) and Apple AppKit's Calculator window (`wid=100`, `326x215` at `(171,157)`, rounded corners, traffic lights, SF Display `0`)** right-side-up with zero crashes (`POST_LAUNCH_TIMEOUT ticks=40`, `exit=143`). This run predates the launch and input bridge in checkpoint 28. [Cocotron control screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/calculator-2-plus-3.png`) · [Live Smithay Wayland screenshot (20261210-195025)](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-wayland-20261210-195025.png`) · [Smithay windowserver log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-windowserver-20261210-195025.log`) · [SkyLight Wayland trace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-195025.log`) · [launchservicesd daemon XPC log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-daemon-20261210-195025.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-libtrace-20261210-195025.log`)

The Xephyr runner (`run-probe.sh`) and the bootstrap script's Xephyr GUI smoke test have since been removed. The commands below that use them work only from older commits.

## Historical host notes

- The cooling fan was inoperative and the CPU throttled to about 200 MHz at 84–85°C. Tests used bounded probes and builds ran elsewhere.
- Transfers to and from this host used one file per `scp` command. Its installed dyld was preserved at the recorded December 7, 2026 19:50:45 mtime.
- The original feasibility analysis recorded the following hardware and display assumptions on December 7.

| | Original target | Rationale |
|---|---|---|
| Hardware | **A separate x86_64 machine, preferably an Intel Mac** | An x86_64 VM on Apple Silicon is fully emulated and too slow for graphics work. An Intel Mac also fits Apple's licence, which allows macOS software only on Apple-branded hardware. |
| Display | **Nested X11 first, Wayland (labwc/wlroots) later** | X11 has standard window-management hooks ([EWMH](https://specifications.freedesktop.org/wm/latest/)). win4wine also treats its Wayland session as more experimental than its X11 one. |

## Baseline evidence

- [TextEdit screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/textedit-xephyr.png`), [CLI log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/smoke-cli-20261210-114300.log`), [TextEdit log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/smoke-textedit-20261210-114300.log`), and [environment record](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/env-20261210-114300.txt`). The host renderer was Mesa Intel Iris Plus Graphics. The install preserved launcher mode `4755`, root ownership, and `cap_sys_admin=ep` on `fseventsd`.
- The first SSH run exposed terminal job-control and command argument handling bugs in the bootstrap. The fixed version closes stdin for noninteractive Darling calls and uses explicit command arguments or `zsh -c` where the command uses shell syntax. `--smoke-only` passed over SSH using the laptop desktop session's `DISPLAY` and `XAUTHORITY`.

## Reproducing the laptop install

1. Finish installing Debian 13 and log into a graphical desktop that can open Xephyr through X11 or XWayland. Run the bootstrap as the normal desktop user. It invokes `sudo` where needed.
2. Copy `scripts/`, `patches/`, and the following three files. Keep the sidecars next to the archive with their original names. Also copy `media/20G1443/` for the later Apple-app experiment. The media is roughly 2.5 GB when copied and the TextEdit baseline can run before it arrives.

   - `dist/darling-24865bfc2675-x86_64-debian13.tar.zst`
   - `dist/darling-24865bfc2675-x86_64-debian13.tar.zst.sha256`
   - `dist/darling-24865bfc2675-x86_64-debian13.manifest.txt`

3. Run these commands from the project directory on the laptop.

   ```bash
   (cd dist && sha256sum -c darling-24865bfc2675-x86_64-debian13.tar.zst.sha256)
   scripts/bootstrap-debian13.sh --from-tarball dist/darling-24865bfc2675-x86_64-debian13.tar.zst
   ```

4. Keep `~/aqua4darling-work/logs/` from the run. The environment record, CLI log, TextEdit log, and any screenshot are the evidence for the baseline. If the CLI fails, diagnose it first. If the CLI passes and the GUI fails, start with the TextEdit and Xephyr logs and the recorded display and graphics details. Once Darling is installed, use `scripts/bootstrap-debian13.sh --smoke-only` to rerun both tests. The default GUI timeout is 20 seconds and can be adjusted with `--smoke-timeout SECS`.

The tarball path installs runtime and smoke-test dependencies, installs into `/usr/local`, preserves setuid-root on the Darling launcher, restores `cap_sys_admin+ep` on `fseventsd` from the manifest, and records the installed commit. The bootstrap runs `uname -a` and `sw_vers` inside Darling before launching its bundled TextEdit with `STUB_VERBOSE=1`. A successful GUI run produces a screenshot and a summary of stub calls.

## Big Sur launch evidence

All probes used Big Sur 11.7.11 (20G1443), x86_64, the pinned Darling commit and build patch, and Xephyr on XWayland. The [media verification log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/big-sur-checksums-20261210-114510.log`) records the checksums checked on the laptop.

| Probe | First loader failure |
| --- | --- |
| Calculator with Darling's frameworks | dyld expected `_OBJC_CLASS_$_CurrencyCache` in `Calculate.framework`. The stock framework lacks the export. `DYLD_SHARED_CACHE_DIR` with `DYLD_SHARED_REGION=private` produced the same result. |
| Finder with Darling's frameworks | dyld could not find `VoiceShortcutClient.framework`. |
| Calculator with extracted Apple Calculate | dyld rejected the image with `overlapping segments`. The extracted framework exports `CurrencyCache`. |
| Calculator with extracted Apple Calculate and AppKit | dyld rejected Apple AppKit with `overlapping segments` before it reached Calculate. |

Each launch exited `134` with zero Xephyr windows. The original launches are in the [Calculator and Finder trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/big-sur-20G1443-20261210-114510.log`). For the [Apple framework trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/big-sur-prefix-20261210-114828.log`), the framework images came from `ipsw dyld extract --slide`. Both images had zero rebase data in `LC_DYLD_INFO_ONLY`. The run placed them at their install paths in `~/aqua4darling-work/prefix-big-sur-20G1443`, a separate `DPREFIX` on the laptop. The stock Darling install and baseline prefix remain available for comparisons.

## Intel shared-cache experiment

The experimental dyld under `dist/experiments/big-sur-cache/` opts into the legacy private mapper in the pinned dyld submodule `5e30a5f48a7423220ac54dcdaeed912ac1019fb9`. It serves only the requested install names from the cache. Darling's Mach-O signature verifier reports zero signed coverage for the raw cache, so this diagnostic build verifies the full SHA-256 of the pinned Big Sur cache as a fallback. It reserves only the address span containing the validated mappings because the nominal Big Sur shared region extends above the laptop's 47-bit user address limit. The build and laptop runner are in the same directory, and the runner creates a fresh `DPREFIX` for each test. The public split-cache image selection stack targets ARM64. [Legacy private mapper](https://github.com/darlinghq/darling-dyld/pull/19) · [Darling signature RPC](https://github.com/darlinghq/darling-xnu/commit/67e3417c35cdc3c7fe2c2f1f40f575107d079893) · [Split-cache image selection](https://github.com/darlinghq/darling-dyld/pull/50) · [Experimental dyld patch](../../dist/experiments/big-sur-cache/cache-probe-verified.patch)

The Calculate-only run selected Apple Calculate and stopped at its missing `OAuth.framework`. Adding OAuth got through loader startup and produced a viewable 232×321 Calculator window. The captured launch was terminated after the screenshot. The trace contains Cocotron warnings for `NSButtonCell` and `NSTouchBar` methods. Some launches failed to reserve the cache address span and succeeded on retry. [Calculate-only trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-120658.log`) · [Calculator screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/calculator-xephyr.png`)

On the laptop, run `bash ~/aqua4darling/dist/experiments/big-sur-cache/run-probe.sh --with-oauth --test-input` from an SSH session while the desktop user is logged in. Use `--with-apple-appkit --test-input` for the first Apple AppKit comparison and `--with-remote-view-services --test-input` to include its RemoteViewServices dependency. Append absolute install names after `--test-input` to select additional cache images. The runner uses the desktop display credentials to start Xephyr and retries address reservation failures. It saves launch logs and captures the calculation result if the Calculator window appears. The stock runtime is available at `/usr/local` and the test loader stays inside the experiment prefix. [Darling AppKit input trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-121637-1.log`)

## AppKit and Wayland bring-up

### Completed AppKit dependency probes (December 10, 2026)

1. **`libspindump.dylib` probe (`20261210-122844`)**: Adding `/usr/lib/libspindump.dylib` (UUID `E090FDF1-6C64-39B9-A750-63EC6AB7E0C1`) loaded it from the cache, loaded Darling's `UniformTypeIdentifiers`, `CoreAutoLayout`, and `Metal`, and stopped at AppKit's next missing dependency `/usr/lib/liblangid.dylib` (`exit=134`). [libspindump probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-122844.log`) · [libspindump launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-122844-2.log`)
2. **Apple AppKit dependency inventory**: Against `/usr/local/libexec/darling` and the Big Sur `20G1443` Intel cache, Apple `AppKit` has 48 direct dylib load commands:
   - **40** are already present in Darling's prefix (kept on Darling's implementations).
   - **1** weak dependency is absent from Darling (`LC_LOAD_WEAK_DYLIB /usr/lib/libapp_launch_measurement.dylib`, in cache).
   - **7** required dependencies are absent from Darling and present in the cache, with zero further missing-from-Darling transitive dependencies: `RemoteViewServices`, `XCTTargetBootstrap`, `/usr/lib/libspindump.dylib`, `/usr/lib/liblangid.dylib`, `CoreSVG`, `DFRFoundation`, and `MultitouchSupport`.
3. **Full 10-image AppKit closure probe (`20261210-123004`)**: Ran with `--with-remote-view-services --test-input` plus the remaining 5 missing AppKit dependencies:
   - `Calculate` (`24BC88FF-2324-34C2-B63F-80C09B4FED3A`)
   - `OAuth` (`A8AFA972-AED0-32EF-AA30-53C4FDA5A895`)
   - `AppKit` (`FA68A033-FD64-3F0B-8869-5C42CB9C6BE4`)
   - `RemoteViewServices` (`960463A4-6F65-3E89-8918-FA77BF9F6ADC`)
   - `XCTTargetBootstrap` (`41D5117E-E262-3638-B01E-494487E7DB39`)
   - `/usr/lib/libspindump.dylib` (`E090FDF1-6C64-39B9-A750-63EC6AB7E0C1`)
   - `/usr/lib/liblangid.dylib` (`D6DDBEB6-7A9A-3F00-8DEF-18934CFC0A08`)
   - `CoreSVG` (`6215F1BD-17B3-3B6E-8FB1-3C0AD5AD3C26`)
   - `DFRFoundation` (`C10A9E83-76B8-35E7-9604-F29855DD76D8`)
   - `MultitouchSupport` (`9F19F332-ADC4-3D35-A9ED-C62AC334A704`)

   Command run on the laptop:

   ```bash
   bash ~/aqua4darling/dist/experiments/big-sur-cache/run-probe.sh \
     --with-remote-view-services --test-input \
     /System/Library/PrivateFrameworks/XCTTargetBootstrap.framework/Versions/A/XCTTargetBootstrap \
     /usr/lib/libspindump.dylib \
     /usr/lib/liblangid.dylib \
     /System/Library/PrivateFrameworks/CoreSVG.framework/Versions/A/CoreSVG \
     /System/Library/PrivateFrameworks/DFRFoundation.framework/Versions/A/DFRFoundation \
     /System/Library/PrivateFrameworks/MultitouchSupport.framework/Versions/A/MultitouchSupport
   ```

   **Result (`exit=134`)**: All 10 cache images and every Darling dylib in the graph loaded with zero missing images (attempt 1 hit the known cache reservation error; attempt 2 mapped the cache). Dyld then stopped at symbol binding before any window mapped:

   ```text
   dyld: Symbol not found: _CGEventCopyNextEvent
     Referenced from: /System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices (which was built for Mac OS X 11.7)
     Expected in: /System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics
   ```

   [Full dependency-set probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-123004.log`) · [Full dependency-set launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-123004-2.log`) · [XCTTargetBootstrap loader trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-122233-1.log`)

4. **13-image CoreGraphics closure probe (`20261210-123456`)**: Added Apple's `CoreGraphics` and its two missing-from-Darling transitive dependencies (`libFontParser.dylib` and `libhvf.dylib`, whose remaining dependencies are all in Darling):
   - `/System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics` (`7077F2E7-B135-3866-BD53-85F77B567513`)
   - `/System/Library/PrivateFrameworks/FontServices.framework/libFontParser.dylib` (`E2A105F9-8B39-3A45-94CE-6BF2DB31EB25`)
   - `/System/Library/PrivateFrameworks/FontServices.framework/libhvf.dylib` (`24525668-9221-3A7B-8C64-CDAE418049DA`)

   Command run on the laptop:

   ```bash
   bash ~/aqua4darling/dist/experiments/big-sur-cache/run-probe.sh \
     --with-remote-view-services --test-input \
     /System/Library/PrivateFrameworks/XCTTargetBootstrap.framework/Versions/A/XCTTargetBootstrap \
     /usr/lib/libspindump.dylib \
     /usr/lib/liblangid.dylib \
     /System/Library/PrivateFrameworks/CoreSVG.framework/Versions/A/CoreSVG \
     /System/Library/PrivateFrameworks/DFRFoundation.framework/Versions/A/DFRFoundation \
     /System/Library/PrivateFrameworks/MultitouchSupport.framework/Versions/A/MultitouchSupport \
     /System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics \
     /System/Library/PrivateFrameworks/FontServices.framework/libFontParser.dylib \
     /System/Library/PrivateFrameworks/FontServices.framework/libhvf.dylib
   ```

   **Result (`exit=134`)**: Attempt 1 mapped the cache, loaded all 13 cache images and all Darling libraries in the graph, cleared `RemoteViewServices`'s `_CGEventCopyNextEvent` binding check, and stopped at:

   ```text
   dyld: Symbol not found: __CFURLCopyResourcePropertyValuesAndFlags
     Referenced from: /System/Library/PrivateFrameworks/FontServices.framework/libFontParser.dylib (which was built for Mac OS X 11.7)
     Expected in: /System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation
   ```

   [13-image CoreGraphics probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-123456.log`) · [13-image CoreGraphics launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-123456-1.log`)

5. **16-image `CoreFoundation` probe (`20261210-123906`)**: Added Apple's `CoreFoundation`, its missing-from-Darling dependency `/usr/lib/libfakelink.dylib`, and Apple's `SoftLinking` (whose `__sl_dlopen_audited` symbol is absent from Darling's `SoftLinking`):
   - `/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation` (`BDBC7E56-C3AC-3561-A7C6-A422093307AD`)
   - `/usr/lib/libfakelink.dylib` (`6002BC93-3627-366E-8D21-A552D56CB215`)
   - `/System/Library/PrivateFrameworks/SoftLinking.framework/Versions/A/SoftLinking` (`3D0CEDFD-B263-39CA-8B31-E0A498D05EB3`)

   **Result (`exit=134`)**: All 16 cache images loaded, cleared `libFontParser.dylib`'s `__CFURLCopyResourcePropertyValuesAndFlags` check, and stopped at `Symbol not found: _SANDBOX_CHECK_ALLOW_APPROVAL` (referenced by `CoreFoundation`, expected in `libSystem.B.dylib` / `libsystem_sandbox.dylib`). [16-image CoreFoundation probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-123906.log`) · [16-image CoreFoundation launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-123906-1.log`)

6. **17-image `libsystem_sandbox.dylib` probe (`20261210-123945`)**: Added `/usr/lib/system/libsystem_sandbox.dylib` (`1E19BC49-484C-32BB-8BB7-99D41C63F86E`), which has 0 missing dependencies and 0 missing imports against Darling's `/usr/lib/system/*`.

   Command run on the laptop:

   ```bash
   bash ~/aqua4darling/dist/experiments/big-sur-cache/run-probe.sh \
     --with-remote-view-services --test-input \
     /System/Library/PrivateFrameworks/XCTTargetBootstrap.framework/Versions/A/XCTTargetBootstrap \
     /usr/lib/libspindump.dylib \
     /usr/lib/liblangid.dylib \
     /System/Library/PrivateFrameworks/CoreSVG.framework/Versions/A/CoreSVG \
     /System/Library/PrivateFrameworks/DFRFoundation.framework/Versions/A/DFRFoundation \
     /System/Library/PrivateFrameworks/MultitouchSupport.framework/Versions/A/MultitouchSupport \
     /System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics \
     /System/Library/PrivateFrameworks/FontServices.framework/libFontParser.dylib \
     /System/Library/PrivateFrameworks/FontServices.framework/libhvf.dylib \
     /System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation \
     /usr/lib/libfakelink.dylib \
     /System/Library/PrivateFrameworks/SoftLinking.framework/Versions/A/SoftLinking \
     /usr/lib/system/libsystem_sandbox.dylib
   ```

   **Result (`exit=134`)**: Attempt 2 mapped the cache, loaded all 17 cache images, cleared all four missing `libsystem_sandbox` symbols (`_SANDBOX_CHECK_ALLOW_APPROVAL`, `_SANDBOX_CHECK_CANONICAL`, `_sandbox_container_path_for_audit_token`, `_sandbox_passthrough_access`), and stopped at the single remaining `libSystem.B.dylib` import missing for Apple `CoreFoundation`:

   ```text
   dyld: Symbol not found: __dirhelper_relative
     Referenced from: /System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation (which was built for Mac OS X 11.7)
     Expected in: /usr/lib/libSystem.B.dylib
   ```

   [17-image libsystem_sandbox probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-123945.log`) · [17-image libsystem_sandbox launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-123945-2.log`)

7. **19-image `CoreFoundation` + `libsystem_coreservices` probe (`20261210-124220`)**: Added `/usr/lib/system/libsystem_coreservices.dylib` (`6D84FA08-CB2B-34E1-9AB4-A54E82CB9161`) and `/usr/lib/system/libsystem_containermanager.dylib` (`45445167-AFC7-3406-A858-9AE8D8F45907`).

   Command run on the laptop:

   ```bash
   bash ~/aqua4darling/dist/experiments/big-sur-cache/run-probe.sh \
     --with-remote-view-services --test-input \
     /System/Library/PrivateFrameworks/XCTTargetBootstrap.framework/Versions/A/XCTTargetBootstrap \
     /usr/lib/libspindump.dylib \
     /usr/lib/liblangid.dylib \
     /System/Library/PrivateFrameworks/CoreSVG.framework/Versions/A/CoreSVG \
     /System/Library/PrivateFrameworks/DFRFoundation.framework/Versions/A/DFRFoundation \
     /System/Library/PrivateFrameworks/MultitouchSupport.framework/Versions/A/MultitouchSupport \
     /System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics \
     /System/Library/PrivateFrameworks/FontServices.framework/libFontParser.dylib \
     /System/Library/PrivateFrameworks/FontServices.framework/libhvf.dylib \
     /System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation \
     /usr/lib/libfakelink.dylib \
     /System/Library/PrivateFrameworks/SoftLinking.framework/Versions/A/SoftLinking \
     /usr/lib/system/libsystem_sandbox.dylib \
     /usr/lib/system/libsystem_coreservices.dylib \
     /usr/lib/system/libsystem_containermanager.dylib
   ```

   **Result (`exit=134`)**: Attempt 1 mapped the cache, loaded all 19 cache images, and completed Apple `CoreFoundation`'s own symbol binding against Darling's `libSystem.B.dylib`, `libobjc.A.dylib`, and `libicucore.A.dylib`. Dyld then stopped when binding Darling's `Security.framework` against Apple's `CoreFoundation`:

   ```text
   dyld: Symbol not found: _OBJC_CLASS_$_NSCharacterSet
     Referenced from: /System/Library/Frameworks/Security.framework/Versions/A/Security
     Expected in: /System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation
   ```

   [19-image CoreFoundation probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-124220.log`) · [19-image CoreFoundation launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-124220-1.log`)

8. **265-image full non-`SkyLight` / non-`libSystem` / non-`libobjc` closure (`20261210-130817`)**: Generated [the 265-image selection list](../../dist/experiments/big-sur-cache/calculator-non-skylight-selection.txt) (`261` extra images plus the `4` images from `--with-remote-view-services`) covering every required and Darling-present weak dependency reachable from Calculator's 12 direct libraries plus `libsystem_sandbox.dylib`, `libsystem_coreservices.dylib`, and `libsystem_containermanager.dylib` (while omitting 34 weak dependencies absent from Darling).

   Command run on the laptop:

   ```bash
   mapfile -t imgs < ~/aqua4darling/dist/experiments/big-sur-cache/calculator-non-skylight-selection.txt
   bash ~/aqua4darling/dist/experiments/big-sur-cache/run-probe.sh \
     --with-remote-view-services --test-input "${imgs[@]}"
   ```

   **Result (`exit=134`)**: Attempt 1 mapped the cache, loaded all **265** unique images from the Big Sur shared cache and **37** unique images from the Darling prefix (`SkyLight`, `libobjc.A.dylib`, `libSystem.B.dylib`, and 34 `/usr/lib/system/*` dylibs — zero Darling GUI/Foundation/CoreFoundation frameworks), cleared all framework-layer symbol checks, and stopped at:

   ```text
   dyld: Symbol not found: _os_channel_advance_slot
     Referenced from: /usr/lib/libpcap.A.dylib (which was built for Mac OS X 11.7)
     Expected in: /usr/lib/libSystem.B.dylib
   ```

   [265-image probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-130817.log`) · [265-image launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-130817-1.log`)

9. **267-image + compatibility-overlay probe (`20261210-140641`)**: Generated [the 267-image selection list](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt) (adding Big Sur `/usr/lib/system/libsystem_m.dylib` and `/usr/lib/system/libcorecrypto.dylib` to the 265-image closure) and built two prefix-only Mach-O x86_64 overlays via [build-compat-overlays.sh](../../dist/experiments/big-sur-cache/build-compat-overlays.sh):
   - `overlays/usr/lib/system/libsystem_eligibility.dylib` (`9DF9AE73-7434-3BB5-82FA-3F7B44A2D516`, zero dependencies, 131 exports: `os_eligibility_get_domain_answer` + 130 `libSystem.B.dylib` function stubs).
   - `overlays/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight` (`8B77278B-F8DD-3FA9-8D80-8D1BC44ED0E6`, re-exporting Darling's stock `SkyLightStock` `3C15E819-AE45-34BB-B6CE-5DD6B013FAD2` plus 17 `STUB_VERBOSE`-aware functions, 4 `uint32_t` constants, and 23 `CFStringRef` constants).

   Command run on the laptop:

   ```bash
   mapfile -t imgs < ~/aqua4darling/dist/experiments/big-sur-cache/calculator-boundary-selection.txt
   DARLING_CACHE_PROBE_OVERLAY_DIR=~/aqua4darling/dist/experiments/big-sur-cache/overlays \
   bash ~/aqua4darling/dist/experiments/big-sur-cache/run-probe.sh \
     --with-remote-view-services --test-input "${imgs[@]}"
   ```

   **Result (`exit=134`)**: Control `darling shell uname -a` passed with the overlays installed. Attempt 2 mapped the cache, loaded all **267** Apple cache images (including `libsystem_m.dylib` `8C16600E-E1C6-3385-81DB-46A77D92A83F` and `libcorecrypto.dylib` `BDD3FF5E-34F8-3AC0-A05C-F9AC17C88BBF`) plus the overlays, cleared `_os_channel_advance_slot`, and stopped at:

   ```text
   dyld: Symbol not found: _container_create_or_lookup_app_group_paths_from_entitlements
     Referenced from: /System/Library/Frameworks/CoreServices.framework/Versions/A/Frameworks/LaunchServices.framework/Versions/A/LaunchServices (which was built for Mac OS X 11.7)
     Expected in: /usr/lib/libSystem.B.dylib
   ```

   [267-image overlay probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-140641.log`) · [267-image overlay launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-140641-2.log`)

10. **267-image + 137-export overlay probe (`20261210-141322`)**: Added `___crashreporter_info__` (`const char *__crashreporter_info__ = 0;`) and the 5 `container_*` stubs to [libsystem_eligibility_compat.c](../../dist/experiments/big-sur-cache/overlays-src/libsystem_eligibility_compat.c), rebuilt via [build-compat-overlays.sh](../../dist/experiments/big-sur-cache/build-compat-overlays.sh) (`libsystem_eligibility.dylib` UUID `40508EB3-5B18-3B1C-A837-245F67EBA842`, 137 exports), copied the updated `libsystem_eligibility.dylib` to the laptop, and re-ran the 267-image overlay probe.

    **Result (`exit=139`)**: Control `darling shell uname -a` passed, Attempt 1 mapped the cache, loaded all **267** Apple cache images + both overlays, and **completed all dyld symbol binding with zero missing symbols**. A follow-up `DYLD_PRINT_INITIALIZERS=1 STUB_VERBOSE=1` run in the same prefix showed initializers completing for `libSystem.B.dylib`, `libc++.1.dylib`, `libobjc.A.dylib`, Apple `CoreFoundation` (`-init`), `libpcap.A.dylib`, `libnetwork.dylib`, `libmecabra.dylib`, `CoreText` (`-init`), `ATSUI`, `SkyLightStock`, `CoreDisplay` (8 initializers), and `libcrypto.44.dylib`, followed by a `SIGSEGV` (`exit=139`) inside `/System/Library/Frameworks/LDAP.framework/Versions/A/LDAP` initializer `0x7fff32e30264`:

    ```text
    dyld: calling initializer function 0x7fff32e30264 in /System/Library/Frameworks/LDAP.framework/Versions/A/LDAP
    ```

    [267-image binding-complete probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-probe-20261210-141322.log`) · [267-image binding-complete launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-launch-20261210-141322-1.log`) · [Initializer trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-init-20261210-141322.log`)

11. **Crash-trace diagnostic on `20261210-141322`**: Built [crash_trace.c](../../dist/experiments/big-sur-cache/overlays-src/crash_trace.c) (`libdarling_crash_trace.dylib`) and ran Calculator inside `prefix-intel-cache-20261210-141322` with `DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib DYLD_PRINT_INITIALIZERS=1 STUB_VERBOSE=1`.

    **Result (`exit=139`, `signal=11`)**: The crash did **not** occur in `LDAP` — it happened concurrently on a `libdispatch`/`libxpc` `CFPrefsDaemon` worker thread inside Darling's `/usr/lib/libobjc.A.dylib`:

    ```text
    [crash_trace] signal=11 code=0 si_addr=0x0000000000000000
    [crash_trace] rip=0x00007f4212f166e3 rdi=0xe94067cdd1a209d9 rdx=0x00007ffffffffff8
    [crash_trace] pc : 0x00007f4212f166e3 (/usr/lib/libobjc.A.dylib +0x96e3, objc_opt_respondsToSelector +0x13)
    [crash_trace] #00: __CFCopyFormattingDescription +0x137 (CoreFoundation)
    [crash_trace] #01: __CFStringAppendFormatCore +0x2f5b (CoreFoundation)
    [crash_trace] #05: _CFPrefsGetPathForManagedBundleID +0x1ca (CoreFoundation)
    [crash_trace] #11: __39-[CFPrefsDaemon initWithRole:testMode:]_block_invoke_3 +0x169 (CoreFoundation)
    [crash_trace] #12..#15: libxpc (call_event_handler, dispatch_mach_handler) -> libdispatch
    ```

    **Root cause**: Inspecting Darling's `libobjc.A.dylib` (`otool -tv`) shows `_objc_msgSend` checks `testb $0x1, %dil` for tagged pointers, whereas `_objc_opt_respondsToSelector` (`+0x96d0`), `_objc_opt_isKindOfClass` (`+0x9660`), and `_objc_opt_class` (`+0x9550`) do **not** guard against tagged pointers — they immediately dereference `(%rdi)` (`andq (%rdi), %rdx`). Apple's `CoreFoundation` created an obfuscated tagged pointer (`0xe94067cdd1a209d9`, bit 0 set) and passed it to `_objc_opt_respondsToSelector` inside `__CFCopyFormattingDescription`, causing an immediate `SIGSEGV`. Darling's `libobjc.A.dylib` exports `OBJC_DISABLE_TAGGED_POINTERS` / `_DisableTaggedPointers`.

    [Crash backtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-crash-20261210-141322.log`)

12. **`OBJC_DISABLE_TAGGED_POINTERS=YES` probe on `20261210-141322`**: Ran Calculator inside `prefix-intel-cache-20261210-141322` with `OBJC_DISABLE_TAGGED_POINTERS=YES DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib STUB_VERBOSE=1 DYLD_PRINT_INITIALIZERS=1`.

    **Result (`exit=134`, `signal=6` `SIGABRT`)**: Disabling tagged pointers bypassed the `objc_opt_respondsToSelector` segfault, completed **all** 267 framework initializers, entered Calculator's `main()` and AppKit startup (`NSApplicationMain` -> `+[NSApplication sharedApplication]` -> `-[NSApplication init]` -> `_NSInitializeAppContext`), entered `HIToolbox` (`MenuBarInstance::IsVisible()` -> `GetCurrentProcess()`), and aborted inside `HIServices::_RegisterApplication`:

    ```text
    [crash_trace] #02: abort +0x6d (libsystem_c.dylib)
    [crash_trace] #03: _RegisterApplication +0x3541 (HIServices)
    [crash_trace] #04: GetCurrentProcess +0x17 (HIServices)
    [crash_trace] #05: _ZN15MenuBarInstance18GetAggregateUIModeEPjS0_ +0x3f (HIToolbox)
    [crash_trace] #06: _ZN15MenuBarInstance9IsVisibleEv +0x33 (HIToolbox)
    [crash_trace] #07: _NSInitializeAppContext +0x23 (AppKit)
    [crash_trace] #08: -[NSApplication init] +0x1a1 (AppKit)
    [crash_trace] #09: +[NSApplication sharedApplication] +0x78 (AppKit)
    [crash_trace] #10: NSApplicationMain +0x199 (AppKit)
    [crash_trace] #11: start +0x1 (libdyld.dylib)
    ```

    Disassembling `HIServices` at `0x7fff255eb5f7..0x7fff255eb711` shows the exact `abort()` site logs:

    ```text
    _RegisterApplication(), unable to get application ASN from launchservicesd, and this application requires an ASN, so aborting.  error=#%d.
    ```

    The log also shows `libxpc` stubs (`xpc_copy_entitlement_for_token`, `xpc_transaction_begin`, `xpc_transaction_end`) firing during startup, and `_RegisterApplication` aborted before reaching `SkyLight` window creation.

    [NSApplicationMain / _RegisterApplication trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-notag-20261210-141322.log`)

13. **Minimal `launchservicesd` XPC responder + Big Sur `SystemVersion.plist` discovery (`20261210-165536` / `20261210-170428`)**:
    - Implemented launchservicesd_compat.c (built into `overlays/System/Library/CoreServices/launchservicesd`, linking only `/usr/lib/libSystem.B.dylib`, with `LC_DYLD_INFO_ONLY` and no chained fixups) listening on Mach service `com.apple.coreservices.launchservicesd` via Darling's existing `com.apple.coreservices.launchservicesd.plist`.
    - When launched on `20261210-165536` against Darling's stock prefix, `launchservicesd` booted cleanly (`listening on Mach service com.apple.coreservices.launchservicesd`), yet Calculator still aborted at `_RegisterApplication +0x3541` (`0x7fff255eb711`) with **zero** incoming XPC messages.
    - Disassembling `HIServices::_RegisterApplication` (`0x7fff255eb5f7..0x7fff255eb711` and `0x7fff255eb95c..0x7fff255eba4a`) revealed two separate `abort()` paths: `0x7fff255eb668` (ASN failure) and `0x7fff255eb70c` (macOS version check failure). Big Sur `HIServices` reads `/System/Library/CoreServices/SystemVersion.plist` and checks `(major - 10) <= 5` (accepting only macOS `10.x..15.x`); Darling's `SystemVersion.plist` reported `26.4` (`25E246`), causing `_RegisterApplication` to abort before ever calling `_LSApplicationCheckIn`. Because `darlingserver` resets `SystemVersion.plist` when booting a prefix, installing [SystemVersion.plist](../../dist/experiments/big-sur-cache/overlays-src/SystemVersion.plist) (`ProductVersion = 11.7.11`, `ProductBuildVersion = 20G1443`) inside the booted prefix (`sw_vers` verified `11.7.11` / `20G1443`) cleared the version check.
    - **Result (`20261210-170428`, `exit=132`, `signal=4` `SIGILL`)**: With the 267-image selection + overlays (`libsystem_eligibility.dylib`, `SkyLight` wrapper, `launchservicesd_compat`, `SystemVersion.plist = 11.7.11`) and `OBJC_DISABLE_TAGGED_POINTERS=YES`:
      - `launchservicesd` handled `cmd=100` (`kLSXPCInitializeConnection`, `serverversion=0x10900000`), `cmd=500` (`_LSApplicationCheckIn`, assigned `pid=83 asn=0x1001 front=0x1001`), `cmd=510` (`_LSSetApplicationInformation`), `cmd=300` (`_LSCopyFrontUIApplication` -> `ASN:0x0-0x1001:`), `cmd=410` (notification receivers, x3), plus `cmd=110`/`320`/`360`.
      - `HIServices::_RegisterApplication` **completed without aborting** (`Registered, pid=83 ASN=0x0,0x1001` / `_RegisterApplication( pid 83 => 0x0,0x1001) type=foreground`) and immediately reached the **WindowServer / `SkyLight` boundary**:
        ```text
        com.apple.hiservices/processmgr Error: _RegisterApplication(), FAILED TO establish the default connection to the WindowServer, _CGSDefaultConnection() is NULL.
        ```
      - Calculator then crashed with `SIGILL` (`ud2`) on a background `libdispatch` worker thread inside Apple's `CoreFoundation`:
        ```text
        [crash_trace] signal=4 code=1 si_addr=0x00007fff2053b7ef
        [crash_trace] pc : 0x00007fff2053b7ef (CoreFoundation +0x1b57ef, ____CFLookupCoreServicesInternalFunction_block_invoke.cold.1 +0x4f)
        [crash_trace] #05: __CFLookupCoreServicesInternalFunction +0x49 (CoreFoundation)
        [crash_trace] #06: ____CFCoreServicesInternal__FSURLCopyResourcePropertyForKey_block_invoke +0x10 (CoreFoundation)
        [crash_trace] #11: CFURLCopyResourcePropertyForKey +0xf0 (CoreFoundation)
        [crash_trace] #12: ____CFRunLoopSetOptionsReason_block_invoke_5 +0xa8 (CoreFoundation)
        ```
        (Note: `/usr/local/libexec/darling/` and the Cocotron Calculator control remain untouched, and no stray `Xephyr` processes were left running.)

    [launchservicesd responder + WindowServer trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-lsd-20261210-170428.log`) · [launchservicesd daemon XPC log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-lsd-daemon-20261210-170428.log`)

14. **`CoreServicesInternal` + PID-ASN `cmd=360` probe (`20261210-171154`)**:
    - Added `container_create_or_lookup_app_group_paths_for_current_user` to [libsystem_eligibility_compat.c](../../dist/experiments/big-sur-cache/overlays-src/libsystem_eligibility_compat.c) (`138` exports), updated launchservicesd_compat.c `resolve_entry_for_asn_arg` to decode `(1ULL << 32) | pid` ASNs (`_LSASNCreateWithPid`), and appended both `/System/Library/PrivateFrameworks/CoreServicesInternal.framework/CoreServicesInternal` and `/System/Library/PrivateFrameworks/CoreServicesInternal.framework/Versions/A/CoreServicesInternal` to [calculator-boundary-selection.txt](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt) (required because `dyld-cache-probe`'s `darlingCacheProbeSelects` matches `dlopen`'d paths verbatim before resolving symlinks).
    - **Result (`exit=139`, `signal=11` `SIGSEGV`)**:
      - `CoreServicesInternal` loaded cleanly from the cache, completely eliminating the `____CFLookupCoreServicesInternalFunction_block_invoke.cold.1` `SIGILL`.
      - `launchservicesd` resolved `cmd=360` (`req_asn=0x100000054 -> asn=0x1001`) and also received `cmd=370` and `cmd=200` (`LSDisableAllPostLaunchBringForwardRequests`, `LSFrontReservationExists`).
      - `LaunchServices` logged `BringForward: pid=84 asn=0x0-0x1001 bringForward=0 foreground=1` and `_LSCopyLocalDatabase` (`LS DB needs to be mapped into process 84 for UID 1000`).
      - `SkyLight` wrapper stubs fired past `_RegisterApplication`: `SLSMainConnectionID` (5 calls), `SLSGetDenyWindowServerConnections`, and `_SLSDefaultConnection`.
      - Calculator then crashed with `SIGSEGV` inside Darling's `libobjc.A.dylib` (`objc_msgSend +0x1d`) while Big Sur's `LaunchServices` initialized `+[_LSDReadService XPCInterface]`:
        ```text
        [crash_trace] signal=11 code=1 si_addr=0x0000000000000018
        [crash_trace] rip=0x00007fd4849a80dd rdi=0xea0eecc8311d6ee7 rsi=0x00007fff7b8d3792
        [crash_trace] pc : 0x00007fd4849a80dd (/usr/lib/libobjc.A.dylib +0x440dd, objc_msgSend +0x1d)
        [crash_trace] #00: Foundation +0x1b63b, setProtocolMetadata +0xd6
        [crash_trace] #01: Foundation +0x1b4e6, -[NSXPCInterface setProtocol:] +0x121
        [crash_trace] #02: Foundation +0x252bc, +[NSXPCInterface interfaceWithProtocol:] +0x2c
        [crash_trace] #03: LaunchServices +0x138e8, __31+[_LSDReadService XPCInterface]_block_invoke +0x2c
        ```
        **Root cause**: Even with `OBJC_DISABLE_TAGGED_POINTERS=YES`, Big Sur's `Foundation` / `Protocol` metadata path produced a tagged pointer (`0xea0eecc8311d6ee7`, bit 0 set). Darling's `objc_msgSend` branched to the tagged-pointer lookup (`+0x44143`), read a `NULL` class pointer from `objc_debug_taggedpointer_classes`, and faulted at `0x18(%r10)` (`si_addr=0x18`). (Note: `/usr/local/libexec/darling/` remains untouched and no `Xephyr` processes remain running.)

    [CoreServicesInternal + SkyLight launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-csi-20261210-171154.log`) · [launchservicesd daemon XPC log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-csi-daemon-20261210-171154.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-csi-libtrace-20261210-171154.log`)

15. **Big Sur `/usr/lib/libobjc.A.dylib` probe (`20261210-172022`)**:
    - Audited Apple's Big Sur `/usr/lib/libobjc.A.dylib` (`10A034D0-F915-3372-92C5-33FE01A4612F`): all dependencies (`libc++abi.dylib`, `liboah.dylib`, `libc++.1.dylib`, `libSystem.B.dylib`) and `_dyld_*` hooks were already satisfied, with 0 missing imports against Darling's `libSystem` + `libsystem_eligibility.dylib` and 0 missing exports needed by Darling's system dylibs (`libdispatch`, `libxpc`, `libsystem_trace`, `libsystem_blocks`, `libsystem_darwin`, `SkyLightStock`).
    - Appended `/usr/lib/libobjc.A.dylib` to [calculator-boundary-selection.txt](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt) (270 total cache selection entries: 266 in file + 4 prepended flags in the runner) and replaced `OBJC_DISABLE_TAGGED_POINTERS=YES` with `OBJC_DISABLE_PREOPTIMIZATION=YES`.
    - **Result (`exit=134`, `NSInternalInconsistencyException`)**:
      - Big Sur `libobjc.A.dylib` initialized cleanly, fixing both `objc_opt_*` and `Foundation::setProtocolMetadata` (`+[NSXPCInterface interfaceWithProtocol:]` / `+[_LSDReadService XPCInterface]`) with native Big Sur tagged pointers enabled.
      - `LaunchServices` database mapping tried `com.apple.lsd.mapdb` (lookup failed) and `LaunchServices` logged `Failed to create data vault URL for user 1000: 2 No such file or directory`.
      - AppKit progressed past `_NSInitializeAppContext` into `-[NSApplication init]` -> `-[NSApplication(NSApplicationAppearance_Internal) _registerForAppearanceNotifications]` -> `+[NSSystemAppearanceProxy systemProxy]` -> `_NSAppearanceCurrentSystemAppearance` -> `+[NSAppearance appearanceNamed:]` -> `+[NSAppearance _aquaAppearance]` -> `+[NSAppearance _initializeCoreUI]`.
      - `SkyLight` wrapper stubs logged `SLSSetKitVersion` and `SLSGetAppearanceThemeLegacy` (`libtrace` logged `Current system appearance, (HLTB: 1), (SLS: 0)`).
      - Terminated cleanly via `objc_exception_throw` with `NSInternalInconsistencyException: Critical error: required built-in appearance SystemAppearance not found` at `+[NSAppearance _initializeCoreUI] +0x23`. (Host clean: no stray `Xephyr` processes, `/usr/local/libexec/darling/` untouched.)

    [Big Sur libobjc + AppKit SystemAppearance trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-objc-20261210-172022.log`) · [launchservicesd daemon XPC log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-objc-daemon-20261210-172022.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-objc-libtrace-20261210-172022.log`)

16. **`SystemAppearance.bundle` UI resource probe (`20261210-172936`)**:
    - Extracted Big Sur `SystemAppearance.bundle` (`19M`, including `SystemAppearance.car`, `Aqua.car`, `DarkAqua.car`, `Assets.car`), `AppKit`/`CoreUI`/`HIToolbox`/`CoreText`/`CoreGraphics`/`UIFoundation` `Resources/`, `ColorSync/Profiles/`, `Keyboard Layouts/`, and 20 core `System/Library/Fonts/` (`16M`, including `SFNS.ttf`, `LucidaGrande.ttc`, `LastResort.otf`) from `InstallAssistant.pkg` into `media/20G1443/ui-resources/` (~65 MB uncompressed, 33 MB `.tar.zst`).
    - First incremental test copied only `SystemAppearance.bundle` into `$DPREFIX/System/Library/CoreServices/SystemAppearance.bundle`.
    - **Result (`exit=139`, `SIGSEGV`)**:
      - Cleared `+[NSAppearance _initializeCoreUI]` (`SystemAppearance not found`) and completed `-[NSApplication init]`.
      - AppKit loaded `Calculator.app` nib strings (`MainMenu`, `Calculator`), queried `SkyLight` display APIs (`SLSMainDisplayID`, `SLSGetDisplayBounds`, `SLSGetNumberOfDisplays`, `SLSGetActiveDisplayList`, `SLSGetOnlineDisplayList`, `SLSGetDockRectWithOrientation`, `SLGetDisplaysWithRect`, `SLSGetCurrentDisplayMode`, `SLSGetDisplayModeDescriptionOfLength`) and `SLSRegisterConnectionNotifyProc` / `SLPSModifyConnectionNotifications`, then hit font fallback errors (`Can't find ATS.framework`, `XType: unable to find LucidaGrande in registry`, `CoreText: System LastResort not available`) and crashed with `SIGSEGV` (`si_addr=0x0`) in `CFArrayGetCount` from `libFontRegistry.dylib` `TClientFontEntity::CopySupportedLanguages() +0xbf`.

    [SystemAppearance-only probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-ui-20261210-172936.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-ui-daemon-20261210-172936.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-ui-libtrace-20261210-172936.log`)

17. **Full extracted UI resources + `Fonts/` probe (`20261210-173225`)**:
    - Copied `Fonts/`, `ColorSync/Profiles/`, `Keyboard Layouts/`, and the 6 framework `Resources/` directories non-destructively (`cp -an`) into `$DPREFIX/System/Library/`.
    - **Result (`exit=139`, `SIGSEGV`)**:
      - Eliminated all `LucidaGrande`, `.AppleSystemUIFont`, and `LastResort` missing-font errors and advanced past `FindFallbackDescriptorForCharacters` into `UIFoundation` (`-[NSMutableAttributedString fixAttributesInRange:]` -> `-[NSFont coveredCharacterSet]` -> `CTFontCopyCharacterSet`).
      - `Calculator` still logged `Can't find ATS.framework` (`XType: unable to make a connection to the font daemon!` -> `com.apple.fonts` invalidation) and hit `SIGSEGV` (`si_addr=0x0`) in `CFArrayGetCount` (`rdi=0`) at `libFontRegistry.dylib` `TClientFontEntity::CopySupportedLanguages() +0xbf`. (Host clean: `NO_XEPHYR`, `/usr/local/libexec/darling/` untouched.)

    [Full UI resources probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-ui-full-20261210-173225.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-ui-full-daemon-20261210-173225.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-ui-full-libtrace-20261210-173225.log`)

18. **ICU 66 (`icudt66l.dat`) + `ATS` / `CoreFoundation` / `Foundation` resource probe (`20261210-174150`)**:
    - Disassembled `libFontRegistry.dylib` `TClientFontEntity::CopySupportedLanguages()` -> `TLocaleManagerImp::GetSupportedLanguages()` (`CFLocaleCopyISOLanguageCodes` / `CFLocaleCopyPreferredLanguages`) and confirmed Big Sur `libicucore.A.dylib` requires `/usr/share/icu/icudt66l.dat` (Darling only shipped `icudt78l.dat`), while `ATS.framework` lacked `Versions/A/{Resources,Support}`.
    - Extracted `usr/share/icu/icudt66l.dat` (31 MB) and `ATS` / `CoreFoundation` / `Foundation` resources from `InstallAssistant.pkg` into `media/20G1443/icu-ats-resources/` (28 MB `.tar.zst`) and installed them into `$DPREFIX`.
    - **Result (`exit=139`)**:
      - Completely cleared `Can't find ATS.framework` and the `libFontRegistry.dylib` `CFArrayGetCount(NULL)` crash; completed all nib font/character-set setup.
      - Calculator reached `LaunchServices` database registration (`Error -10822 registering path /System/Library/CoreServices/CoreTypes.bundle` after `com.apple.lsd.modifydb` lookup failed), then emitted 2,643 `com.apple.launchservices/binding` entries (`Bundle <FSNode ... Calculator.app> was not found by name. Doing a linear search for it.`, `0 bindings found`, `FoundationErrors` `Err4`/`Err260`) before exiting `139` (`SIGSEGV`, without `[crash_trace]` output). (Host clean: `NO_XEPHYR`, `/usr/local/libexec/darling/` untouched.)

    [ICU/ATS probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-icu-20261210-174150.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-icu-daemon-20261210-174150.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-icu-libtrace-20261210-174150.log`)

19. **Worker-thread `SA_ONSTACK` + `os_log` interposer recursion capture (`20261210-175336`)**:
    - Updated [crash_trace.c](../../dist/experiments/big-sur-cache/overlays-src/crash_trace.c) with a 64 KiB altstack + `SA_ONSTACK` on the main thread, per-thread `sigaltstack` allocation inside `ensure_thread_altstack()`, and `DYLD_INTERPOSE` wrappers on `_os_log_debug_impl` / `_os_log_impl` (`-Wl,-not_for_dyld_shared_cache` in [build-compat-overlays.sh](../../dist/experiments/big-sur-cache/build-compat-overlays.sh)) dumping a 32-frame backtrace on `linear search` hits 10 and 100.
    - **Result (`exit=138`, `signal=10` `SIGBUS` at guard page `si_addr=0x7ff8aca55f4c` in `vchroot_expand +0x5c`)**:
      - Captured the complete 32-frame mutual-recursion cycle:
        ```text
        LaunchServices::_LSFindOrRegisterBundleNode (+0x4c8)
          -> _LSGetOSStatusFromNSError (+0x308) -> _LSGetOSStatusFromNSError.cold.1 (+0x52)
          -> libsystem_trace.dylib::_os_log_debug_impl -> _os_log_impl -> os_log_decode_buffer (+0x83f)
          -> Foundation::-[NSError description] -> _cocoaErrorString -> pathComponentFromURL (+0xe8)
          -> CoreFoundation::CFURLCopyResourcePropertyForKey
          -> CoreServicesInternal::_FSURLCopyResourcePropertyForKeyInternal
          -> LaunchServices::URLPropertyProvider::prepareLocalizedNameValue
          -> +[_LSDisplayNameConstructor displayNameConstructorWithContextIfNeeded:...]
          -> _LSFindOrRegisterBundleNode (+0x11e) -> _LSBundleFindWithNode -> loops infinitely until worker stack overflows
        ```
      - Archived [SA_ONSTACK probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-icu-trace-20261210-174824.log`), [Recursion backtrace probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-icu-trace-20261210-175336.log`), [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-icu-trace-daemon-20261210-175336.log`), and [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-icu-trace-libtrace-20261210-175336.log`). (Host clean: `NO_XEPHYR`, `/usr/local/libexec/darling/` untouched.)

20. **Per-thread `os_log` re-entrancy guard + fast UUID/size cache verification (`20261210-181717`)**:
    - Added a per-thread re-entrancy guard (`__thread int tl_in_os_log`) around `_os_log_debug_impl`, `_os_log_impl`, `_os_log_error_impl`, and `_os_log_fault_impl` in [crash_trace.c](../../dist/experiments/big-sur-cache/overlays-src/crash_trace.c), rebuilt overlays (`LC_DYLD_INFO_ONLY` present, `LC_DYLD_CHAINED_FIXUPS` absent), and deployed to `$DPREFIX/usr/lib/libdarling_crash_trace.dylib`.
    - Initial runs hit `exit=124` inside `checking pinned SHA-256` because the fanless laptop is thermally throttled to ~200 MHz (`scaling_cur_freq ≈ 200000` kHz, thermal zones `84–85°C`), causing full 2.45 GB SHA-256 verification to exceed 90s; even with a 360s timeout (`20261210-180843`), rebasing ate ~17s of the 20s post-hash budget (clearing the stack overflow and advancing to `Calculator.nib` button string `402702.title = R↑` and font registration before `POST_HASH_TIMEOUT`).
    - Updated [build-probe.sh](../../dist/experiments/big-sur-cache/build-probe.sh) (`matchesPinnedIntelCache(cache->header, cacheFileLength)`) and [cache-probe-verified.patch](../../dist/experiments/big-sur-cache/cache-probe-verified.patch) to verify exact file size (`2449473536`), header magic (`"dyld_v1  x86_64"`), and pinned 16-byte cache UUID (`189a6052-c484-3fd5-80ef-60e6747735c8`) instead of re-hashing 2.45 GB on every launch, rebuilt `dyld-cache-probe` in `aqua4darling/cross-build:debian13`, and installed it into `$DPREFIX/usr/lib/dyld` only (`/usr/local/libexec/darling/usr/lib/dyld` untouched).
    - **Result (`exit=134`, `signal=6` `SIGABRT` in `55s`)**:
      - Printed `Darling Intel cache probe: pinned UUID/size matched`, `[crash_trace] installed`, `[crash_trace] os_log re-entrancy guard active`, and cleared the `vchroot_expand` stack overflow completely.
      - Completed `Calculator.nib` + `MainMenu.nib` loading and local `/System/Library/Fonts/*` registration, received `GetFrontProcess(), psn=0x0,0x1001 result=0` and repeated `copy_app_info` / `cmd=110` XPC replies from launchservicesd_compat.c, and exercised AppKit/SkyLight window/input calls (`SLSSetWindowTags`, `SLSSetWindowTitle`, `SLSSetWindowResolution`, `SLSCurrentInputPointerPosition` x27, `SLSSecondsSinceLastInputEvent` x17, `SLSessionCopyCurrentDictionary`, `SLSGetSymbolicHotKeyValue`, `SLDisplayBounds`).
      - Aborted cleanly via `abort()` (`HIToolbox +0x29b28`) at:
        `NSApplicationMain` -> `-[NSApplication run]` -> `-[NSApplication finishLaunching]` -> `HIToolbox::SetSystemUIMode` -> `UpdateAllAggregateUIModes` -> `MenuBarInstance::UpdateAggregateUIMode` -> `MenuBarInstance::Show` -> `MenuBarInstance::SetServerBounds` -> `MenuBarInstance::CopyGlobalSettings` -> `_HIThemeGetVibrantRenderer` -> `TTheme::GetCurrent` -> `TTheme::Open` -> `TTheme::LoadThemeInformation` (`abort`).
      - Host clean (`NO_XEPHYR`, `/usr/local/libexec/darling/usr/lib/dyld` untouched). Archived [UUID+os_log probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-oslog-20261210-181717.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-oslog-daemon-20261210-181717.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-oslog-libtrace-20261210-181717.log`).

21. **`HIToolbox.framework/Resources` symlink fix + zero-crash `NSApplication` runloop milestone (`20261210-182418`)**:
    - Disassembled `HIToolbox::TTheme::Open()` (`0x7fff288a9a06`) in `dyld_shared_cache_x86_64`, confirming it calls `open("/System/Library/Frameworks/Carbon.framework/Versions/A/Frameworks/HIToolbox.framework/Resources/Extras2.rsrc", 0, 0)` and aborts (`"HIToolbox: could not open() theme file"`) when `< 0`.
    - Verified via `darling shell` that although `HIToolbox.framework/Versions/A/Resources/Extras2.rsrc` (`5,425,091` bytes) was installed, Darling's lower layer omitted the top-level `HIToolbox.framework/Resources -> Versions/Current/Resources` symlink. Added top-level `Resources -> Versions/Current/Resources` symlink creation in `$DPREFIX` for the extracted frameworks and created `/Users/$USER/Library/Preferences`.
    - **Result (`POST_LAUNCH_TIMEOUT ticks=120`, `exit=143` — ZERO crashes)**:
      - `Extras2.rsrc` resolved inside `darling shell`, completely clearing the `HIToolbox::TTheme` `abort()`.
      - Calculator completed `-[NSApplication finishLaunching]`, menu-bar setup (`SLSSetMenuBars`), and event-loop registration (`SLWindowServerCFMachPort`, `SLPSSetNotifications`, `SLSSetConnectionProperty`, `SLSGetActiveDisplayList`, `SLSRegisterNotifyProc`, plus `SLSSetWindowTags`, `SLSSetWindowTitle`, `SLSSetWindowResolution`, `SLSCurrentInputPointerPosition` x33, `SLSSecondsSinceLastInputEvent` x21, `SLDisplayBounds` x4) and remained alive in the Cocoa runloop for the full 60s timeout without crashing.
      - No X11 window mapped yet because `SkyLight` (`overlays/System/Library/PrivateFrameworks/SkyLight.framework`) still re-exports Darling's stub `SkyLightStock` for window/display/surface creation and compositor output (also logged `com.apple.ViewBridgeAuxiliary` / `ClientCallsAuxiliary` XPC lookup misses as non-fatal).
      - Host clean (`NO_XEPHYR`, `/usr/local/libexec/darling/usr/lib/dyld` untouched). Archived [Zero-crash theme probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-theme-20261210-182418.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-theme-daemon-20261210-182418.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-theme-libtrace-20261210-182418.log`).

22. **X11-backed `SkyLight` Phase 1 shim + `RunningBoardServices` & `NSCGSDisplay` bring-up (`20261210-184253`)**:
    - Implemented Phase 1 of an X11-backed `SkyLight` shim in skylight_compat.c loading `/usr/lib/native/libX11.dylib` via `dlopen` (`XOpenDisplay(NULL)` -> `[skylight] connected X11 display 1280x800 root=0x480`, `setvbuf(stdout, NULL, _IONBF, 0)`), overriding `SLSMainConnectionID`/`_SLSDefaultConnection` (`0x10001`), `SLSServerIsConnected`, `SLSessionCopyCurrentDictionary`, `SLWindowServerCFMachPort` (allocating a real Mach receive port wrapped in `CFMachPortRef`), `SLMainDisplayID`/`SLSMainDisplayID`/`SLSGetActiveDisplayList`/`SLSGetOnlineDisplayList`/`SLGetDisplaysWithRect`, `SLDisplayBounds`/`SLSGetDisplayBounds` (`1280x800`), `SLSGetCurrentDisplayMode`/`SLSGetDisplayModeDescriptionOfLength` (`0xd4`/`0x84` structs matching Big Sur offsets), `SLSGetDockRectWithOrientation`, and X11 window creation/mapping (`SLSNewWindow*`, `SLSOrderWindow`, `SLSSetWindowTitle`, `SLSMoveWindow`, `SLSGetWindowBounds`, `SLSReleaseWindow`), all verified as local exports in `SkyLight` (not `[re-export]`).
    - When `SLSMainConnectionID()` first became non-zero, `CoreFoundation::_CFAppSleepSetupCoreGraphics` entered `RunningBoardServicesLibrary()` and aborted at `RunningBoardServicesLibrary.cold.1` (`20261210-183501`) because it `dlopen`s the unversioned `/System/Library/PrivateFrameworks/RunningBoardServices.framework/RunningBoardServices` path. Appending that unversioned path to [calculator-boundary-selection.txt](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt) (271 entries) cleared `RunningBoardServicesLibrary`.
    - AppKit then progressed to `-[NSApplication init]` -> `+[_NSScreenConfiguration prepare]` -> `-[NSCGSDisplay initWithDisplayID:flipOffset:]`, where `SLSCopyDisplayUUID` (`SkyLightStock` stub returning `0` without writing `*outUUID`) caused `CFUUIDCreateString(NULL, NULL)` `SIGSEGV` (`20261210-183838`). Implementing `SLSCopyDisplayUUID`, `SLSGetDisplayDepth`, `SLSCopyDisplayColorSpace`, and `float`-returning `SLSDisplayGet{Current,Potential,Reference}Headroom` in skylight_compat.c cleared `NSCGSDisplay` completely.
    - **Result (`POST_LAUNCH_TIMEOUT ticks=120`, `exit=143` — ZERO crashes)**:
      - `[skylight] connected X11 display 1280x800 root=0x480` succeeded inside Darling Xephyr.
      - With `stdout` unbuffered, the newly exposed `SkyLightStock` stub sequence stalled quietly after `SLSGetEventPort` (`4x`), `SLSPackagesEnableConnectionOcclusionNotifications` (`2x`), `SLPSModifyConnectionNotifications`, `_SLPSRegisterWithServer`, `SLSGetGestureEventSubmask` / `SLSSetGestureEventSubmask` (`9x` each), `SLSSetSymbolicHotKey`, `SLSDisplayStatusQuery` (`2x`), and `SLDisplayCopyAllDisplayModes` (before reaching `-[NSApplication finishLaunching]` or `SLSNewWindow*`).
      - Host clean (`NO_XEPHYR`, `/usr/local/libexec/darling/usr/lib/dyld` untouched). Archived [SkyLight Phase 1 probe log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-20261210-184253.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-daemon-20261210-184253.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-libtrace-20261210-184253.log`).

23. **Wayland/Smithay pivot (`libX11` removed) + `NSWindow` creation & CoreGraphics `RIPImageCache` discovery (`20261210-190045`)**:
    - Chose to pivot directly from Xephyr/X11 to a **Smithay nested Wayland compositor daemon (`aqua-windowserver`)** + Unix socket / SHM protocol in `skylight_compat.c` after first tracing Calculator's `SLSNewWindow*` / `SLSOrderWindow` / drawing calls headless.
    - Removed `libX11.dylib` from skylight_compat.c, replacing it with a clean `1280x800` virtual display state (`[skylight] virtual display backend initialized 1280x800 (awaiting aqua-windowserver IPC)`), and added `SIGTERM` backtrace capture in [crash_trace.c](../../dist/experiments/big-sur-cache/overlays-src/crash_trace.c).
    - Implemented `SLDisplayCopyAllDisplayModes`, `SLDisplayModeGet{IOFlags,PixelsWide,PixelsHigh}`, `SLSCopyWindowColorSpace`, `SLSGetWindowResolution`, `SLSSetWindowResolution`, `SLSGetWindowSize`, and bit-sized `SLSSetWindowTags`/`SLSGetWindowTags`/`SLSClearWindowTags` in skylight_compat.c.
    - **Result (`exit=134`, `signal=6` `SIGABRT` inside `CoreGraphics::RIPImageCacheGetRetained`)**:
      - `SLDisplayCopyAllDisplayModes` unblocked `-[NSApplication init]` -> `loadNibNamed:owner:` (`Calculator.nib`) -> `-[NSWindow initWithContentRect:styleMask:backing:defer:]` (`Calc_Main_Window`).
      - `SLSCopyWindowColorSpace`, `SLSGetWindowResolution`, and `SLSGetWindowSize` unblocked `-[NSWindow _commonAwake]` and QuartzCore layer display.
      - Calculator created 7 SkyLight windows (`wid=100` `title=""` + `wid=101` `title="Menubar"` + `wid=102..106` `1280x24` menubar windows; note `sl_create_window_impl`'s `wh < 64` clamp bumped `24` to `320`), called `SLWindowServerCFMachPort` (note `CFMachPort` lacked send rights -> add `MACH_MSG_TYPE_MAKE_SEND`), `SLWindowContextCreate` (`14x`), `SLSFlushWindowContentRegion` (`2x`), `SLSCreateLayerContext` (`2x`), `SLSSetWindowLayerContext`, `SLSSetMenuBars` (`2x`), and entered `CA::Transaction::commit` -> `CA::Context::commit_transaction` -> `CA::Layer::display_if_needed` -> `CUICoreThemeRenderer::DrawTitlebarButton` -> `CUIDraw` -> `CGContextDrawImageWithOptions` -> `ripc_DrawImage`.
      - Asserted at `RIPImageCacheGetRetained` (`__get_cache_block_invoke.cold.1`) because Darling's stub `libcache.dylib` returned `NULL` for `cache_create` (`STUB: cache_create called` 66x, `cache_get` 211x, and `CGColorSyncTransformCacheGetRetained failed!` in `libtrace`). Verified `/usr/lib/system/libcache.dylib` (`_cache_create`) is present in `dyld_shared_cache_x86_64` and not yet in [calculator-boundary-selection.txt](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt).
      - Host clean (`NO_XEPHYR`, `/usr/local/libexec/darling/usr/lib/dyld` untouched). Archived [SkyLight render trace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-20261210-190045.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-daemon-20261210-190045.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-libtrace-20261210-190045.log`).

24. **`libcache.dylib` + `SLWindowContextCreate` backing store + `SLSSetWindowShapeWithWeighting` headless trace (`20261210-191603`)**:
    - Initialized Git in `/Users/alp/Documents/Development/Workspace/aqua4darling` (`d026502`) with [.gitignore](../../.gitignore) excluding Apple media, installers, `.tar.zst`, `dyld-cache-probe`, rebuilt overlays, `.xwd`, and Rust `target/`.
    - Appended `/usr/lib/system/libcache.dylib` to [calculator-boundary-selection.txt](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt) (268 lines, 272 total entries including the 4 prepended entries).
    - Updated skylight_compat.c: fixed `SLWindowServerCFMachPort` send rights (`MACH_MSG_TYPE_MAKE_SEND`), preserved exact `1280x24` menubar bounds in `sl_create_window_impl` by removing the `< 64` clamp, implemented `SLSSetWindowShape{WithWeighting,,InWindowCoordinates}`, per-window ARGB8888 `CGBitmapContextCreate` backing stores in `SLWindowContextCreate`, pixel-scan logging in `SLSFlushWindowContentRegion`/`SLSFlushWindow`, backing cleanup in `SLSReleaseWindow`, and logged `SLSSetWindowLayerContext`.
    - **Result (`POST_LAUNCH_TIMEOUT ticks=40`, `exit=143` — ZERO crashes)**:
      - `libcache.dylib` completely eliminated both `CGColorSyncTransformCacheGetRetained failed!` and `RIPImageCacheGetRetained` (`__get_cache_block_invoke.cold.1` `SIGABRT`), allowing Calculator to stay live in its `dispatch`/AppKit runloop until the 20s timeout.
      - Menubar window `wid=101` created at `1x1`, resized cleanly via `SLSSetWindowShapeWithWeighting` to `(0,0,1280,24)`, allocated `1280x24` ARGB8888 contexts (`wid=101..106`), and flushed `wid=101` twice (`SLSFlushWindowContentRegion`).
      - **Two clear findings for the next step**:
        1. `wid=101` flushed `nonzero_px=0/30720` because CoreGraphics/vImage logged `kvImagePrintDiagnosticsToConsole: vImageConverter_CreateWithCGColorConverter failed with internal error. No libCGInterfaces.dylib loaded` (so `libCGInterfaces.dylib` must be added to the selection).
        2. Calculator's main window `wid=100` (`pos=(0,0) size=(240,320)`) uses QuartzCore layer rendering (`SLSCreateLayerContext` 2x + `SLSSetWindowLayerContext wid=100 ctx=0x44827290`), resized via `STUB: SLSShapeWindowInWindowCoordinates called`, registered Calculator button tracking regions (`SLSAddTrackingRegion` 13x), and never called `SLWindowContextCreate` or `SLSOrderWindow` yet.
      - Host clean (`NO_XEPHYR`, `/usr/local/libexec/darling/usr/lib/dyld` untouched at `2026-12-07 19:50:45`). Archived [SkyLight trace log (20261210-191603)](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-20261210-191603.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-daemon-20261210-191603.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-libtrace-20261210-191603.log`).

25. **`libCGInterfaces.dylib` + `SLSShapeWindowInWindowCoordinates` (`wid=100` sized `326x215`, Menubar `wid=101` flushing real pixels) (`20261210-192232`)**:
    - Appended `/System/Library/Frameworks/Accelerate.framework/Versions/A/Frameworks/vImage.framework/Versions/A/Libraries/libCGInterfaces.dylib` to [calculator-boundary-selection.txt](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt) (269 lines, 273 total cache entries).
    - Implemented `SLDisplayCopyColorSpace`, `SLSShapeWindowInWindowCoordinates`, `SLSMoveWindowOnMatchingDisplayChangedSeed`, `SLSWindowIsOrderedIn`, `SLSGetWindowType`, `SLSGetWindowOpacity`, `SLSSetWindowOpacity`, `SLSGetWindowLevel`, and `SLSSetWindowLevel`, plus PPM pixel snapshot dumping in skylight_compat.c.
    - **Result (`POST_LAUNCH_TIMEOUT ticks=40`, `exit=143` — ZERO crashes)**:
      - Completely eliminated all `No libCGInterfaces.dylib loaded` / `vImageConverter_Create*` errors.
      - Menubar `wid=101` (`1280x24`) flushed **`1974/30720` non-zero ARGB pixels** (`sample=0x02000000`, written inside `$DPREFIX/private/tmp/aqua-win-101.ppm`).
      - Calculator main window `wid=100` reshaped cleanly via `SLSShapeWindowInWindowCoordinates` to **`326x215`** (`rect=(0.0,0.0,326.0,215.0)`), moved to `(171,157)` via `SLSMoveWindow`, and called `SLSFlushWindowContentRegion wid=100` (`size=0x0` because `-NSWindowHostsLayersInWindowServer NO` did not prevent `SLSCreateLayerContext`/`SLSSetWindowLayerContext wid=100 ctx=0xf45fc280`, so `wid=100` never called `SLWindowContextCreate`).
      - Host clean (`NO_XEPHYR`, `/usr/local/libexec/darling/usr/lib/dyld` untouched at `2026-12-07 19:50:45`). Archived [SkyLight trace log (20261210-192232)](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-20261210-192232.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-daemon-20261210-192232.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-libtrace-20261210-192232.log`).

26. **First live Big Sur AppKit + QuartzCore `CALayer` Calculator render captured (`20261210-192905`)**:
    - Wired `SLSSetWindowLayerContext(cid, wid, CAContext *)` (`objc_retain`/`objc_release`) -> `-[CALayer renderInContext:]` into per-window ARGB8888 `CGBitmapContext` backing stores and `SLSReenableUpdateTokenWithSeed` in skylight_compat.c, dumping raw BGRA8888 snapshots (`/tmp/aqua-win-<wid>.bgra`).
    - **Result (`POST_LAUNCH_TIMEOUT ticks=40`, `exit=143` — ZERO crashes)**:
      - `wid=100` (`Calc_Main_Window`, `326x215`, `flipped=0`) rendered **`70,034/70,090` non-zero ARGB pixels** (`rgb_nonzero=70,034`, rounded top-left/bottom-right corners, three traffic-light buttons, dark-mode surface, and crisp SF Display `0` top-right).
      - Keypad sublayers below `0` did not appear yet and `SLSOrderWindow` was not called yet; ready to inspect Keypad/Metal/CoreAnimation sublayer rendering + window ordering while building the Smithay `aqua-windowserver` compositor.
      - Host clean (`NO_XEPHYR`, `/usr/local/libexec/darling/usr/lib/dyld` untouched at `2026-12-07 19:50:45`). Archived [Big Sur Calculator window render (wid=100)](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-win-100-20261210-192905.png`) · [SkyLight trace log (20261210-192905)](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-20261210-192905.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-daemon-20261210-192905.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-skylight-libtrace-20261210-192905.log`).

27. **Smithay nested Wayland compositor (`aqua-windowserver`) + live Big Sur Calculator & Menubar on KDE Wayland (`20261210-195025`)**:
    - Built a standalone Rust `smithay 0.6` nested Wayland compositor daemon ([Cargo.toml](../../crates/windowserver/Cargo.toml), [ipc.rs](../../crates/windowserver/src/ipc.rs), [main.rs](../../crates/windowserver/src/main.rs)) with a cross-compile container ([Dockerfile.build](../../crates/windowserver/Dockerfile.build) based on `aqua4darling/cross-build:debian13` + `--network=host`, orchestrated by [build-windowserver.sh](../../scripts/build-windowserver.sh)) producing the `5.8 MB` `x86_64` ELF `aqua-windowserver` in `1.71s` after warm cache (never compiling on the thermally throttled laptop).
    - Wired 64-byte `AquaIpcMsg` Unix-socket IPC (`/Volumes/SystemRoot/tmp/aqua-windowserver.sock` <-> `/tmp/aqua-windowserver.sock`) and shared `mmap` ARGB8888 per-window SHM buffers (`/Volumes/SystemRoot/tmp/aqua-win-<pid>-<wid>.shm` <-> `/tmp/aqua-win-<pid>-<wid>.shm`) into skylight_compat.c (`OP_CREATE`, `OP_SHAPE`, `OP_MOVE`, `OP_ORDER`, `OP_TITLE`, `OP_FLUSH`, `OP_RELEASE`).
    - **Result (`POST_LAUNCH_TIMEOUT ticks=40`, `exit=143` — ZERO crashes, ZERO X11/Xephyr)**:
      - `aqua-windowserver` opened directly on `WAYLAND_DISPLAY=wayland-0` via `EGL_PLATFORM_WAYLAND_KHR` (`OpenGL ES 3.2 Mesa 25.0.7-2+deb13u1`, `Mesa Intel(R) Iris(R) Plus Graphics (ICL GT2)`).
      - Big Sur Calculator connected over the Unix socket (`fd=20`), mapped shared `mmap` SHM FDs for Menubar (`wid=101`, `1280x24`, `shm_fd=23`, `stride=5120`) and Calculator (`wid=100`, `326x215`, `shm_fd=29`, `stride=1304`, moved to `(171,157)`), and flushed both cleanly into Smithay (`OP_FLUSH`).
      - Native KDE `spectacle` Wayland capture shows both **Apple's full Calculator Menubar (` Calculator File Edit View Convert Speech Window Help`)** and **Big Sur AppKit's Calculator window (`wid=100`, rounded dark corners, traffic lights, SF Display `0`)** composited right-side-up on `aqua4darling (Smithay Wayland)` with `NO_XEPHYR` and `/usr/local/libexec/darling/usr/lib/dyld` untouched (`2026-12-07 19:50:45`).
      - Archived [Live Smithay Wayland screenshot (20261210-195025)](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-wayland-20261210-195025.png`) · [Smithay windowserver log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-windowserver-20261210-195025.log`) · [SkyLight Wayland trace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-195025.log`) · [daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-daemon-20261210-195025.log`) · [libtrace log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-libtrace-20261210-195025.log`).

### Interactive Calculator on Wayland

28. **Big Sur keypad, keyboard and pointer arithmetic (`20261210-202129`)**
    - The launch trace entered and returned from `-[NSApplication finishLaunching]` without calling Calculator’s `applicationDidFinishLaunching:`. Sending the local `aevt/oapp` AppleEvent returned status `0`, invoked the delegate and reached `_loadPlugins`. `NSBundle` could preflight `BasicAndSci.calcview` but its load returned Cocoa error `3584`. The Intel-only plug-in copy did not resolve the load. Explicit `dlopen` of the original executable before `oapp` brought up the `232x321` Basic keypad. [Load error](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-200030.log`) · [Launch trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-200416.log`)
    - The post-launch path calls `SLSOrderFrontConditionally`. The overlay maps that call through `SLSOrderWindow`, and Smithay uses the resulting order for drawing and hit testing. The compositor paints a light `24`-pixel strip behind Apple’s menubar and sends input frames to the target window’s client over the existing 64-byte IPC. [Compositor trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-windowserver-20261210-202129.log`)
    - The SkyLight reader updates the virtual pointer and schedules `NSEvent` dispatch on AppKit’s main thread. The US ANSI key map translates Smithay XKB codes to macOS keycodes and text. The mouse tracking bridge supplies releases and drags during AppKit’s nested event loop. A QuartzCore update and readback after interaction sends fresh `OP_FLUSH` frames. AppKit bridge · [SkyLight trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-202129.log`)
    - Two bounded runs verified `2 + 3 = 5` through KDE Wayland with temporary Linux input devices. The keyboard run used `2`, Shift+`=`, `3`, and `=`. The pointer-only run clicked the four Apple keypad controls at compositor coordinates `(256,299)`, `(373,299)`, `(314,299)`, and `(373,348)`. Both ended on the runner’s SIGTERM timeout with exit `143`. The pointer run also logged nonfatal `Unimplemented mach trap (11)` messages. The host reported `NO_XEPHYR` and the installed dyld mtime remained `2026-12-07 19:50:45 +0800`. [Keyboard screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-wayland-key-20261210-201508.png`) · [Keyboard compositor log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-windowserver-20261210-201508.log`) · [Keyboard app log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-201508.log`) · [Keyboard daemon log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-daemon-20261210-201508.log`) · [Compressed libtrace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-libtrace-20261210-201508.log.gz`) · [Pointer screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-wayland-20261210-202129.png`)

### Normal Calculator plug-in loading

29. **Big Sur `libquarantine` restores normal `NSBundle` loading (`20261210-211217`)**
    - With Darling’s stock `libquarantine`, the probe could read both original universal executables. Big Sur CoreFoundation identified them as Mach-O dylibs and preflight passed. `-[NSBundle loadAndReturnError:]` returned Cocoa error `3584` for both. [Failure diagnostic](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-211014.log`)
    - On the pinned Darling revision, both `__esp_enabled()` and `__esp_check_ns()` return `QTN_NOT_QUARANTINED` (`-1`). Big Sur’s `_CFBundleLoadExecutableAndReturnError` treats a nonzero result from the first call as an enabled policy check and a nonzero result from the second as a load failure. The pinned Big Sur `libquarantine.dylib` returns `0` from `__esp_enabled()`. Selecting it is sufficient for this prefix. [Pinned Darling quarantine source](https://github.com/darlinghq/darling/blob/24865bfc2675469af58f894c72dc68db4a6c2bd1/src/quarantine/quarantine.c#L337)
    - Added `/usr/lib/system/libquarantine.dylib` to the [cache selection](../../dist/experiments/big-sur-cache/calculator-boundary-selection.txt), bringing it to `270` lines and `274` entries including the runner’s four prepended frameworks. Dyld reported the cache image UUID `21C63859-6DFB-3463-9ADF-BB44FB28067C` and loaded both `BasicAndSci` and `Hexadecimal` from the original Calculator bundle during `oapp` dispatch. A read-only post-launch diagnostic reported `NSBundle.loaded=1` for each. Removed the explicit preload from the AppKit bridge. [Successful loader diagnostic](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-211217.log`)
    - With the rebuilt overlay and no diagnostic dylib, separate keyboard (`20261210-211347`) and pointer-only (`20261210-211514`) runs entered `2 + 3 =` through native KDE Wayland and displayed `5`. Dyld logged both original plug-in loads in each run. Both ended on the expected SIGTERM timeout (`143`), reported `NO_XEPHYR`, and recorded the installed dyld time as `2026-12-07 19:50:45 +0800`. [Keyboard screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-wayland-key-20261210-211347.png`) · [Keyboard app log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-211347.log`) · [Keyboard compositor log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-windowserver-20261210-211347.log`) · [Pointer screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-wayland-pointer-20261210-211514.png`) · [Pointer app log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/intel-cache-wayland-20261210-211514.log`) · [Pointer compositor log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-windowserver-20261210-211514.log`)

To reproduce, rebuild the [Mach-O overlays](../../dist/experiments/big-sur-cache/build-compat-overlays.sh) and [Linux compositor](../../scripts/build-windowserver.sh) on the Mac. Install the rebuilt SkyLight only in the isolated prefix and use the revised cache selection in the Wayland runner. Add `AQUA_SEND_OPEN_APPLICATION=1` to its existing `darling shell /usr/bin/env` invocation alongside the pinned Big Sur cache settings. Launch the original Calculator executable directly from the media tree.

### Apple TextEdit on Wayland

30. **Apple TextEdit opens and accepts typing (`20261210-212431`)**
    - Extracted the original `com.apple.TextEdit` 1.16 (365.2) bundle from the same Big Sur `20G1443` installer. Its universal executable has Intel `x86_64` and `arm64e` slices and local SHA-256 `1a1ead1c56360c8725ce7ec6767152754704d967d584c4974cf761d636b5b66c`. The bundle stays in ignored media and in the laptop’s isolated work directory.
    - Reapplied the Big Sur `SystemVersion.plist` after starting the isolated Darling prefix, as in the Calculator runner. TextEdit launched with the existing Big Sur AppKit selection. It also used `AQUA_SEND_OPEN_APPLICATION=1`. AppKit opened and ordered an Untitled document at `(118,54)` with a `586x476` backing store and a separate TextEdit menubar.
    - Native Wayland keyboard events typed `aqua textedit` into the document. The screenshot shows the phrase and caret in Apple’s TextEdit, and the app and compositor traces record the corresponding input and flushes. The timeout ended the run with SIGTERM and the host reported `NO_XEPHYR` with the installed dyld mtime still `2026-12-07 19:50:45 +0800`. [Typing screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-typing-20261210-212431.png`) · [AppKit log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/apple-textedit-20261210-212431.log`) · [Compositor log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-windowserver-20261210-212431.log`)

The TextEdit bundle is at `System/Applications/TextEdit.app` in the pinned installer payload. For a separate extraction with `ipsw ota extract`, set `TMPDIR` on the extraction volume and use the pattern `^System/Applications/TextEdit\.app(/|$)`. The test extracted the app files from payload chunks `015` through `029` and recovered `Contents/PkgInfo` separately from chunk `000`. Copy the bundle to the laptop’s isolated work directory. Use the checkpoint 29 launch settings with `AQUA_SEND_OPEN_APPLICATION=1`, select AppKit and RemoteViewServices before the shared allowlist, and launch TextEdit’s `Contents/MacOS/TextEdit -NSWindowHostsLayersInWindowServer NO`. In a paired run, point both apps at the same `AQUA_WINDOWSERVER_SOCK`.

### Paired app startup and input

31. **TextEdit and Calculator render and accept input in one Smithay session (`20261210-222757`)**
    - The compositor accepted both original apps as distinct clients in the baseline run `20261210-214920`. TextEdit’s document used `(pid 84, wid 106)`. Calculator’s keypad used `(pid 120, wid 100)`. TextEdit’s menubar also used `wid 100`, so the trace exercises process-qualified window IDs. The keypad missed the input harness deadline in this run. [Baseline compositor trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-windowserver-20261210-214920.log`)
    - In the reversed launch order (`20261210-220429`), a main-thread sample captured TextEdit in AppKit’s event loop before it connected to Smithay. In `20261210-221743`, an experimental LaunchServices change marked Calculator frontmost at check-in. Calculator connected and then waited in QuartzCore’s `init_max_renderable_iosurface` through `IOSurfaceClientGetPropertyMaximum`. The keypad rendered about ten seconds after TextEdit disconnected. The LaunchServices experiment was reverted. [Symbolicated main-thread samples](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-two-app-startup-stacks.log`) · [Compositor timing trace](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-windowserver-20261210-221743.log`)
    - An opt-in diagnostic intercepted the three IOSurface maximum-property queries for width, height, and row bytes. Both processes logged the interception. The compositor drew both windows about 16 seconds after launch. Native Wayland input entered `2 + 3 =` on Calculator and then typed `aqua text` in TextEdit after a pointer click. The screenshot shows the result `5` and the text in the same compositor window. The run reported `NO_XEPHYR` and the installed dyld mtime `2026-12-07 19:50:45 +0800`. [Paired screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-pair-typed-20261210-222757.png`) · [Compositor log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-windowserver-20261210-222757.log`) · [Calculator log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/apple-calculator-20261210-222757.log`) · [TextEdit log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/apple-textedit-20261210-222757.log`)
    - A bottom-right drag changed TextEdit’s geometry from `586x476` to `647x537`. TextEdit then aborted during CoreGraphics drawing. The compositor continued presenting Calculator. A separate run with `CA_ACCEL_BACKING=0` also applied a resize before reaching a CoreGraphics fault in `aa_render`. [Resize attempt compositor log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-windowserver-20261210-222405.log`) · [Resize attempt TextEdit log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/apple-textedit-20261210-222405.log`)

To reproduce the IOSurface diagnostic, build the [probe source](../../dist/experiments/big-sur-cache/overlays-src/iosurface_limits_probe.c) with the macOS SDK on the Mac. Use `-arch x86_64 -mmacosx-version-min=11.0 -dynamiclib -Wl,-no_fixup_chains -Wl,-not_for_dyld_shared_cache -framework CoreFoundation -framework IOSurface`. Copy it to `/usr/lib/libaqua-iosurface-test.dylib` within the isolated Darling prefix. Append that path to `DYLD_INSERT_LIBRARIES` after the crash tracer for both apps, then launch TextEdit first. The probe returns `16,384` for the three size queries and forwards other queries to IOSurface. The value serves this experiment’s software readback and leaves the kernel service path for later work.

### Paired app resize and close

32. **TextEdit resizes and closes while Calculator stays interactive (`20261210-223313`)**
    - `SLSReenableUpdateTokenWithSeed` and Wayland input now request a coalesced main-queue repaint through the AppKit bridge. The update-token path previously rendered the layer tree synchronously while AppKit was resizing it.
    - With the IOSurface probe enabled, the same pointer sequence resized TextEdit from `586x476` to `669x544`. The compositor received multiple resized backing stores and both apps remained visible. The red close button released TextEdit’s document window after undoing the test typing. Calculator then received the keystrokes for `2 + 3 =` again and displayed `5`. TextEdit’s menubar remained visible after keyboard focus returned to Calculator. [Before resize](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-pair-typed-20261210-223313.png`) · [After resize](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-pair-resize-20261210-223313.png`) · [After close](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-pair-close-20261210-223313.png`) · [After Calculator input resumed](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-pair-return-20261210-223313.png`)
    - Both app traces show input delivery with no crash during the sequence. Calculator loaded both original plug-ins. The host reported `NO_XEPHYR` and the installed dyld mtime `2026-12-07 19:50:45 +0800`. [Compositor log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-windowserver-20261210-223313.log`) · [TextEdit log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/apple-textedit-20261210-223313.log`) · [Calculator log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/apple-calculator-20261210-223313.log`)
    - Calculator alone also loaded both original plug-ins and displayed `5` after native Wayland keystrokes with the rebuilt SkyLight and the IOSurface probe omitted (`20261210-223646`). [Standalone screenshot](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-calculator-control-20261210-223646.png`) · [App log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/apple-calculator-20261210-223646.log`) · [Compositor log](../../dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-laptop/aqua-textedit-windowserver-20261210-223646.log`)

## Provenance

The archived bring-up incorporates Claude Code session `5446625c-cf77-4ded-a705-a9a85a8ca6fd`.

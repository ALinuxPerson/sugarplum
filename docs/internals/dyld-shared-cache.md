# Dyld shared cache and binaries

Build: Big Sur `20G1443`, Intel `x86_64`.

## The cache

- The `x86_64` cache is one 2,449,473,536-byte file with no subcaches and about 2,000 images. Frameworks are not loose files on disk. **[binary]**
- Standalone daemons (`launchservicesd`, `lsd`, `runningboardd`) are not in it. Extract them from the installer. **[binary]**
- `ipsw dyld extract --slide` output is not loadable here: dyld rejected extracted AppKit and Calculate with `overlapping segments`. Map the cache instead. **[run]**
- The nominal shared region reaches past Linux's 47-bit user address limit. Reserving only the span the mappings occupy (`0xc2edc000` bytes at `0x7fff20000000`) works. **[run]**
- Linux places the main stack at random in the top 16 GB, so it lands inside that span in about 19% of processes. Our `mldr` patch re-executes until the region is free. **[run]**

## Picking images

- Selection matches exact install paths. Some callers ask for an unversioned path and others for the `Versions/A` path of the same framework (QuickLookUI does both), and loading both gives duplicate Objective-C classes. **[run]**
- SkyLight itself opens `/System/Library/PrivateFrameworks/login.framework/login`, the unversioned path. **[binary]** In the cache's image trie that name and the `Versions/A` one are the same image. **[binary]** With only the versioned path selected, the open gets Darling's stub from disk, and SystemAdministration then binds to it too. The stub has no `LFVolume` class, so TimeMachine.menu did not load in SystemUIServer. Dock loads the stub as well, without a visible failure. Select both names. **[run]**
- Calculator's 12 direct libraries close over about 265 cache images. Finder and Dock add more, mostly the Swift runtime under `/usr/lib/swift` for Dock. **[run]**
- Big Sur's `libobjc` must come from the cache. With Darling's, `objc_opt_*` and `objc_msgSend` crashed on Big Sur's tagged pointers. **[run]**
- `OBJC_DISABLE_PREOPTIMIZATION=YES` is needed. Disabling tagged pointers is not a fix. **[run]**
- A missing library can show up as a null call rather than a load error: CoreImage logs that `/usr/lib/libFosl_dynamic.dylib` is missing, then crashes. **[run]**
- ControlCenter's executable closes over about 50 more cache images than Finder, Dock and SystemUIServer together, led by SwiftUI (with AttributeGraph and RenderBox), UniversalAccess, PowerUI, CoreBrightness and the Calendar frameworks under EventKit. A static walk of `LC_LOAD_DYLIB` and `LC_REEXPORT_DYLIB` through the cache found them all before launch. Only images reached by a non-weak edge load, and a weak edge seen first must not hide a later hard one. **[binary]** **[run]**
- Darling's dyld binds every import of a shared-cache image at load, functions included, because cache images have no lazy pointers. One symbol missing from the chosen provider aborts the launch even if it is never called. When Darling's copy of a framework lacks a symbol, select Apple's copy from the cache. **[run]**
- Darling's `libsystem_c` exports `memcpy`, `strlen` and `bcmp` only through its export trie. `nm -gU` misses them; read exports with `dyld_info -exports`. **[run]**
- Big Sur `libSystem` has 130 or more functions that Darling's lacks (`os_channel_*`, `os_packet_*`, `os_nexus_*`, `ne_session_*`, `container_*`), imported by frameworks an ordinary app loads. Zero-returning stubs are enough to bind. **[run]**

## Binary formats

- Darling's dyld cannot load chained fixups. Build overlays so they use `LC_DYLD_INFO_ONLY`. **[run]**
- Finder, Dock and SystemUIServer have a protected Intel `__TEXT` (segment flag `SG_PROTECTED_VERSION_1`). Calculator, TextEdit and ControlCenter do not. **[binary]**
- XNU decrypts those pages in the pager, through a hook that the Don't Steal Mac OS X kext registers. Without it the first initializer runs ciphertext and faults with `SIGILL`. **[binary]** **[run]**
- Protection covers 4 KiB pages from slice offset `0x3000` up. Our loader patch is [`0002`](../../patches/darling/0002-mldr-decrypt-dsmos-protected-segments.patch); the key is never committed. **[run]**

## Framework resources

- Each extracted framework needs its `Resources -> Versions/Current/Resources` symlink. **[run]**
- AppKit aborts without the `SystemAppearance` resources CoreUI loads. **[run]**

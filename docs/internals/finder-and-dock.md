# Finder and Dock

Build: Big Sur `20G1443`, Intel `x86_64`. Both are [protected binaries](dyld-shared-cache.md#binary-formats).

## Finder

- The sidebar inserts an iCloud virtual node (`x-apple-finder:icloud`) into both Devices and Places, and resolves its icon on a background queue. **[run]**
- That icon's binding is a symlink to `/System/Volumes/Data`. If that path is a link back to `/`, LaunchServices' `LinkBinding` resolves to itself and asserts, so no folder ever opens. It must be a real directory. **[run]**
- Opening a folder calls `-[_NSProgressSubscriber startForFileURL:]`, which waits synchronously for a reply from `com.apple.ProgressReporting`. A service that is registered but never answers hangs Finder. **[run]**
- AppKit's search field needs `magnifyingglass` and `xmark.circle.fill` from CoreGlyphs and `magnifyingglass.and.chevron.down` from CoreGlyphsPrivate, and throws on nil. **[run]**
- DesktopServices crashed in `TNode::VolumeIs` when browsing a volume backed by Linux. **[run]**
- PackageKit, which Finder loads, imports `freadlink` (syscall 551), for descriptors opened with `O_SYMLINK`. **[binary]**

## Dock

- Dock aborts from its own code if `CGSCopyManagedDisplaySpaces` returns NULL. It needs a managed display with at least one user Space. See [Spaces](skylight-windows.md#spaces). **[run]** **[binary]**
- It draws through [surfaces](skylight-windows.md#layer-contexts-and-surfaces) bound to `CAContext`s. **[binary]**
- It commits Core Animation transactions without flushing its windows, so a client-side renderer must watch the run loop itself. CoreAnimation's commit observer runs at order 2,000,000. **[run]** **[binary]**
- Something in Dock keeps waking its run loop after each pass, so only publish frames that changed. **[run]**
- On Big Sur, Dock counts displays with `SLSGetPotentiallyActiveDisplayList` (count, then count + 5), asks `SLDisplayIsOnline`, vendor and model, opens a second connection (`SLSNewConnection`) and creates the desktop picture window there at `INT32_MIN + 24`, ordered in, before `LPSpringboard` and `Dock` (level 20) on its main connection. **[mac]**
- While `SLSGetPotentiallyActiveDisplayList` was a stock stub reporting no display, Dock under Darling skipped all of that and made two windows. With it and `SLDisplayIsOnline` implemented it makes the desktop picture window as on Big Sur and orders it in, but the window draws nothing yet, and the stock `SLSNewConnection` returns connection 0, so the window lives on Dock's main connection (December 20). **[run]**
- Big Sur's `SLSCopyManagedDisplaySpaces` names the display `FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF`, the same value as `SLSCopyActiveMenuBarDisplayIdentifier`; ours returns the display's UUID. **[mac]**
- The `SLSWindowQueryKey*` constants are CFStrings equal to their own names. **[binary]**
- It imports about 108 SkyLight functions directly and 184 `CGS*` functions through CoreGraphics, 59 of them for Spaces. **[binary]**
- Clicking a persistent tile launches the app through [RunningBoard](runningboard.md). **[run]**

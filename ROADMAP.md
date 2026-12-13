# aqua4darling roadmap

**Goal** — Run unmodified Intel Big Sur 11.7.11 (`20G1443`) apps and desktop shell on Debian 13 x86_64 through Darling and Apple's frameworks. A user should be able to browse a folder in Finder, launch Calculator from the Dock, switch to TextEdit and back, and use the focused app's menus in one native Wayland session.

**Stage** — Prototype, unversioned. The [release stages](#release-stages) define alpha, beta and 1.0.

**Startup status** — [Checkpoint 48](HANDOFF.md#startup-timing-on-the-debian-13-vm) passed all 22 controls without retries. **Finder** — [Checkpoint 61](HANDOFF.md#finder-registration-and-first-desktop-frame) browsed a folder and relaunched cleanly. **Display stack** — [checkpoint 65](HANDOFF.md#owned-display-stack-on-the-debian-13-vm) passed the controls and Finder on [DRM/KMS](#owned-display-stack), and checkpoint 67 logged in to the aqua4darling SDDM session. **Menus** — [checkpoint 69](HANDOFF.md#menu-commands-and-close-on-drm) verified menu actions in all three apps and focus restoration after closing TextEdit. **Dock** — [checkpoint 70](HANDOFF.md#dock-startup-on-drm) links and starts Dock, checkpoint 71's Spaces model keeps it running, and [checkpoint 72](HANDOFF.md#dock-rendering-on-drm) renders its surfaces. [Checkpoint 83](HANDOFF.md#big-sur-iconservices-on-drm) shows real Calculator and TextEdit icons in the isolated Apple experiment. **Next** — investigate duplicate tiles and stale indicators, then add a persistent Calculator tile and launch Calculator from it.

This file owns priorities and completion criteria. [HANDOFF.md](HANDOFF.md) owns the VM setup, commands and dated evidence. The [feasibility analysis](docs/analysis/ANALYSIS.md) explains the original design choices. Update the status here when a checkpoint demonstrates the corresponding result.

## Milestones

| Order | Status | What counts as done |
| --- | --- | --- |
| 1. Apple apps on Wayland | Verified on the configured VM | [Calculator](HANDOFF.md#big-sur-calculator-on-the-debian-13-vm) displays `5` after `2 + 3 =`. [TextEdit and Calculator](HANDOFF.md#native-event-port-and-launchservices-notifications-on-the-debian-13-vm) share a compositor, accept input and switch menu bars with focus. |
| 2. Reliable startup | Verified on the configured VM | Both controls pass repeatedly on the first launch. Every failed attempt leaves enough evidence to classify it. See the [acceptance test](#reliable-startup). |
| 3. Finder | [Verified on the configured VM](HANDOFF.md#finder-registration-and-first-desktop-frame) | Open a local folder, show its actual contents, select with the pointer, navigate with the keyboard, quit and repeat after relaunch. |
| 4. Owned display stack | [Verified on the configured VM](HANDOFF.md#owned-display-stack-on-the-debian-13-vm). With KDE logged in, logout returns to KDE; return to the greeter with no other session is untested | `a4d-windowserver` drives the VM's virtio-gpu through DRM/KMS and reads input through libinput on its own VT under seatd, while KDE stays logged in on tty1. It draws its own cursor and saves screenshots from its own frame. All four controls and `finder-browse` pass on this backend without KDE shortcut blocking, window maximizing or Spectacle. SDDM lists an aqua4darling session that starts the windowserver and returns to the greeter on logout. See the [plan](#owned-display-stack). |
| 5. Menus across apps | [Verified on the configured VM](HANDOFF.md#menu-commands-and-close-on-drm) | Switch among Finder, TextEdit and Calculator. Open a menu and invoke an observable action in each. Closing the focused window restores the correct owner and input target. |
| 6. Dock | [In progress](HANDOFF.md#dock-rendering-on-drm): renders on DRM with [app icons in the isolated experiment](HANDOFF.md#big-sur-iconservices-on-drm) | Apple's Dock renders, launches Calculator, then reactivates the same running instance after focus moves to Finder. Verify window stacking, keyboard focus and menu ownership together. |
| 7. Desktop session | Planned | Start Finder and Dock together from a fresh session, complete the goal above, quit and restart cleanly. Then add SystemUIServer menu extras one at a time and evaluate ControlCenter last. |

The server is [Smithay](crates/windowserver/), with a DRM/KMS backend and a nested winit backend on KDE Wayland. [Rust SkyLight](crates/skylight/) sends window updates over a Unix socket with shared-memory pixels. [launchservicesd](crates/launchservicesd/) tracks application state. Use DRM/KMS for desktop milestones to avoid interference from KDE shortcuts, window management and the host cursor. Keep nested winit for development. Apple's WindowServer, X11/Xephyr, Spaces and Mission Control are outside the first session target. Linux apps, loginwindow, the boot screen and Tahoe are [later goals](#later-goals).

## Later goals

Most of these extend the desktop session after milestone 7, and the table says when each can start. Each is possible, but they differ in cost and risk. The newer macOS releases come last, once the rest of the code has matured, with macOS 27 on ARM64 at the very end.

| Order | Goal | Start after | Cost and main risk |
| --- | --- | --- | --- |
| 8. | [Retina scaling](#8-retina-scaling) | Stage 1 now, stage 2 after 5 | Small, then medium. Every place that mixes points and pixels. |
| 9. | [Mac cursors](#9-mac-cursors) | 5, alongside Retina stage 2 | Small to medium. Tracing AppKit's cursor calls. |
| 10. | [loginwindow runs the session](#10-loginwindow-runs-the-session) | 7 | Medium. Unknown set of private services. |
| 11. | [Linux apps beside Mac apps](#11-linux-apps-beside-mac-apps) | 6 | Large. Mostly our own code, so the risk is low. |
| 12. | [Notifications](#12-notifications) | 7, and 11 for Linux apps | Medium. NotificationCenter is largely SwiftUI. |
| 13. | [Linux tray icons in the menu bar](#13-linux-tray-icons-in-the-menu-bar) | 7 and 11 | Medium. Mostly our own code. |
| 14. | [Settings and menu extras control Linux](#14-settings-and-menu-extras-control-linux) | 7 | Large, but each setting is separate. Bluetooth is the hardest. |
| 15. | [Finder and Linux share files and apps](#15-finder-and-linux-share-files-and-apps) | 7, and 11 for Linux apps | Large. Mostly our own code, in [launchservicesd](crates/launchservicesd/) and bridges. |
| 16. | [loginwindow is the login screen](#16-loginwindow-is-the-login-screen) | 10 | Large. Authorization and directory services, security, and isolating users from each other. |
| 17. | [Apple boot screen](#17-apple-boot-screen) | 16 | Small. Recreated on Linux, not run. |
| 18. | [Install from your own macOS media](#18-install-from-your-own-macos-media) | 7 for a first version | Medium. Packaging and a clean-machine test. |
| 19. | [GPU acceleration](#19-gpu-acceleration) | 7, or sooner if a [trigger](#19-gpu-acceleration) appears | Large, in stages. Metal is the hardest. |
| 20. | [Newer macOS, one release at a time, up to Tahoe](#20-newer-macos-one-release-at-a-time-up-to-tahoe) | 8–19 mature | Very large, split into five steps. The loader first, then SkyLight at every step, then Liquid Glass. |
| 21. | [macOS 27 Golden Gate on ARM64](#21-macos-27-golden-gate-on-arm64) | 20 | Very large. A second architecture: an ARM64 Darling, arm64e Apple binaries and ARM64 Linux hardware. |

### 8. Retina scaling

SkyLight reports a 1280×800 display at 1× scale ([display.rs](crates/skylight/src/display.rs)). The DRM backend enlarges the desktop by the largest whole-number factor that fits, but the winit backend draws it 1:1 ([`Layout::identity`](crates/windowserver/src/winit.rs)). On a HiDPI monitor the nested desktop therefore looks tiny.

1. **Right size.** In the winit backend, scale the desktop by the host window's scale factor, the same way the DRM backend uses [`Layout::fit`](crates/windowserver/src/scene.rs), and map pointer input through the same layout. The UI is the right size but blurry or blocky, because it is still drawn at 1×.
2. **Sharp text and images.** Report a 2× display mode: 1280×800 points backed by 2560×1600 pixels. AppKit then sets a backing scale factor of 2 and draws every window at double resolution, as on a Retina Mac. SkyLight's window buffers, shared-memory sizes and `renderInContext:` readback must work in pixels, while window frames and input stay in points. The compositor draws 2× buffers 1:1 on the physical display and uses Apple's 2× cursors.
3. **Fractional host scales.** For a host scale such as 1.5, render at 2× and let the compositor scale down, which is how macOS's own "looks like" display modes work. Offer those modes, and a choice of desktop size, in the Displays pane once [goal 14](#14-settings-and-menu-extras-control-linux) connects it.

**Done:** On a HiDPI host the menu bar and windows are the same physical size as native apps. Text is sharp at 2× and at a fractional host scale. Clicks land on the right controls at every scale. The four controls and `finder-browse` pass at 1× and 2×, and screenshots are saved at full pixel resolution.

### 9. Mac cursors

The compositor draws its own arrow ([cursor.rs](crates/windowserver/src/cursor.rs)) in software on the DRM backend, and the nested winit backend shows the host's cursor. No SkyLight cursor call is implemented ([exports.txt](crates/skylight-ffi/exports.txt)), so when an app asks for an I-beam, a resize arrow or its own cursor, the request goes to a stock stub and is lost. Two separate pieces are missing:

1. **macOS's cursor shapes.** Trace which SkyLight cursor calls Big Sur's AppKit makes: system cursors, cursors registered from app image data, show, hide, obscure-until-moved, and cursor position. Verify each signature against the pinned cache before implementing it. Send the cursor image (pixels, size, hotspot and scale) to the compositor over IPC, through shared memory like window buffers. As on macOS, the active app controls the cursor. Load Apple's own system cursor images, including the 2× versions, from the extracted HIServices resources, so even the empty desktop shows Apple's arrow. Keep the built-in arrow only as a fallback before those are loaded.
2. **Hardware cursor.** On the DRM backend, put the cursor on the display's cursor plane through Smithay's DRM compositor, so moving the pointer no longer redraws the whole frame. virtio-gpu offers a cursor plane, typically 64×64. Fall back to drawing in software when an image doesn't fit or no plane is free. On the winit backend, give the image to the host compositor as a custom cursor, so the host draws it. Screenshots keep drawing the cursor from the same image.

**Done:** The cursor shows an I-beam over TextEdit's text, resize arrows at window edges, and Apple's arrow on the desktop and menu bar. It hides while typing and comes back when the mouse moves. On the DRM backend the cursor uses the cursor plane, and pointer motion alone redraws no frames. At 2× the cursor is sharp and the hotspot stays exact.

### 10. loginwindow runs the session

On macOS, loginwindow owns the logged-in session as well as the login screen. It starts the session's apps, relaunches Finder when it quits, and shows Force Quit (⌥⌘⎋) and the Restart, Shut Down and Log Out dialogs. Run Apple's loginwindow inside the [aqua4darling SDDM session](#owned-display-stack) after login, in place of the launcher's own Finder and Dock startup from milestone 7. First trace what it needs, such as session registration in SkyLight, authorization, OpenDirectory and per-user launchd. Then stub or implement one demonstrated dependency at a time.

**Done:** Log in through SDDM, and loginwindow starts Finder and Dock. Force Quit lists the running apps and quits Calculator. Log Out from the Apple menu ends the session and returns to the greeter.

### 11. Linux apps beside Mac apps

`a4d-windowserver` accepts only SkyLight clients today and has no Wayland client socket. The model is XQuartz's rootless mode, which gives X11 windows real Aqua frames.

1. Accept Wayland clients through xdg-shell, xdg-decoration, `wl_shm` and linux-dmabuf. Run Xwayland for X11 apps.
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
| Displays: resolution, scaling, arrangement | SkyLight's display configuration calls | `a4d-windowserver` outputs and DRM modes |
| Keyboard layout and input sources | HIToolbox input sources | The compositor's existing XKB layout selection |
| Sound: volume, output device | CoreAudio, through Darling's audio backend | PipeWire |
| Battery and power | IOKit power sources | UPower and logind |
| Network and Wi-Fi | SystemConfiguration (`configd`) | NetworkManager |
| Date and time | The time zone and clock settings | systemd-timedated |
| Bluetooth | IOBluetooth | BlueZ |

Go roughly in table order: the compositor already owns displays and keyboard layouts, and Bluetooth has the largest private API. Changes made on the Linux side must show up on the Mac side without a restart, and the other way round.

**An aqua4darling pane.** Settings that have no Apple equivalent get their own preference pane, an `aqua4darling.prefPane` bundle installed in the prefix's `/Library/PreferencePanes`. System Preferences lists it with other third-party panes. It holds:

- Linux integration: which [tray icons](#13-linux-tray-icons-in-the-menu-bar) to hide, notification forwarding, and how [Linux app frames](#11-linux-apps-beside-mac-apps) are drawn, overall and per app.
- The default session for the [login screen](#16-loginwindow-is-the-login-screen).
- Display overrides that Displays can't express, such as the desktop scale on a fractional host.
- Diagnostics: log level, collecting logs into one archive, and an About section with the Darling commit, patch series, macOS build and cache identity.
- Repairing the install by running the [setup command](#18-install-from-your-own-macos-media) again.

Keep one configuration file on the Linux side, such as `~/.config/aqua4darling/config.toml`, as the source of truth. The pane edits it, and the windowserver and bridges reload it without a restart. The same settings then also work from Linux without the Mac UI. Changes that need root, such as the login screen defaults, go through a Linux helper authorized by polkit. Settings that Apple's panes already cover stay in Apple's panes. On Big Sur, System Preferences loads third-party panes into its own process. Ventura's System Settings still lists them, but shows them from a separate process, which needs the same cross-process view hosting as SwiftUI's remote views.

**Done:** Changing the resolution in Displays changes the DRM mode. The ControlCenter volume slider changes PipeWire's volume, and a change made with `wpctl` moves the slider. The Wi-Fi menu lists networks and joins one. The battery percentage matches UPower on real hardware. The aqua4darling pane appears in System Preferences, and hiding a tray icon there removes it from the menu bar without a restart.

### 15. Finder and Linux share files and apps

Finder and Linux apps should treat the same disks, files and apps as one system.

1. **Drives.** Back DiskArbitration with udisks2. A USB drive shows up on the desktop and in Finder's sidebar under `/Volumes`, and ejecting it in Finder unmounts it on Linux.
2. **Trash.** Finder's Trash and the freedesktop Trash that Linux file managers use (`~/.local/share/Trash`) are the same Trash. Files deleted on either side can be restored on either side.
3. **Apps and file types.** Register Linux `.desktop` apps in [launchservicesd](crates/launchservicesd/), launching them through goal 11's bridge apps. Map MIME types to UTIs (uniform type identifiers) so file associations work both ways. Linux apps then appear in Launchpad, the Applications folder and "Open With", and Mac apps appear in Linux "Open with" menus through generated `.desktop` files.
4. **Search.** Spotlight finds Linux files and apps. Start with names and file types and add contents later.
5. **Metadata.** Check that Finder tags, comments and other extended attributes survive on Linux filesystems.

**Done:** A USB drive appears on the desktop, opens and ejects. A file deleted in Finder appears in Dolphin's Trash and the other way round. "Open With" for a text file lists Kate beside TextEdit, and an `.odt` file opens LibreOffice by default. Spotlight finds a Linux app by name and launches it.

### 16. loginwindow is the login screen

Replace the SDDM greeter with `a4d-windowserver` running loginwindow. Linux PAM must still check passwords, and Darling is not a security boundary, so keep the privileged part on Linux. Use [LightDM](https://github.com/canonical/lightdm) as the display manager and make the Darling side its greeter, running as an unprivileged greeter user. LightDM is chosen over greetd because it supports fast user switching and lists the installed sessions. A shim, such as an OpenDirectory node or an authorization plugin, sends the user name and password from loginwindow to a small Linux helper that speaks LightDM's greeter protocol. LightDM runs PAM and starts the chosen session, which for aqua4darling starts goal 10. This goal touches the most private services of any of them: SecurityAgent, authd, opendirectoryd and the FileVault UI.

1. **One user.** Log in, log out and return to loginwindow.
2. **Several users.** List Linux users and their AccountsService pictures in loginwindow's user list. Logging in as different users one after another mostly follows from step 1, but two parts are not automatic:
   - Each user gets their own Darling prefix. Share the extracted Apple files read-only between prefixes instead of copying several gigabytes per user.
   - The windowserver socket and window buffers use fixed paths in host `/tmp` ([`SOCKET_PATH`](crates/base/src/lib.rs)), so two sessions would collide and one user could read another's windows. Move them to each user's `XDG_RUNTIME_DIR`, readable only by that user.
3. **Fast user switching.** Choose another user from the user menu in the menu bar, or from loginwindow's "Switch User". LightDM starts a greeter on a new VT and the first session keeps running. Each user's session runs its own `a4d-windowserver` on its own VT, and logind hands over the display on each switch, which the [DRM backend](#owned-display-stack) already handles by pausing while inactive.
4. **Choosing the desktop.** loginwindow has no session chooser, so add one as a menu extra in its menu bar, next to the input source menu. It lists LightDM's sessions (aqua4darling, KDE Plasma and any other installed Wayland or X11 session) and remembers each user's last choice. If the menu extra can't be added, inject a pop-up button below the password field with an inserted library, the way the [startup probe](dist/experiments/big-sur-cache/overlays-src/app_startup_metadata_probe.c) is inserted. When a user picks another desktop, the greeter's windowserver releases the display and LightDM starts that session. Logging out of it returns to loginwindow.

**Done:** The VM boots to loginwindow's user list. A wrong password shakes the field, and the right one opens the desktop. Two users log in at the same time, switch back and forth without either session closing, and neither can open the other's windowserver socket or window buffers. One user picks KDE Plasma from the session menu and the other picks aqua4darling. Log Out returns to loginwindow. A text console login still works if the greeter crashes.

### 17. Apple boot screen

Mac firmware and `boot.efi` draw the boot screen before macOS runs, so there is no macOS code to run here. Recreate its look instead. A Plymouth theme shows the logo and progress bar. It then hands the display to `a4d-windowserver` without a blank frame (`plymouth quit --retain-splash`, as display managers do), so the logo stays up until loginwindow appears. Hide the boot loader menu and kernel messages. Extract the logo from the user's own installer media at install time, as [extract-media.sh](scripts/extract-media.sh) does for other Apple resources, and never commit it.

**Done:** From power-on the screen shows the logo and progress bar, then loginwindow, with no text console or flicker.

### 18. Install from your own macOS media

One command turns a Debian machine into an aqua4darling machine from the user's own `InstallAssistant.pkg`, so the project never distributes Apple files. It replaces the hand staging in [HANDOFF.md](HANDOFF.md) and the [clean-VM row](#supporting-work-and-when-to-prioritize-it) below.

1. Package what the project builds, with no Apple files: the patched Darling, the overlays, `a4d-windowserver`, the session files and later the greeter and Plymouth theme. Start with a Debian package.
2. A setup command takes the path to `InstallAssistant.pkg`, checks that it is a supported build, then runs [extract-media.sh](scripts/extract-media.sh), computes and checks the cache identity, builds the prefix and registers the login session. Running it again repairs a broken install. Computing the identity from the user's media, rather than hardcoding it, keeps macOS point updates cheap.
3. Keep the extracted Apple files apart from each user's home folder, preferences and data. Running setup with a newer installer then replaces the system files and leaves user data alone, which is how users move to a new macOS release ([release workflow](#after-the-goals)).
4. An uninstall command removes the prefix and the session entries and leaves the rest of the system as it was.
5. Later, offer a live ISO that asks for the installer file on first boot.

**Done:** On a freshly installed Debian 13 VM, installing the package and running setup with the installer file leads to a working session after reboot. The four controls and `finder-browse` pass. Running setup again with a newer installer keeps user data. Uninstalling leaves no aqua4darling files behind, and a scan of the package finds no Apple files.

### 19. GPU acceleration

Today the compositor is GPU-accelerated (GLES through EGL on virgl), but Mac apps draw on the CPU. CoreGraphics renders into shared memory, Core Animation layers are flattened through `renderInContext:`, and the compositor uploads every frame as a texture. Apple's own OpenGL and Metal frameworks can't be used, because they load GPU driver bundles that talk to Apple's kernel drivers. Darling's own implementations have to stand in for them, backed by the Linux GPU stack. Do this in stages, and measure before each one.

1. **Measure.** Record frame times, `renderInContext:` cost and upload cost on the VM and on real Linux hardware. If the CPU path keeps up, the remaining stages are for features, not speed.
2. **Shared GPU buffers.** Back IOSurface with dmabuf (GBM buffer objects) so a window's pixels reach the compositor without a copy. Dock's live window previews (`CALayerHost`) need IOSurfaces shared between processes anyway, so milestone 6 may pull this stage forward.
3. **OpenGL for apps.** Back CGL, the API under `NSOpenGLView`, with desktop OpenGL from host Mesa through EGL, using Darling's mechanism for calling Linux libraries. Start from what upstream Darling's OpenGL framework already does. Test with a small `NSOpenGLView` app before Apple's apps.
4. **Core Animation on the GPU.** Render each window's layer tree with `CARenderer` on a CGL context into a dmabuf-backed texture, in place of `renderInContext:`. That also draws the filters and effects the software path drops.
5. **Metal.** Use upstream Darling's Metal-on-Vulkan and its Metal shader compiler in place of Apple's Metal. This is the largest stage: Apple's frameworks (`CAMetalLayer`, SceneKit, Metal Performance Shaders) use private Metal calls that the replacement must also answer. The VM's virgl GPU offers OpenGL but probably not Vulkan, so check correctness with Mesa's software Vulkan (lavapipe) and check speed on real hardware.

**Triggers to start sooner:** stalls or dropped frames traced to CPU drawing or upload, Dock needing cross-process window surfaces, or an app that won't draw without OpenGL or Metal.

**Done:** All four controls and `finder-browse` pass with GPU-backed windows. A test OpenGL app and a test Metal app render correctly, and frame times beat the measurements from stage 1.

### 20. Newer macOS, one release at a time, up to Tahoe

macOS 26 Tahoe is the last macOS with Intel builds, so it is the newest version this x86_64 design can ever run. The [analysis](docs/analysis/ANALYSIS.md) advised against switching. This goal replaces that advice, but the costs it lists still apply.

Move one release at a time: Big Sur 11, Monterey 12, Ventura 13, Sonoma 14, Sequoia 15, Tahoe 26. Each step then breaks a smaller set of things, and a failure can be traced to the one release that caused it, much as `git bisect` narrows a regression to one commit. Expected heavy points:

| Step | Main expected work |
| --- | --- |
| Monterey 12 | Loader: the new dyld and the shared cache split across several subcache files. The pinned Darling dyld and the [cache probe](dist/experiments/big-sur-cache/build-probe.sh) only read a single Big Sur cache. |
| Ventura 13 | The cache moves into the OS cryptex. System Settings, rewritten in SwiftUI, replaces System Preferences, which affects [goal 14](#14-settings-and-menu-extras-control-linux). |
| Sonoma 14 | Desktop widgets, and a redesigned login and lock screen for [goal 16](#16-loginwindow-is-the-login-screen). |
| Sequoia 15 | Window tiling, and further SkyLight changes. |
| Tahoe 26 | Liquid Glass builds the whole look on backdrop effects, which needs stages 4 and 5 of [GPU acceleration](#19-gpu-acceleration). Finder, Dock and ControlCenter use much more SwiftUI and many more private frameworks. |

Every step also needs:

- **Libraries:** newer frameworks will probably need symbols that the pinned Darling libSystem, libobjc, libdispatch and libxpc don't have.
- **SkyLight:** check every call the [Rust SkyLight](crates/skylight/) implements against the new cache. Signatures change between releases.
- **Media and pins:** extract that release's installer and pin its cache identity in the probe.

Each intermediate release is a stepping stone, not a supported target. Support one macOS version at a time, as the analysis recommends. At each step, get the four controls and `finder-browse` passing, then the goals reached so far, then move on. Don't fix problems that only matter for that release's own polish. If a step passes quickly, try skipping the next release. If it fails, step back to the skipped release.

Start once goals 8–19 work on Big Sur. Until then, keep Big Sur-specific details in SkyLight behind clear boundaries, such as display mode layouts and private call signatures, so each release can replace them without a rewrite. Make the remaining goals rely on macOS services rather than on particular apps or panes, so they survive changes such as the move to System Settings.

**Done for each step:** the four controls and `finder-browse` pass on that release, then the goals reached so far, with the blockers found recorded in the handoff. **Done:** the same on Tahoe.

### 21. macOS 27 Golden Gate on ARM64

macOS 27 Golden Gate runs only on Apple Silicon, so it is not one more step of goal 20. It also moves the whole project to a second architecture: ARM64 Linux running Apple's arm64e binaries. Apple's system apps are already universal (`x86_64 arm64e`) in Big Sur, and Tahoe still ships both, so change one thing at a time:

1. **New architecture, same release.** Run Tahoe's arm64e build on ARM64 Linux until the four controls, `finder-browse` and the goals reached so far pass, as they already do on x86_64.
2. **Same architecture, new release.** Then move to Golden Gate the way goal 20 moves between releases.

What the ARM64 port needs:

- **An ARM64 Darling.** Upstream support is experimental, though Darling has shown Xcode running on ARM64 Linux ([analysis](docs/analysis/ANALYSIS.md#where-darling-stands-2026-12-07)). Rebase the [patch series](patches/darling/series) and the loader work onto it.
- **arm64e and pointer authentication.** Apple's system binaries are arm64e and use pointer authentication instructions. Some of those fault on CPUs without the feature, so the Linux machine needs an ARMv8.3 or newer CPU with pointer authentication, such as Apple Silicon. Check how Linux's per-process keys work with dyld signing pointers in the private shared region.
- **16 KB pages.** Apple Silicon macOS uses 16 KB pages. Darling must report 16 KB even on Linux kernels with 4 KB pages, and every mapping must keep 16 KB alignment.
- **Our own code on ARM64.** Build the SkyLight and launchservicesd overlays as arm64e. Rust has only tier 3 support for `arm64e-apple-darwin`. Build the C overlays, the cache probe and `a4d-windowserver` for `aarch64-unknown-linux-gnu`, and port [build-compat-overlays.sh](dist/experiments/big-sur-cache/build-compat-overlays.sh) and the cross-build container.
- **Test machines.** An ARM64 Debian VM on the Apple Silicon host runs natively rather than emulated, so it should be much faster than the current x86_64 VM. Real hardware could be an Apple Silicon Mac running Asahi Linux, where Asahi's GPU drivers could also serve [GPU acceleration](#19-gpu-acceleration).
- **Older Intel apps.** Golden Gate has no x86_64 slices. Running Intel Mac apps on the ARM64 build would go through upstream Darling's FEX path. Keep the x86_64 build on Tahoe as its own supported line, rather than dropping it.

**Done:** On ARM64 Linux, Tahoe's arm64e build passes the four controls and `finder-browse`, then Golden Gate passes them, followed by the goals reached so far. The x86_64 build on Tahoe still passes its controls.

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

**Smoke test.** A runner launches each bundled app in turn, checks that it draws a window, quits it and confirms the session is still healthy. Its results go into a compatibility table in the handoff, which shows each app's tier and status. Add the runner to [`harness/`](harness/README.md) once milestone 7 gives a full session to test in.

## Release stages

The project follows [Semantic Versioning](https://semver.org/). 1.0 is a usable desktop on one macOS release, not the end of the roadmap. The macOS upgrades and the ARM64 port come after it.

| Stage | Versions | What may change |
| --- | --- | --- |
| Prototype (now) | Unversioned, or `0.0.x` | Anything. Only the developers use it. |
| Alpha | `0.1.0`, `0.2.0`, … | Anything, between minor versions. Each alpha adds goals. |
| Beta | `1.0.0-beta.1`, `1.0.0-beta.2`, … | Only fixes. Features and the public interface are frozen for 1.0. |
| Release candidate | `1.0.0-rc.1`, … | Only fixes for release blockers. |
| Release | `1.0.0` | The public interface is stable from here on. |

### Public interface

SemVer versions the public interface, so it is defined here:

- **Public:** the setup and uninstall commands and their options, the configuration file format, the documented environment variables that users set, the user data layout that upgrades must keep, the session names registered with the display manager, and the supported platforms (Debian release, macOS release and architecture).
- **Internal:** the SkyLight-to-windowserver IPC, the crate APIs and the harness. All components ship together, so these can change in any release.

### Alpha (`0.1.0`)

The first version someone else can install and try:

- Milestones 1–7: the complete Big Sur desktop session.
- [Retina scaling](#8-retina-scaling) stage 1, so the UI is the right size on HiDPI screens.
- A first version of the [installer](#18-install-from-your-own-macos-media). Nobody else can try the project without it, and it is how the project avoids distributing Apple files.
- A way to collect logs for bug reports, and a list of known issues.
- Tested on the development VM and at least one real machine.
- The project's own name and a license, settled before anything is public.

Later alpha versions each add goals until the 1.0 scope is reached.

### Beta (`1.0.0-beta.1`)

**1.0 scope:** goals 8–16 and 18, everything that makes it a daily desktop, including the login screen. The boot screen (17), GPU acceleration (19, unless speed demands it) and the macOS upgrades (20 and 21) come after 1.0.

To enter beta:

- Every 1.0 goal passes its **Done** test, and every [tier 1 and tier 2 app](#apples-bundled-apps) passes its check.
- The public interface is frozen. Upgrading from one beta to the next keeps user data.
- Regression tests run automatically on every merge.
- The login screen and greeter have had a security review, since they handle passwords.
- Tested on several real machines, including Intel and AMD graphics and a laptop with a battery.
- User documentation covers installing, upgrading and reporting bugs.

### Release candidate and 1.0.0

A release candidate has no known release blockers and passes `just vm-test suite` repeatedly. Then it soaks, for example through a few weeks of daily use by the developers, without a new blocker. 1.0.0 is the last release candidate, unchanged.

### After 1.0

| Version bump | When |
| --- | --- |
| Patch (`1.0.1`) | Bug fixes, and support for a macOS point update. |
| Minor (`1.1.0`) | New goals such as GPU acceleration or the boot screen, new tier 2 apps, new Linux distributions. |
| Major (`2.0.0`) | Dropping or replacing a supported macOS release, an incompatible change to the configuration or commands, or dropping a Debian release. |

Each step of [goal 20](#20-newer-macos-one-release-at-a-time-up-to-tahoe) drops the previous macOS release, so each step is a major version. On the ARM64 line that means about one major version a year, following Apple's release cycle.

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

### Maintenance

Maintenance covers:

- **Linux updates.** New Debian releases, kernels, Mesa, Smithay, PipeWire and Wayland protocols can break things without any macOS change. The automated tests should catch this on the next merge.
- **Darling updates.** Rebase the [patch series](patches/darling/series) onto newer Darling from time to time, and upstream patches to keep that cheap. A new macOS release may also need a newer Darling, which then becomes part of the port.
- **Point updates.** Follow the current ARM64 release's security updates. Each one means extracting the new media, checking its cache identity and running the paired test and `finder-browse`. Frozen releases stay at their last point release, so network-facing apps such as Safari don't run with known holes.
- **App compatibility.** Keep the [Apple app tiers](#apples-bundled-apps) current through the smoke test. Fix missing calls and services as third-party Mac apps turn them up, within the [Darling scope rules](AGENTS.md#darling-changes). This work never ends, but it is fixes, not features.

### Release workflow

The example assumes `main` supports Tahoe on x86_64 and macOS 28 on ARM64, and macOS 29 has just been released.

1. **During the beta (optional).** Late in the beta, run a short test of 29 and record the blockers in the handoff. Don't fix anything yet, because betas still change.
2. **Get the media.** Download the 29.0 `InstallAssistant.pkg` and extract it, updating [extract-media.sh](scripts/extract-media.sh) if needed. Record the build number and the cache identity.
3. **Make a symbol checklist.** Compare the private functions in 28's and 29's caches, especially SkyLight's: what was added, removed or changed size. Keep the script that does this in [`harness/`](harness/README.md).
4. **Branch.** Create `macos-29` from `main`. Copy the `macos28` module to `macos29` and update its pins. Set up a separate 29 prefix on the ARM64 VM, and leave the 28 prefix as it is.
5. **Port.** On `macos-29`, work in roadmap order: the loader and cache probe, Calculator, the paired test and `finder-browse`, then each reached goal. Fix one demonstrated blocker at a time and record checkpoints in the handoff. Merge `main` into `macos-29` regularly so shared fixes arrive there.
6. **Keep 28 supported meanwhile.** 28 stays the ARM64 release, and `main` keeps following its point updates. The port has no deadline.
7. **Switch, around 29.1.** When 29 passes everything 28 did, including `suite`:
   1. Tag the last `main` commit that supports 28 as `macos-28-final`.
   2. Merge `macos-29` into `main` and delete the `macos28` module.
   3. Update [AGENTS.md](AGENTS.md), [HANDOFF.md](HANDOFF.md) and this roadmap to name 29 as the target, and make the installer accept 29 media.
   4. Users upgrade by running setup again with the 29 installer, which keeps their data. Anyone who still needs 28 builds from the tag.
8. **After the switch.** Follow 29's point updates, re-extracting, re-pinning and running the paired test and `finder-browse` for each.

The Tahoe line is not affected by any of this. It only has to keep passing its tests on every merge to `main`.

## Reliable startup

[Checkpoint 47](HANDOFF.md#private-shared-cache-reservation-on-the-debian-13-vm) verified the loader patch with 500 cache starts. [Checkpoint 48](HANDOFF.md#startup-timing-on-the-debian-13-vm) showed that the `326×215` frame precedes the full keypad during normal startup. Keep the `232×321` frame and arithmetic checks.

To accept startup reliability, run `just vm-test suite` after staging ([not a routine regression check](AGENTS.md#vm-test-constraints)). Require ten consecutive standalone and ten paired native passes, then one German layout and one direct pass on the same build, all without retries. Inspect the screenshots and stock dyld mtimes. The [runner](harness/aqua-vm-native-events.sh) captures slow launches at 12 seconds and uses [host thermal readings](harness/README.md) to extend the startup deadline. For failures compare the attempt’s app, SkyLight and compositor logs, screenshot and any live thread sample before changing the runtime.

### Regression checks

On the [configured VM](HANDOFF.md#active-runtime-workflow), stage rebuilt binaries and [required helpers](harness/README.md) before running `just vm-stage`. That recipe copies harness files only. Run `just vm-test` for the native pair. Use `just vm-test calculator`, `just vm-test layout-de` or `just vm-test direct` for individual controls with host telemetry.

| Runner setting | Inspect the result |
| --- | --- |
| `MODE=calculator` | [Full keypad, Calculator menu and 5](dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-vm/mldr-region-calculator-20261211.png`) |
| Default native pair | Type in TextEdit, resize and close it, then [return to Calculator and get 5](dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-vm/mldr-region-paired-calculator-return-20261211.png`). |
| `MODE=layout-de` | TextEdit shows [German key mapping](dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-vm/mldr-region-layout-de-typed-20261211.png`), including `qwertz y"`. |
| `A4D_SKYLIGHT_EVENT_PATH=direct` | Complete the [same paired sequence](dist/logs/debian13-evidence.tar.zstd) (`dist/logs/debian13-vm/mldr-region-direct-calculator-return-20261211.png`) through the alternate input path. |

Keep the controls green at every milestone. Follow [AGENTS.md](AGENTS.md) for build checks, isolation and cleanup. Compare stock dyld mtime before and after every run. Save logs and screenshots in [VM evidence](dist/logs/debian13-vm/) and link them from the handoff. Keep Apple media local.

## Finder first experiment

The [extracted bundles](HANDOFF.md#extracted-big-sur-media) include Finder and Dock. Extraction establishes availability only. [Two consecutive `just vm-test finder-browse` runs](HANDOFF.md#finder-registration-and-first-desktop-frame) browsed FinderTest, selected with the pointer and keyboard and quit cleanly. Placeholder text-file icons, duplicate iCloud Drive sidebar entries and the `/Volumes/SystemRoot/tmp` crash remain deferred. Keep `finder-browse` passing as later milestones add Finder.

1. Create a disposable local folder with known filenames and a subfolder. Use a separate test prefix based on the working configuration. Preserve the [Calculator image list](dist/experiments/big-sur-cache/calculator-boundary-selection.txt) and record Finder additions separately.
2. Launch Finder under a timeout. Record the last successful stage and first blocking dependency, from image loading through service registration, window creation, first visible contents and input. Save a trace or thread sample on failure.
3. Address one demonstrated dependency at a time. Verify private call signatures against the pinned cache, rerun Finder and the controls, then test relaunch. Defer desktop icons, search, cloud services and previews until a local folder works.

## Owned display stack

The VM has one virtio-gpu card (`card0`, `renderD128`, virgl) whose preferred mode follows the QEMU SDL window, 3420×2148 on December 12. KDE holds DRM master on tty1 through SDDM. SDDM's greeter Xorg occupies vt2. The windowserver takes the free vt8 instead, so the KDE session survives every run.

1. Install seatd on the VM. First check that a VT round trip without our compositor gives KDE its output and input back. [Checkpoint 63](HANDOFF.md#owned-display-stack-on-the-debian-13-vm) did this for vt2 and vt8. The runner must restore tty1 on every exit path, including timeouts.
2. Add `--backend drm` beside winit: a libseat session, udev device discovery, GBM and EGL with the existing GLES renderer on virgl, and Pixman on dumb buffers if EGL on GBM fails. Steps 2–4 are implemented, and checkpoint 64 found EGL on GBM working, so the Pixman fallback is not built. Use the connector's preferred mode and draw the 1280×800 desktop at the largest integer scale that fits, centered. Stop rendering while the session is paused.
3. Read input through libinput: the existing keyboard layout selection, relative and absolute pointers clamped to the desktop, a software cursor and VT switch keys. The uinput helpers and the QEMU tablet reach the compositor directly.
4. Write a PNG of the composed frame on request through the compositor's IPC, replacing Spectacle.
5. Select the backend in the native and Finder runners. On DRM skip the KDE maximize, shortcut blocking and Spectacle steps. Accept the milestone with all four controls and `finder-browse`. Checkpoint 65 passed them on the DRM backend (`A4D_HARNESS_BACKEND=drm`).
6. Register an aqua4darling session with SDDM: a `/usr/local/share/wayland-sessions/` entry and a launcher that starts the windowserver on the DRM backend with `LIBSEAT_BACKEND=logind`, since seatd also runs on the VM. `ReuseSession=false` lets alp log in while KDE stays logged in. Checkpoint 67 verified login from the greeter, a launched Calculator, and logout (`just vm-test sddm-session`). Automated tests keep using the separate VT. [Milestone 7](#milestones) extends the launcher to start Finder and Dock.

## Supporting work and when to prioritize it

| Trigger | Work |
| --- | --- |
| Rebuilding on a clean VM | Document or restore the missing staged input helpers and probe build steps. Verify the [startup metadata workaround](HANDOFF.md#paired-startup-lock-cycle-on-the-debian-13-vm) and [patched iokitd](HANDOFF.md#iosurfaceroot-service-wait-on-the-debian-13-vm) in a fresh prefix. Track removal of the probe separately. |
| Loader hardening or another reservation failure | Report exhausted retries. Evaluate retaining the reservation from `mldr` through dyld takeover using the [loader notes](HANDOFF.md#loader-follow-up). Repeat the 500-start stress test and all four controls. |
| Slow startup or incorrect app state | Time [command 110](HANDOFF.md#launchservices-command-110-on-the-debian-13-vm) before implementing Darling XPC shared memory and a live session page. Trace commands 200, 320, 370, 450 and 520 when a client needs their real replies. |
| A control stops in an input helper | [Checkpoint 62](HANDOFF.md#input-helpers-in-the-repository) moved both helpers into the repository with an absolute pointer, bounded teardown and a slow-exit record. If `INPUT_HELPER_SLOW_EXIT` appears, classify the hang from the helper's timestamps. If a press lands wrong, compare the calibration line with the compositor log before changing an app. |
| Missing interaction or stalled drawing | Add wheel events for scrolling, investigate activation when focus tests fail, and sample the process-wide render lock on a stall. Require evidence of a cross-process rendering need before expanding beyond software readback. |

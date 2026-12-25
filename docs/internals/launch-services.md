# LaunchServices

Build: Big Sur `20G1443`, Intel `x86_64`.

## Two daemons

- `launchservicesd` (`com.apple.coreservices.launchservicesd`) tracks running apps: ASNs, check-in, front app, menu bar owner, notifications. It links RunningBoard and nothing from SkyLight. **[binary]**
- `lsd` keeps the application database. Its server entry, `_LSServerMain`, lives in the shared LaunchServices image and serves `com.apple.lsd.*`. **[binary]**

## Commands seen

Requests to `launchservicesd` are XPC dictionaries with a numeric `command`. **[run]**

| Command | Meaning |
| --- | --- |
| 110 | Ask for the shared information page |
| 200 | Meta application information, such as `LSDisableAllPostLaunchBringForwardRequests` |
| 300 | Front application |
| 310 | Running application list |
| 360 | PID and bundle details |
| 410 | Register for notifications |
| 500 | Check-in **[inferred]** |
| 910 | An app is now in front: `asn` and `session`, from `_LSSetFrontApplication` and `_LSSetFrontApplicationLong` **[binary]** |

- Some replies are sent later from a global queue with `xpc_dictionary_send_reply`, so a client can block in `_RegisterApplication` if that call does nothing. **[run]**
- The daemon takes an audit session ID from the client's audit token and from `getaudit_addr`, and aborts when they disagree. **[run]**

## Shared information page (command 110)

The client, `LSSharedMemoryPage::CopyForSessionID`, wants `success` true and an `xpc_shmem` under `lsinfopage`. About 20 functions call it first. **[binary]**
While Finder tracks menus it makes about 175 synchronous requests a second to launchservicesd: about 110 ask for the `lsinfopage` again, because Darling's `xpc_shmem_create` is a stub and the page never arrives (Finder logs "Didn't get lsinfopage back from server"), and the rest ask for what the page would have held (front application, application type, ASN, seed). Finder's main thread is about 20% busy during 30 rapid menu clicks and otherwise blocked, on HIToolbox's fade timer and on these round trips. Measured on December 20, 2026 with `perf trace`, `top -H` and the prefix's `var/log/libtrace_messages.log`; evidence in `logs/vm/debian13-vm/menu-cost-20261220/`. **[run]**

| Offset | Content |
| --- | --- |
| `0x00` | Version `0x104` |
| `0x04` | Page size, at least `0xe460` |
| `0x08` | Session |
| `0x20` | Front application seed |
| `0x24` | Menu bar owner seed |
| `0x28` | Application list seed |
| `0x2c` | Pending application list seed |

A failed reply is not cached, so the client asks again on every call. Answering `success: false` makes it fall back cleanly. **[binary]** **[run]**

## Notifications

A 410 registration carries a listener endpoint, a `clientid`, a set of codes and optional `addasn`/`removeasn` filters. Each notification carries `code`, `clientid`, `session`, `when`, `affected`, `info` and a per-client `msgid`. **[run]** **[binary]**

| Code | Meaning |
| --- | --- |
| 512 / 513 | Became frontmost / lost frontmost |
| 514 | Order changed |
| 516 / 517 | Menu bar acquired / lost |

## Becoming frontmost

1. The daemon sends the app `kLSNotifyBringForwardRequest`. **[run]**
2. The app calls `_SLPSSetFrontProcessWithOptions(kCurrentProcess, 0, 0)` itself, which goes to WindowServer as one synchronous message. **[binary]** On Big Sur this is how `NSRunningApplication activateWithOptions:` from another app ends; at launch the app instead calls `SLPSSetFrontProcess` with its own PSN from `_RegisterApplication`. See [Front process and click activation](events-and-menus.md#front-process-and-click-activation-on-real-macos). **[mac]**
3. LaunchServices hears of it through `_LSSetFrontApplication` (session `-2` is the default session). Only then does the app get the menu bar and, for TextEdit, open its document. **[run]**

Who tells it:

- On Big Sur it is WindowServer, whenever the front process changes: `_CPXSetFrontProcess` (`0x7fff24b37fef`) and `_SetFrontProcessRec` (`0x7fff24bf5177`) call `_LSSetFrontApplication(session, asn, 0)`, and the app does nothing. **[binary]**
- Without it a click on the menu bar does nothing: HIToolbox takes a press for a menu bar press only in LaunchServices' front app ([Menu bar](events-and-menus.md#hitoolboxs-own-menu-bar-tracking)). With Calculator on Apple's SkyLight and TextEdit on ours, the daemon got command 910 five times for TextEdit and never for Calculator, and Calculator's View menu did not open. Once the relay reported Calculator, it did (December 23, 2026). A lone app is made front by the daemon at check-in, which hid this. **[run]**
- `_LSSetFrontApplicationLong(session, high, low, options)` (`0x7fff20987161`) takes the serial number as two words, sends command 910 and waits for the reply. It returns 0, the daemon's `errno`, or -50 if the low word is 0 or the daemon cannot be reached. **[binary]**
- Session `-2` is turned into the caller's own audit session, but only if `SessionGetInfo` says that session has graphics access; otherwise `-2` goes to the daemon as it is (`NormalizeLSSessionID`, `0x7fff208289b7`). `-1` is always the caller's own session. **[binary]** So `-2` suits a caller outside the login session, such as a LaunchDaemon. Under Darling it reaches the daemon as 100000, which is what `getaudit_addr` gives there, from the apps and from our relay's LaunchDaemon alike, and the relay's call returns 0 (December 23, 2026). **[run]**
- Our WindowServer runs outside Darling and asks the [Mach relay](../../crates/mach-relay/src/relay/front_app.rs) to make the call for the apps on Apple's SkyLight. It holds the app's activation record, and what is queued after it, until the relay answers, for 250 ms at most. In a run with both kinds of app the relay's calls took 9 to 96 ms (December 23, 2026). **[run]** The pinned build of our own SkyLight makes the call in the app before AppKit hears of the activation. **[inferred]**

- A check-in reply with `LSWantsToComeForwardAtRegistrationTimeKey` makes an app launched outside LaunchServices request activation itself. **[run]**
- `_SLPSEqualProcess` must compare PSNs (through `_LSCompareASNsLong`). A stub returning "not equal" gives Dock duplicate tiles and stale running dots. **[run]**
- `_LSCompareASNsLong` returns zero for identical PSN words and can resolve differing PSNs through the LaunchServices session. **[binary]** A probe comparing synthetic PSNs `(0, 0x2002)` and `(1, 0x2002)` returned `-1` with Big Sur on Darling and `0` with macOS 27.2.1 (`26B131`) under Rosetta. **[run]**

## Process death

For launches flagged `rbExitNotification`, the daemon learns of exits from [RunningBoard](runningboard.md), not from the kernel's `NOTE_EXIT`. Without that the app stays in the list. **[run]**

## Database (`lsd`)

- Runs as UID 0 for the system job. The store is a `CSStore` file under the `com.apple.LaunchServices.dv` directory named by `__user_local_dirname`, normally a protected vault. **[binary]** **[run]**
- It saves by replacing the file through `NSFileManager`. **[run]**
- `FSNode` checks sandbox read access to a bundle when registering (failure `-10659`) and metadata access when resolving a stored binding (`-43`). **[run]**

## Icons

- Dock gets icons from `com.apple.iconservices` (the user agent) and `com.apple.iconservices.store`. **[run]**
- The root variant of the agent rejects peers with a UID above 500, so desktop apps need the per-user agent. **[binary]** **[run]**
- Both processes must agree on the user cache directory (`confstr` `0x10002`). **[run]**
- Dock looks an app's icon up in the store itself (`com.apple.iconservices/store.index` in that directory), once per run. On a miss it asks the agent, which generates the icon and adds it to the store, so a new prefix gets its first hits on the second run. **[run]**
- The services announce themselves, and log each step of the store, only at debug level. **[run]**
- `CoreTypes`, `IconFoundation` and `IconServices` resources must be present, or AppKit asserts on a nil image. **[run]**

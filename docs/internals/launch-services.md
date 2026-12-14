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

- Some replies are sent later from a global queue with `xpc_dictionary_send_reply`, so a client can block in `_RegisterApplication` if that call does nothing. **[run]**
- The daemon takes an audit session ID from the client's audit token and from `getaudit_addr`, and aborts when they disagree. **[run]**

## Shared information page (command 110)

The client, `LSSharedMemoryPage::CopyForSessionID`, wants `success` true and an `xpc_shmem` under `lsinfopage`. About 20 functions call it first. **[binary]**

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
2. The app calls `_SLPSSetFrontProcessWithOptions`, which on macOS goes through WindowServer. **[binary]**
3. LaunchServices hears of it through `_LSSetFrontApplication` (session `-2` is the default session). Only then does the app get the menu bar and, for TextEdit, open its document. **[run]**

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
- `CoreTypes`, `IconFoundation` and `IconServices` resources must be present, or AppKit asserts on a nil image. **[run]**

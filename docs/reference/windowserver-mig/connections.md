# Sessions, connections and processes

The [index](../windowserver-mig.md) explains the terms, the tags and what the tables leave out.

## Handshake and session

### GetSessionPort

`29010` · service port · request 24 bytes · reply 40 bytes · 145 samples

Gets the session port from the bootstrap service. The first call a client makes.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | port | the session port (`MAKE_SEND`) | [mac] |

- 6 of the 145 replies were the 36-byte error with status 1000. Why is unknown. [mac]

Our server: answered. The relay's session port.

### GetCoreGraphicsServerVersion

`29000` · service and session ports · request 24 bytes · reply 60 bytes · 51 samples

Gets the server's version. Served on both the service port (15 samples) and the session port (36).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | port | the session port (`MAKE_SEND`) | [mac] |
| reply | 48 | u32 | 600 in every sample; the version, by the routine's name | [inferred] |
| reply | 52 | u32 | 0 in every sample; unknown | [mac] |
| reply | 56 | u8 | 1 in every sample; unknown | [mac] |

Our server: recorded. The three constants, with the relay's session port. [#116](https://github.com/SugarplumProject/sugarplum/issues/116).

### NewConnectionPort

`29800` · session port · request 68 to 1092 bytes (84 to 132 recorded) · reply 52 bytes · 69 samples

Opens a connection. The request carries the port the server later wakes the client on.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | port | the client's event port (`MOVE_SEND`); see [Wakeup](formats.md#wakeup) | [mac] |
| request | 48 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 52 | u32 | length of the name with its NUL, at most 1024 | [binary] |
| request | 56 | str | bundle identifier, padded to 4 bytes | [mac] |
| request | after | u32 | flag word 1; see below | [mac] |
| request | after | u32 | flag word 2 | [mac] |
| request | after | u32 | flag word 3 | [mac] |
| reply | 28 | port | the connection port (`MAKE_SEND`) | [mac] |
| reply | 48 | u32 | connection id: the port's name inside WindowServer | [mac] |

- Flag words seen: (1, 0, 0) Dock; (0, 0, 1) most apps; (0, 1, 0) widget extensions; (0, 0, 0) XPC services and AppleSpell; (0, 0, 1), (1, 0, 1) and (1, 1, 1) Notification Center. Their meaning is unknown. [mac]

Our server: answered. The connection id is the server's own id for the client's socket (first 65538). A second call on the same socket, or a request with no sender pid, gets -304. The flag words are not used.

### ConnectionGetPIDAndVersion

`29801` · session port · request 36 bytes · reply 44 bytes · 8 samples

Gets the process behind a connection id.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | connection id | [mac] |
| reply | 36 | i32 | pid | [mac] |
| reply | 40 | u32 | unknown; grows with the pid | [mac] |

Our server: answered. The pid, and 0 for the second word. An unknown connection id gets -304.

### SessionDeathWatchPort

`29004` · session port · request 24 bytes · reply 40 bytes · 16 samples

Gets a port, by the name one whose death tells the client that the session ended. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | port | the watch port (`MAKE_SEND`) | [mac] |

Our server: provisional. Returns the relay's session port. [#108](https://github.com/SugarplumProject/sugarplum/issues/108).

### CopySessionClientDictionary

`29016` · service port · request 44 bytes · reply 56 bytes · 20 samples

Gets the login session's description.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | 100006 in every sample; the audit session id, which the reply's `kCGSSessionAuditIDKey` repeats | [mac] |
| request | 36 | u32 | 501 in every sample; the user id | [mac] |
| request | 40 | u32 | 0 in every sample; unknown | [mac] |
| reply | 28 | ool | binary plist: a dictionary of 11 session keys (427 bytes recorded) | [mac] |
| reply | 52 | u32 | byte count | [mac] |

Our server: answered. The same 11 keys, built from the request and the configured session user.

### GetWindowServerTimebase

`29863` · session port · request 24 bytes · reply 44 bytes · 20 samples

Gets the factor that turns the server's times into nanoseconds. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u32 | numerator, 1 in every sample | [mac] |
| reply | 40 | u32 | denominator, 1 in every sample | [mac] |

Our server: answered. The constants 1 and 1.

### GetDebugOptions

`29803` · session port · request 24 bytes · reply 40 bytes · 16 samples

Gets the server's debug option bits. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u32 | options, 0 in every sample | [mac] |

Our server: answered. The constant 0.

## Connection state

### GetConnectionProperty

`29382` · connection port · request 44 to 172 bytes (68 recorded) · reply 56 bytes · 11 samples

Reads a property of a connection.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | connection id | [mac] |
| request | 36 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 40 | u32 | length of the key with its NUL, at most 128 | [binary] |
| request | 44 | str | key, padded; only `ConnectionDefaultSpace` recorded | [mac] |
| reply | 28 | ool | binary plist of the value; empty in every sample | [mac] |
| reply | 52 | u32 | byte count | [mac] |

Our server: answered. The stored value, or empty. A connection id other than the sender's gets 1000.

### SetConnectionProperty

`29381` · connection port · request 68 to 196 bytes (84 to 92 recorded) · one-way, no reply · 38 samples

Sets a property of a connection.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist of the value (`true` in every sample) | [mac] |
| request | 52 | u32 | connection id | [mac] |
| request | 56 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 60 | u32 | length of the key with its NUL, at most 128 | [binary] |
| request | 64 | str | key, padded: `suspendResume` or `SetsCursorInBackground` | [mac] |
| request | after | u32 | byte count of the plist | [mac] |

Our server: stored. Read only by [GetConnectionProperty](#getconnectionproperty). At most 64 properties per connection, 4096 bytes each.

### SetConnectionNotifyInterests

`29579` · connection port · request 36 to 4132 bytes (40 to 132 recorded) · reply 36 bytes, status only · 688 samples

Names the notification kinds the connection wants. The client sends the whole list again each time it grows.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | number of kinds; 1 to 24 recorded, at most 1024 by the request's size bound | [mac] |
| request | 36 | u32[] | notification kinds | [mac] |

- 26 kinds were recorded: 101 to 103, 115, 118, 119, 121, 125, 760 to 762, 902, 904 to 907, 912, 913, 1200, 1201, 1205, 1308, 1401, 1500, 1501 and 1504. [mac] Those that also occur as types in the [event stream](formats.md#event-stream) are 904 to 907, 912, 913 and 1201, so the two share one numbering. [inferred]

Our server: stored. They decide who is woken for a [broadcast](events.md#postbroadcastnotification) or for a notification about a [status item](formats.md#status-item-events). The server sends no other notification yet.

### PackagesEnableConnectionWindowModificationNotifications

`29472` · connection port · request 36 bytes · reply 40 bytes · 34 samples

Turns on notifications about changes to the connection's windows. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | 1 to turn on (every sample) | [mac] |
| reply | 36 | u8 | 1 in every sample | [mac] |

Our server: stored. Replies 1; no notification is sent yet.

### PackagesEnableConnectionOcclusionNotifications

`29470` · connection port · request 36 bytes · reply 40 bytes · 68 samples

Turns on notifications about windows being covered. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | 1 to turn on (every sample) | [mac] |
| reply | 36 | u8 | 0 in every sample | [mac] |

Our server: stored. Replies 0; no notification is sent yet.

### SetUniversalOwner

`29201` · connection port · request 24 bytes · reply 36 bytes, status only · 2 samples (`goal27-mig-dock`)

Makes the connection the session's universal owner. Dock is it.

- The universal owner may change every window, and only it may [broadcast](events.md#postbroadcastnotification). [binary]
- Status 1002 for a process without the entitlement, and 1000 while another connection is the universal owner. [binary]

Our server: stored. The first connection to ask is the universal owner until it closes. The entitlement is not checked. It may change the windows of all connections of its own process, not every window: Dock changes no others.

### SetAuxConn

`29351` · connection port · request 44 bytes · one-way, no reply · 12 samples, and 7 in `goal27-mig-dock`

Says that another connection belongs to the sender's application. Dock sends it for its second and third connection.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | psn of the sender, high word | [mac] |
| request | 36 | u32 | psn, low word | [mac] |
| request | 40 | u32 | connection id | [mac] |

- Status -600 for an unknown psn, 1002 for a connection that does not exist or a psn that is not the sender's, and 1010 for a connection of another application. [binary]

Our server: stored, with the statuses above. The connection then belongs to the application.

### ConnectionSetSpinning

`29582` · connection port · request 36 bytes · reply 36 bytes · no samples

Says whether the app has stopped responding. The server shows the wait cursor over the app's windows while it has. [binary]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u8 | 1 if it has | [binary] |

Reply: status only, always 0. [binary]

Our server: stored. Nothing uses it: the compositor has no wait cursor.

### DisableUpdateForConnection

`29236` · connection port · request 36 bytes · one-way, no reply · 279 samples

Holds back screen updates until the matching [ReenableUpdateForConnectionSync](#reenableupdateforconnectionsync). [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | 1 in every sample; unknown | [mac] |

Our server: stored. Only counted; drawing is not held back.

### ReenableUpdateForConnectionSync

`29238` · connection port · request 64 bytes · one-way, no reply · 279 samples

Ends a [DisableUpdateForConnection](#disableupdateforconnection). The two always came in equal numbers (279 each). [mac] There is no reply, but the client's thread waits until the server signals the semaphore in the request, for at most one second. [binary]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | port | the port given to `SLSReenableUpdateTokenCoalescing` (`MOVE_SEND`) | [binary] |
| request | 40 | port | a semaphore the client made (`MOVE_SEND`) | [binary] |
| request | 60 | u32 | the highest seed given to `SLSReenableUpdateTokenWithSeed` since the last call, 0 if none | [binary] |

- The server signals the semaphore once and releases the right. A null or dead one is skipped. [binary]
- If the call turned updates back on, the signal waits for session notification `0x130`. Otherwise it is sent at once. [binary] The notification means that the update has reached the screen. [inferred]
- A server that shuts down signals every semaphore it still holds. [binary]
- A first port that is not null is used to coalesce the connection's visual updates. [binary] It was null in every sample. [mac]

Our server: stored. Lowers the count of [DisableUpdateForConnection](#disableupdateforconnection) and has the relay signal the semaphore at once, because drawing is not held back. The first port and the seed are not used.

## Processes

A process serial number (psn) is two words, high then low. The high word was 0 in every sample.

### CreateApplication

`29483` · connection port · request 76 to 204 bytes (84 to 124 recorded) · reply 36 bytes, status only · 34 samples

Registers the process as an app.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | psn, high word | [mac] |
| request | 36 | u32 | psn, low word | [mac] |
| request | 40 | u32 | 100006 in every sample; equals the audit session id | [inferred] |
| request | 44 | u32 | 0x2030 in every sample; unknown | [mac] |
| request | 48 | u32 | 3 in every sample; unknown | [mac] |
| request | 52 | i32 | pid | [mac] |
| request | 56 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 60 | u32 | length of the name with its NUL, at most 128 | [binary] |
| request | 64 | str | app name, padded | [mac] |
| request | after | u32 | 0 in every sample; unknown | [mac] |
| request | after | u32 | 0 in every sample; unknown | [mac] |
| request | after | u32 | 16 in every sample; unknown | [mac] |

- Status -50 for a psn that is registered already, also by the same connection, and -108 for psn 0:0. [binary]
- LaunchServices can reserve a psn for a pid, and then no other process gets it. One that nobody reserved goes to whoever asks first. [binary]

Our server: stored. Keeps the psn and the name, with the same two statuses. A pid that is not the sender's or another reserved psn gets -304. It does not see what LaunchServices reserved, so the first to ask gets any other psn.

### SetProcessNotifyInterests

`29578` · connection port · request 40 to 4136 bytes (112 to 144 recorded) · reply 36 bytes, status only · 192 samples

Names the notification kinds the client wants about processes.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | option: 2 in 124 samples, 0 in 68; unknown | [mac] |
| request | 36 | u32 | number of kinds; 18 to 26 recorded, at most 1024 by the request's size bound | [mac] |
| request | 40 | u32[] | notification kinds | [mac] |

- The recordings hold no reply because the probe misses this stub, not because there is none: a client that gets no reply waits forever. [run]

Our server: stored, for every connection of the process. They count as those of [SetConnectionNotifyInterests](#setconnectionnotifyinterests) do.

### SetNotifications

`29319` · connection port · request 48 bytes · reply 40 bytes · 95 samples

Changes a process's word of notification bits and returns the new word.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | psn, high word | [mac] |
| request | 36 | u32 | psn, low word | [mac] |
| request | 40 | u32 | bits to set | [mac] |
| request | 44 | u32 | bits to clear | [mac] |
| reply | 36 | u32 | the new word | [mac] |

- `new = (set & 0x24d01e) | ((~clear | 0xffdb2fe1) & old)`, starting from 0x10. All 95 replies follow it. [mac]
- Each bit asks for one kind of type 21 event, which carries it in field 64: bit n for the kind `1 << n`, and `0x10000 << n` for the kind `0xf100 + n`. [binary] The kinds we know are the [key focus events](formats.md#key-focus-events). What the other bits are for is unknown.

Our server: stored. The same formula. The bits of the key focus events decide who is sent them; the others are not used. An unknown psn gets -600, and one of another connection gets -50.

### SetFrontProcess

`29318` · connection port · request 48 bytes · reply 36 bytes, status only · 10 samples

Makes a process the front one.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | psn, high word | [mac] |
| request | 36 | u32 | psn, low word; {0, 2} is `kCurrentProcess`, the sender | [binary] |
| request | 40 | u32 | options, 0 in every sample | [mac] |
| request | 44 | i32 | window number, 0 in every sample | [binary] |

Our server: answered. Activates the app and queues its [activation events](formats.md#event-stream), which wait until LaunchServices [has been told](../../internals/launch-services.md#becoming-frontmost). An unknown psn gets -600.

### GetNextToFrontProcess

`29349` · connection port · request 24 bytes · reply 44 bytes · in no recording

Gets the app that would come to the front if the front one left. Dock, Finder, TextEdit and Calculator ask for it, mostly as an app quits. [run]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u32 | psn, high word | [binary] |
| reply | 40 | u32 | psn, low word | [binary] |

- It is the first app after the front one in LaunchServices' front to back order that is not hidden, and psn 0:0 with status 0 if there is none. If the front process is not an ordinary app, it is the owner of the menu bar. [binary]

Our server: answered. The app that was in front last, of those still connected. It does not know which apps are hidden or are UI elements, and leaves out an app that was never in front.

### GetKeyFocusProcess

`29339` · connection port · request 24 bytes · reply 48 bytes · 45 samples

Gets the process that has the key focus.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u32 | psn, high word | [mac] |
| reply | 40 | u32 | psn, low word | [mac] |
| reply | 44 | u8 | 1 in 41 samples, 0 in 4; whether the psn is valid | [inferred] |

- It is the process that took the keys with [StealKeyFocusReturningID](#stealkeyfocusreturningid), if there is one, and else the front one. [binary]

Our server: answered. Zeros when there is neither.

### StealKeyFocusReturningID

`29337` · connection port · request 36 bytes · reply 40 bytes · 4 samples, and 4 in `goal27-mig-status-items`

Sends the keys to the sender, though its app is not the front one. SystemUIServer and ControlCenter do it while a menu of theirs is open. [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | options, below: 0x880 in the four samples; 0xc80 from SystemUIServer and 0x80 from ControlCenter in the others | [mac] |
| reply | 36 | i32 | an id for [ReleaseKeyFocusWithID](#releasekeyfocuswithid) | [mac] |

| Option | Meaning | Tag |
| --- | --- | --- |
| 0x80 | the taker gets the keys back when another connection that took them after it gives them back | [binary] |
| 0x400 | the typing focus stays where it is | [binary] |
| 0x800 | the keys stay with the taker when another app comes to the front or is clicked | [binary] |

- The session has a stack of connections that took the keys, each with the ids it has not released. The top one has the keys. Taking them drops the top one if it is another connection without option 0x80. [binary]
- Ids count up from 101, and start there again after the largest `i32`. [binary]
- The status is -600 for a sender with no application, and 1010 for the front app while nobody took the keys. [binary]
- When the front process changes, or the left button is pressed in a window of another process than the top one's, the connections are dropped from the top down to the first with option 0x800. A press in a window that ignores events, or avoids or prevents activation (tag bits 9, 15 and 16), does not count. [binary]
- Those concerned are sent [events](formats.md#key-focus-events).

Our server: answered. The same rules, with at most 64 ids for a connection; more get 1000. The process is not asked whether it may be frontmost, which Big Sur does.

### ReleaseKeyFocusWithID

`29338` · connection port · request 36 bytes · reply 36 bytes, status only · 4 samples, and 4 in `goal27-mig-status-items`

Gives back the keys that one [StealKeyFocusReturningID](#stealkeyfocusreturningid) took. They stay with the connection until its last id is released.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | i32 | the id | [mac] |

- The status is -600 for a sender with no application, -50 for the id 0 and 1010 for an unknown one. [binary]
- There is no check of who asks: any connection may release any id. [binary]

Our server: answered. The id of another connection gets 1010 like an unknown one, so that no client can take the keys away from another.

### EventAppUnresponsiveStatus

`29407` · connection port · request 40 bytes · reply 44 bytes · 34 samples, and 24 in `goal27-mig-dock`

Gets whether an app has stopped taking its events.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | psn, high word | [mac] |
| request | 36 | u32 | psn, low word | [mac] |
| reply | 36 | f32 | seconds that it has not taken its events, 0 in every sample | [binary] |
| reply | 40 | u32 | flags, 0 in every sample; bits 0 to 2 are set for an app that is stuck | [binary] |

- Status 1001 for a psn with no application that is connected. That is the answer in all 34 samples and in 20 of the 24, where loginwindow asks just before the process sends its [CreateApplication](#createapplication). [mac]
- Dock asks about two other apps as it starts, and gets status 0. [mac]

Our server: answered. Every application is responsive.

### AppShowHideOp

`29343` · connection port · request 44 bytes · reply 36 bytes, status only · 10 samples

Asks another process to show or hide itself. The target collects the request with [DequeueHideOrShowServiceReq](#dequeuehideorshowservicereq).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | operation: 2 hide, 3 and 7 show, 4 hide all others, 6 show all; 7 in 6 samples and 2 in 4 | [binary] |
| request | 36 | u32 | target psn, high word | [mac] |
| request | 40 | u32 | target psn, low word | [mac] |

- The recordings hold no reply because the probe misses this stub; every request carries a reply port. [mac]
- Operation 3 for psn 0:0 is the same as 6. Operation 5, and every other number, does nothing and is answered with 0. [binary]
- Status for 2, 3 and 7: **0 for a process that does not exist**, and -600 when the process cannot be asked: it is not the type of app that can be hidden, or telling it failed. 2 is also -600 when no other such app is visible. Status for 4 and 6: 1011 when no app was asked, which for 4 includes a process that does not exist. [binary]
- There is no queue. One request waits per process: a newer one replaces it, and a second hide while a hide waits is 0 without telling the process again. The process is told with a notification of kind 16 on all its connections. [binary]

Our server: stored. Queued for the target (at most 256; the next is refused with -600), and status 0 when the target is unknown, as on Big Sur. The target is not woken. 7 reaches it as 3; every other operation is queued for the named process as it is, which is not what Big Sur does with 4, 5, 6 and unknown numbers.

### DequeueHideOrShowServiceReq

`29448` · connection port · request 24 bytes · reply 52 bytes · 10 samples

Takes the next show or hide request for this process.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u32 | operation: 2 hide, 3 show; 3 in 6 samples and 2 in 4 | [binary] |
| reply | 40 | u32 | request id, passed to [CompleteServiceReq](#completeservicereq): a counter times 4, plus 1 for a hide | [binary] |
| reply | 44 | u32 | psn, high word | [mac] |
| reply | 48 | u32 | psn, low word | [mac] |

- An [AppShowHideOp](#appshowhideop) of 7 arrived here as 3 and one of 2 as 2, for the same psns in the same order, in all 10. [mac] The server only asks a process to hide (2) or to show (3), so both kinds of show arrive as 3. [binary]
- Status -600 for a connection whose process is not registered. With no request waiting, the reply repeats the last operation, with a new id. [binary]

Our server: stored. The oldest queued request, or zeros when there is none. An operation of 7 is delivered as 3 and one of 2 as 2; any other is passed on unchanged and logged. The ids count up by one, so a hide has no mark.

### CompleteServiceReq

`29341` · connection port · request 40 bytes · one-way, no reply · 10 samples

Says that a show or hide request is done.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | request id from [DequeueHideOrShowServiceReq](#dequeuehideorshowservicereq) | [mac] |
| request | 36 | u32 | 0 when it is done, as in every sample; for anything else the server only logs | [binary] |

- The low bit of the id tells the server whether this was a hide. [binary] It records the process as hidden or shown only now, not at the request. [inferred]

Our server: stored, in name only: it keeps nothing, as dequeueing already removed the request.

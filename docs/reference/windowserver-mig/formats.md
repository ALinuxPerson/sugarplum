# Shared formats

Formats that several routines use. The [index](../windowserver-mig.md) explains the tags.

## Regions

An area made of rectangles, as an array of `i32` words. The code is [`region.rs`](../../../crates/skylight-protocol/base/src/formats/region.rs).

`INT_MIN, band, y, band, y, …, band, INT_MAX`

- A band is a count and then x coordinates. The count is 2 plus the number of x coordinates. [mac]
- The x coordinates come in pairs, left and right edge. A band covers the rows between the y before it and the y after it. [mac]
- One rectangle is 36 bytes. A 1280×24 window at (0, 0) is `INT_MIN, 2, 0, 4, 0, 1280, 24, 2, INT_MAX`. [mac]
- An empty region is 12 bytes: `INT_MIN, 2, INT_MAX`. Some requests send 0 bytes instead. [mac]
- The frame of the coordinates (window or desktop) depends on the routine, and the entry says which.

## Property lists

Property values, color spaces, device lists and session dictionaries are binary property lists (`bplist00`), out of line, with the byte count in the message. [mac] The [`plist`](https://docs.rs/plist) crate reads and writes them. [`plist.rs`](../../../crates/skylight-protocol/base/src/formats/plist.rs) accepts only the binary format and, before decoding, refuses a list whose objects would take more than 4 MiB decoded: a list may name one object many times, so a small one can stand for a huge value.

## Connecting

The order in which a client makes its first calls:

1. `GetSessionPort` to the service port `com.apple.windowserver.active`. [run]
2. `GetCoreGraphicsServerVersion`, `GetEventShmem` and `NewConnectionPort` to the session port. An AppKit app also calls `GetDisplayShmem` before `NewConnectionPort`. [run]
3. On the new connection port: `SetConnectionNotifyInterests`, the two `PackagesEnableConnection…Notifications`, `CreateApplication` and `SetFrontProcess`, within 3 ms. [mac]

A client got its connection id even when `GetEventShmem`, `SetProcessNotifyInterests` and `GetDevices` were refused with -303. [run] More in the [internals note](../../internals/windowserver-mig.md#connecting).

## Wakeup

A message that the server sends to the client's event port, the one from `NewConnectionPort`. It tells the client to call `GetPortStreamOutofline`.

- 24 bytes, header only, id 0, remote disposition `COPY_SEND`. [mac]
- Big Sur sends it with a voucher port and a send timeout. [mac] Ours has no voucher.
- Our server sends one when it queues something for a connection that has no wakeup pending.

## Event stream

What `GetPortStreamOutofline` returns: records one after another, little-endian unless a row says otherwise. The code is [`event_stream.rs`](../../../crates/skylight-protocol/connection/src/event_stream.rs), and the [internals note](../../internals/windowserver-mig.md#events-the-wakeup-and-the-stream) says how the fields were worked out, which event types occur and what order they come in.

Each record:

| Offset | Type | Meaning | Tag |
| --- | --- | --- | --- |
| 0 | u32 | kind: 0 event, 1 notification | [mac] |
| 4 | u32 | length of what follows, in bytes | [mac] |
| 8 | bytes | the event or the notification | [mac] |

**Event**: a format word, 3 in every sample and big-endian, then fields until the end of the record. Each field is a `u32` key and its values. [mac]

| Bits of the key | Meaning | Tag |
| --- | --- | --- |
| 0–13 | field id | [mac] |
| 14–15 | value type: 0 an 8-byte integer, 1 a 4-byte integer, 3 a 4-byte **big-endian** float. 2 never occurs | [mac] |
| 16–31 | number of values | [mac] |

Fields that are understood. Fields that are always 0, or whose meaning is unknown, are left out; [`FieldId`](../../../crates/skylight-protocol/connection/src/event_stream.rs) has them.

| Field | In | Meaning | Tag |
| --- | --- | --- | --- |
| 0 | mouse | event number, 0 on events that a program posted | [mac] |
| 1 | mouse | click state: 1 on press, release and drag, 0 on a move | [mac] |
| 2 | mouse | pressure: 255 on press and drag, otherwise 0 | [mac] |
| 3 | mouse | button number; only the left button (0) was recorded | [inferred] |
| 8 | key, flags-changed | autorepeat, 0 in every sample | [inferred] |
| 9 | key, flags-changed | virtual key code | [mac] |
| 10 | key, flags-changed | keyboard type, 46 in every sample | [mac] |
| 39 | all | receiver's psn, low word then high word | [mac] |
| 40 | all | receiver's pid | [mac] |
| 41, 43, 44 | all | pid, uid and gid of the process that posted the event, 0 if the server made it | [mac] |
| 51 | all | window id, 0 for none | [mac] |
| 52 | all | connection that owns the window, or the receiver's own; 0 on some server events | [mac] |
| 55 | all | event type | [mac] |
| 56 | all | pointer on the desktop, two floats, points from the top left | [mac] |
| 57 | all | pointer relative to the window's top left, two floats | [mac] |
| 58 | all | timestamp in nanoseconds | [mac] |
| 59 | all | modifier flags | [mac] |
| 61 | entered, exited | id of the tracking region | [mac] |
| 64 | types 19, 20 and 21 | flags | [mac] |
| 67 | types 19, 20 and 21 | psn of the process the event is about | [mac] |
| 76 | key | 252 when 77 and 78 were translated | [mac] |
| 77 | key | character with all modifiers, 16 bits; how it is made is in [Key characters](../../internals/windowserver-mig.md#key-characters) | [mac] |
| 78 | key | character with only Shift and Caps Lock, 16 bits sign-extended | [mac] |
| 80 | key | flags: 2 for 77 and 78, 8 for 82, 32 for the built-in US map; 10 in every sample | [binary] |
| 81 | key | dead-key state after the key, 0 in every sample | [binary] |
| 82 | key | the string the key types, one integer per UTF-16 unit, at most 20 | [binary] |
| 83 | type 13 | AppKit subtype: 1 the app became active, 4 the server moved a [status item](#status-item-events) | [mac] |
| 84 | type 13 | 15 integers; `data1` and `data2` come first | [mac] |
| 85 | all | connection that receives the event | [mac] |
| 91, 92 | mouse | window id again | [mac] |
| 105 | all | 1 if the receiver does not own the window (a background event) | [mac] |
| 106 | all | height of the window, 0 for none | [mac] |
| 107 | all | height of the display | [mac] |
| 108 | mouse | 1 while a button is held | [mac] |
| 169 | events the server made | timestamp again | [mac] |
| 172 | posted events | audit token of the process that posted the event | [mac] |

**Notification**: a `u32` type and a payload that starts with a `u32` sequence number, counted across the whole session, and a `u32` 0. [mac] Types recorded: 818, 904 to 907, 912, 913, 1200 to 1202, 1310, 1411, 1412, 1507 and 1508. 912, 913 and 1310 also carry a window id, and 1200 to 1202 the bytes of the [broadcast](events.md#postbroadcastnotification) they come from. What each one reports is not decoded, except 1310 and 1311, which are below.

### Status item events

What the connection that owns a [status item](windows.md#status-items) gets about it. No other connection does.

- **Notification 1310**: the item is in the menu bar now, which includes one that was just registered. The payload ends with the window id. [mac]
- **Notification 1311**: the bar has no more room for the item. The payload is the same. [binary]
- Neither is sent for an item with flag 0x2. [binary] SystemUIServer does not name them among the kinds it wants; it was woken for others that came with them. [mac]
- **Event 13 with subtype 4**: the server gave the item its place. The window is the item, the owner its connection, the location the new origin of the window, and the location in the window (0, 0). The flags are 0. `data1` and `data2` are the width and height as the bits of an `f32`, and the other 13 integers 0. The event comes after 1310. [mac] Menu windows get events of this subtype too. [mac]

Our server: sent. A wakeup for 1310 or 1311 follows the rule for every notification: only if the connection's interests have the kind, or it never named any.

### Key focus events

Type 21 events, sent when a connection [takes the keys](connections.md#stealkeyfocusreturningid) or they go back. Field 64 is the kind:

| Kind | To | Field 67, and its pid in 73 | Field 69 | Tag |
| --- | --- | --- | --- | --- |
| 0x1000 | a connection that was dropped, and does not get the keys back | the process that has the keys now | whether the typing focus goes too | [binary] |
| 0x4000 | the app that loses the keys for now | the process that has them now | 1 if the typing focus goes too, 0 if not | [mac] |
| 0x8000 | the app that gets them back | itself | 1 in every sample | [mac] |
| 0xf105 | the connection that takes or gives back the typing focus | the process that has it now | 1 for taken, 0 for given back | [mac] |

- Taking the keys with option 0x400 leaves the typing focus where it is: no 0xf105 comes, and field 69 of 0x4000 is 0. [mac]
- Fields 51, 59, 65, 66, 70 to 72 and 74 are 0, and 75 is 3 in every sample; what 75 means is unknown. [mac]
- A connection is sent a kind only if its [SetNotifications](connections.md#setnotifications) word has the bit for it. Big Sur does not check that for the 0x1000 it sends when the front app changes. [binary]
- One process that is not concerned was sent copies of all of them, with field 105 set to 1. [mac] Why is unknown.

Our server: sent, but not the copies. A connection without the bit of the first three kinds that has the one of 0xf105 is sent that if its typing focus changes. The connection or app that has the typing focus after another was dropped is told so too, which Big Sur does not do.

## Shared pages

Memory that the server hands out as memory entries and the client maps. Few fields are decoded: the ones below, and the two generations under [Window backing](#window-backing). Our server makes each page zeroed and writes only the pointer's position. The code is [`sugarplum-skylight-protocol-shmem`](../../../crates/skylight-protocol/shmem/src/lib.rs).

| Page | From | Size we make | Bytes the client maps | Client access | Tag |
| --- | --- | --- | --- | --- | --- |
| Scoreboard | `GetEventShmem`, port 1 | 0x400 | 0x400 | read | [binary] |
| Event source | `GetEventShmem`, port 2 | 0x3c8 | 0x3c8 | read | [binary] |
| Display state | `GetDisplayShmem`, port 1 | 0x28 | 0x28 | read and write | [binary] |
| Display info | `GetDisplayShmem`, port 2 | 0x17800 | 0x2f00 | read | [binary] |
| Callbacks | `GetDisplayShmem`, port 3 | 0x1781c | 0x2f1c | read | [binary] |
| Realtime display info | `GetRealtimeDisplayInfoShmem` | 0x1408 | unknown | unknown | [binary] |
| Realtime display data | `GetRealtimeDisplayDataShmemPort` | 0x1000 | 0x40 | read | [binary] |

The client requires that mapping the display state for writing succeeds. [binary] The last page's real size is unknown; 0x1000 is our choice.

The session has one scoreboard for all clients. The event source page is made for each client, by its audit token. [binary] Our server makes one scoreboard for each relay, which all of the relay's clients map, and an event source page for each process.

| Page | Offset | Type | Meaning | Read by | Our server | Tag |
| --- | --- | --- | --- | --- | --- | --- |
| Scoreboard | 0x0 | 2 f32 | the pointer's position, x and then y, in screen points from the top left | `SLSGetCurrentCursorLocation` | written | [binary] |
| Scoreboard | 0x8 | u32 | the current event flags | `SLSCurrentEventFlags` | 0 | [binary] |
| Scoreboard | 0xc | u32 | the keyboard event seed | `SLSCurrentKeyboardEventSeed` | 0 | [binary] |
| Scoreboard | 0x10 | u32 | the [cursor's seed](events.md#registercursorimages) | `SLSCurrentCursorSeed` | 0 | [binary] |
| Event source | 0x194 | u8 for each button | whether the button is down, buttons 0 to 31 | `SLSInputButtonState` | 0 | [binary] |

Apple's server writes the position for events of type 5, 6, 7, 23, 24 and 27 (moves, drags and tablet events), and not for presses. [binary] Ours writes it when it makes the page and whenever the pointer has moved, before it wakes a client for the move. An [internals note](../../internals/events-and-menus.md#whether-a-click-leaves-a-menu-open) says what goes wrong without it.

## Window backing

How a client draws straight into memory that the server owns. In the recordings only menu bar windows (1280×24) do this. [mac] The [internals note](../../internals/windowserver-mig.md#window-backing-how-the-client-draws-into-server-memory) has the evidence.

1. `GetWindowBackingInfo` gives a page whose first `u32` is a generation. `GetWindowBackingPort` gives the pixels. [binary]
2. To draw, the client calls `SynchronizeWindowBackingStore`, draws, and then calls `FlushRegion`. [binary]
3. Before each drawing it compares the generation with the one it saw last. If they differ, it asks for the pixels again. It does the same with the first word of the `CreateWindow` state page. [binary]

So a server that replaces the pixels, for example on a resize, has to change the generation. [inferred]

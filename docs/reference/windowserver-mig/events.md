# Events and input

The [index](../windowserver-mig.md) explains the terms, the tags and what the tables leave out.

## Receiving events

### GetPortStreamOutofline

`29317` · connection port · request 24 bytes · reply 56 bytes · 1777 samples

Fetches the queued events and notifications. The client calls it after a [wakeup](formats.md#wakeup).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | ool | [event stream](formats.md#event-stream); empty in 841 of 1777 samples | [mac] |
| reply | 52 | u32 | byte count | [mac] |

Our server: answered. From the connection's own queue: mouse, entered, exited, key, flags-changed and activation events, but no notifications. At most 16 KiB per reply, with another wakeup for the rest. The queue holds 256 records or 64 KiB. [#120](https://github.com/ALinuxPerson/sugarplum/issues/120).

### GetEventShmem

`29806` · session port · request 24 bytes · reply 52 bytes · 46 samples

Gets the shared pages of event state. [Shared pages](formats.md#shared-pages) lists them.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | port | scoreboard page (`MOVE_SEND`) | [binary] |
| reply | 40 | port | event source page (`MOVE_SEND`) | [binary] |

Our server: provisional. Two zeroed pages. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

### GetDevices

`29655` · connection port · request 24 bytes · reply 56 bytes · 11 samples

Gets the input devices.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | ool | binary plist, 827 bytes: lists of device ids by kind (`SLKeyboardDeviceIDs`, `SLMouseDeviceIDs`, …), the default keyboard and `SLDeviceDictionaries` | [mac] |
| reply | 52 | u32 | byte count | [mac] |

- The only recorded reply whose out-of-line descriptor has the deallocate flag 0. [mac]

Our server: recorded. The reference VM's 827 bytes. [#111](https://github.com/ALinuxPerson/sugarplum/issues/111).

## Choosing events

### SetWindowEventMask

`29251` · connection port · request 40 bytes · one-way, no reply · 159 samples

Sets the event types a window wants.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | mask, one bit per event type; 0xee5cffde, 0xee5effde, 0xee5efffe, 0xee5cfffe, 0x5c08 and 0xffffffff recorded | [mac] |

Our server: stored. Event routing does not use it.

### SetBackgroundEventMaskAndShape

`29253` · connection port · request 64 bytes · one-way, no reply · 88 samples

Asks for events on windows of other apps, optionally only inside a shape. [How the mask works](../../internals/events-and-menus.md#background-event-mask-and-shape).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | shape, a [region](formats.md#regions) in desktop coordinates; empty in 54 samples | [inferred] |
| request | 52 | u32 | event mask: 0, 0x4000014, 0x300, 0x340 or 0xa | [mac] |
| request | 56 | u32 | byte count of the shape: 0, 36 or 44 | [mac] |
| request | 60 | u32 | 1 in 54 samples, 0 in 34; unknown | [mac] |

- Shapes recorded: the whole 1280×800 screen; one point along its left and right edges; one point along part of its top edge. That is why the coordinates are taken to be the desktop's. [mac]
- The last word was 1 with every shape, and also in 20 of the 54 requests without one. [mac]

Our server: answered. Reads the shape as desktop coordinates. The last word is not used.

### SetGestureEventSubmask

`29451` · connection port · request 40 bytes · one-way, no reply · 954 samples

Sets the gesture events the connection wants. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | mask; not decoded. 12 values recorded, 0x2000000000000000 to 0x6800008100410120, and 0 | [mac] |

Our server: stored. No gesture event is sent yet.

### CoalesceEventsInMask

`29408` · connection port · request 36 bytes · reply 36 bytes, status only · 34 samples

Names the event types that may be merged. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | event mask, 0x20000000 in every sample | [mac] |

Our server: stored. Events are not merged by it.

## Keyboard and hot keys

### SetSymbolicHotKeyWithOption

`29409` · connection port · request 48 bytes · reply 36 bytes, status only · 56 samples

Tells the server that the client handles a system hot key. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | 2, 3, 4 or 5; unknown | [mac] |
| request | 36 | u32 | 0 in every sample; unknown | [mac] |
| request | 40 | u32 | hot key id: 0xa3, 0xa4, 0xaf, 0xb0 or 0xbd | [mac] |
| request | 44 | u32 | option: 1 for 0xa3, 0xaf and 0xbd, otherwise 0; unknown | [mac] |

Our server: stored. At most 256 per connection. No hot key is sent yet.

### IsSymbolicHotKeyEnabled

`29813` · session port · request 36 bytes · reply 40 bytes · 29 samples

Asks whether a system hot key is on.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | hot key id: 0x3c in 17 samples, 0xa4 in 12 | [mac] |
| reply | 36 | u32 | 1 if on (every sample); 0 for an id above 0xbd | [binary] |

Our server: answered. 1 up to 0xbd: nothing here turns a hot key off yet.

### GetSymbolicHotKeyRepresentation

`29822` · session port · request 36 bytes · reply 88 bytes · 24 samples

Asks what a system hot key is.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | hot key id: 0xa4 in every sample | [mac] |
| reply | 36 | u32 | the id | [binary] |
| reply | 40 | u32[3] | what it is, by kind, below | [binary] |
| reply | 52 | u32[6] | 0 | [binary] |
| reply | 76 | u32 | a word of the server's table; unknown. 8 in every sample | [binary] |
| reply | 80 | u32 | kind: 1, 2 or 3; 3 in every sample | [binary] |
| reply | 84 | u32 | 1 for kind 2, otherwise 0 | [binary] |

| Kind | The three words |
| --- | --- |
| 1 | a key: character (0xffff for none), virtual key code, modifiers [inferred] |
| 2 | a mouse button [inferred] |
| 3 | modifiers alone: those that must be up, those that must be down, 0 [inferred] |

- An id above 0xbd is answered 1007, and a kind above 3 is answered 1000. [binary]
- The server reads the session's copy of a table of defaults, which clients can change. The default of 0xa4 is kind 3 with 0x1e0000 and 0x800000 (Fn alone). [binary] Every sample has 0xfffbffff and 0x40000 (Control) instead, so something on the reference VM had changed it. [mac]

Our server: answered. It has the default of 0xa4 only; any other id up to 0xbd gets 1000 and a warning in the log. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

### SetKeyTranslationTable

`29426` · connection port · request 56 bytes · one-way, no reply · 17 samples

Gives the server the table that turns key codes into characters.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | keyboard layout, 5032 bytes in every sample: `uchr` data as `UCKeyTranslate` reads it. Empty clears the table | [binary] |
| request | 52 | u32 | byte count | [mac] |

- The server keeps one table for the session, whichever client sent it, and fills the character fields of key events from it. [Key characters](../../internals/windowserver-mig.md#key-characters) has the rules. [binary]

Our server: stored, one table for the session as Apple's, and used for the characters of every key event. The table's outline is checked when it arrives, and one that fails leaves the session without a table. Damage deeper inside is found by the first key that reaches it, which drops the table. Both log a warning. At most 64 KiB. Differences from Apple's: a key with no output has 0 in fields 77 and 78, where Apple's sends uninitialized memory; and with no table at all, some Control and Command with Caps Lock combinations may give other characters, because Apple's has a separate Control map. [binary]

## Cursors

### IsCursorRegistered

`29329` · connection port · request 40 to 168 bytes (60 to 72 recorded) · reply 40 bytes · 24 samples

Asks whether the server knows a cursor by this name.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 36 | u32 | length of the name with its NUL, at most 128 | [binary] |
| request | 40 | str | cursor name, padded | [mac] |
| reply | 36 | u8 | 1 if known | [mac] |

- Known in every sample: `com.apple.coregraphics.Arrow` (16) and `com.apple.coregraphics.IBeam` (4). `com.apple.cursor.34` was unknown in 3 samples and known in 1. [mac]

Our server: answered. `com.apple.coregraphics.Arrow` and `com.apple.coregraphics.IBeam` are known, and no other name.

### SetRegisteredCursor

`29328` · connection port · request 40 to 168 bytes (60 to 72 recorded) · one-way, no reply · 70 samples

Sets the connection's cursor by name.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 36 | u32 | length of the name with its NUL, at most 128 | [binary] |
| request | 40 | str | cursor name, padded; the three of [IsCursorRegistered](#iscursorregistered) | [mac] |

Our server: stored. The cursor on screen does not change.

## Structural and tracking regions

A structural region is an area of a window that the server watches for the client, such as a tracking area. The client reserves a range of ids, then makes regions with ids from it.

### ReserveStructuralRegionIDRange

`29645` · connection port · request 40 bytes · reply 44 bytes · 12 samples

Reserves ids for structural regions.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | number of ids, 1000 in every sample | [mac] |
| request | 36 | u32 | 0 in every sample; unknown | [mac] |
| reply | 36 | u64 | first id of the range | [mac] |

Our server: answered. Ranges never overlap. At most 16,384 ids per connection.

### AddStructuralRegionOfType

`29593` · connection port · request 88 bytes · one-way, no reply · 1194 samples

Adds a structural region.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | shape, a [region](formats.md#regions) in window coordinates | [mac] |
| request | 52 | u32 | type, 1 in every sample; unknown | [mac] |
| request | 56 | u32 | window id, 0 in 56 of 1194 samples | [mac] |
| request | 60 | u32 | 0 in every sample; unknown | [mac] |
| request | 64 | u32 | 0 in every sample; unknown | [mac] |
| request | 68 | u32 | layer context id when the window id is 0, otherwise 0 | [mac] |
| request | 72 | u32 | byte count of the shape, 36 in every sample | [mac] |
| request | 76 | u32 | 0 in every sample; unknown | [mac] |
| request | 80 | u64 | region id | [mac] |

- In all 56 requests without a window, the word at 68 is an id that the same run passed to SetWindowLayerContext. [mac]

Our server: stored. Refuses an id outside the connection's ranges and a window that the sender does not own. At most 4096 per connection. Events do not use the regions, and the layer context id is not read.

### StructuralRegionSetShape

`29595` · connection port · request 64 bytes · one-way, no reply · 89 samples

Changes a structural region's shape.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | shape, a [region](formats.md#regions) in window coordinates | [mac] |
| request | 52 | u64 | region id | [mac] |
| request | 60 | u32 | byte count | [mac] |

Our server: stored.

### StructuralRegionSetEventMask

`29598` · connection port · request 44 bytes · one-way, no reply · 1089 samples

Sets the event types a structural region wants.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | region id | [mac] |
| request | 40 | u32 | event mask, 0x04400034 in every sample | [mac] |

Our server: stored.

### StructuralRegionSetClippedByWindow

`29599` · connection port · request 44 bytes · one-way, no reply · 169 samples

By the name, clips a structural region to its window. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | region id | [mac] |
| request | 40 | u32 | 0 in every sample; our server reads it as a window id | [inferred] |

Our server: stored.

### TrackingRegionSetIsEnabled

`29601` · connection port · request 44 bytes · one-way, no reply · 1270 samples

Turns a tracking region on or off.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | region id | [mac] |
| request | 40 | u32 | 1 on (750 samples), 0 off (520) | [mac] |

Our server: stored.

### RemoveStructuralRegion

`29594` · connection port · request 40 bytes · one-way, no reply · 1110 samples

Removes a structural region.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | region id | [mac] |

Our server: stored. Removes the stored region.

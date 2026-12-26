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

Our server: provisional. The scoreboard has the pointer's position; the rest of it and the event source page are zeroed. All clients get the same scoreboard, and each process an event source page of its own. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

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

Asks for events wherever the app's own windows are: on the whole screen, or only inside a shape. `SLSSetBackgroundEventMask` sends it to change the mask alone, `SLSSetBackgroundEventMaskAndShape` to change both. [binary] [How the mask works](../../internals/events-and-menus.md#background-event-mask-and-shape).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | shape, a [region](formats.md#regions) in desktop coordinates; empty in 54 samples | [inferred] |
| request | 52 | u32 | event mask: 0, 0x4000014, 0x300, 0x340 or 0xa | [mac] |
| request | 56 | u32 | byte count of the shape: 0, 36 or 44 | [mac] |
| request | 60 | u8 | whether the request sets the shape: 1 in 54 samples, 0 in 34 | [binary] |

- Shapes recorded: the whole 1280×800 screen; one point along its left and right edges; one point along part of its top edge. That is why the coordinates are taken to be the desktop's. [mac]
- With 0 at 60 the connection keeps the shape it has, and the shape in the request is not read. With 1 the shape replaces it, and no bytes leave the connection without one. [binary]
- A connection without a shape gets the events of the whole screen. [inferred]
- A zero mask does not forget the shape. [binary]
- The byte was 1 with every shape, and in 20 requests with no shape and a zero mask. The 34 requests with 0 set 0x4000014, and 0 again 30 to 350 ms later. [mac]

Our server: answered. Reads the shape as desktop coordinates. A release goes only to the connections that got the press, so a mask with releases and no presses, such as 0x4000014, gets nothing.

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

### SetPressureConfigurationOverride

`29592` · connection port · request 64 bytes · one-way, no reply · 8 samples

By the name, changes how a trackpad with pressure sensing behaves. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist (`Version`, `Behaviors`), 88 bytes in every sample | [mac] |
| request | 52 | u64 | must be 0, or the status is 1001 | [binary] |
| request | 60 | u32 | byte count of the plist | [binary] |

Our server: provisional. Checked and not acted on: there is no such trackpad. Big Sur also sets status 1001 for a plist that is not a [valid configuration](#trackingregionsetforceconfig) [binary]; ours does not check that.

### SetEventCapture

`29255` · connection port · request 44 bytes · one-way, no reply · 1 sample (`goal27-mig-dock`)

Sends events to the connection, whatever window they are for. Only the app switcher asks for it.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id, 0 in the sample | [mac] |
| request | 36 | u32 | event mask, 0x3fc010fe in the sample; 0 ends the capture | [binary] |
| request | 40 | u32 | options, 1 in the sample. The server knows 1, 2, 4 (nobody else may capture meanwhile) and 0x10000 | [binary] |

- Status 1001 for a window that does not exist, and 1014 while another connection has a capture with option 4. [binary]

Our server: stored, with the statuses above. No effect: events go where they would without it.

### PostBroadcastNotification

`29322` · connection port · request 40 to 16424 bytes (44 and 64 recorded) · one-way, no reply · 7 samples (`goal27-mig-dock`)

Sends a notification to every connection of the session.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | type: 1200, 1201 or 1202 | [mac] |
| request | 36 | u32 | byte count, at most 0x4000 | [binary] |
| request | 40 | u8[] | what the notification carries, padded to 4 bytes | [mac] |

- Status 1000 for a sender that is not the [universal owner](connections.md#setuniversalowner), and for a type other than 1200, 1201, 1202, 1204, 1205, 1207 and 1208. [binary]
- Every connection with an event stream gets the [notification](formats.md#event-stream), the sender too, with the same sequence number. The [interests](connections.md#setprocessnotifyinterests) only say who is woken for it: a connection that has set some is woken for those types alone, and one that never did for every type. For the others it waits in the queue. [binary]
- Dock sends 1200 with `newo` as it starts, 1201 with the 24 bytes of [SetDockRectWithReason](displays-and-spaces.md#setdockrectwithreason) before it sets a new rectangle, and 1202 with `aleA` as the app switcher opens. [mac]

Our server: answered, by the rules above. A connection that has named an empty list counts as one that named none.

## Finding the window at a point

[How the server searches](../../internals/events-and-menus.md#which-window-is-at-a-point).

### FindWindow

`29214` · connection port · request 56 bytes · reply 52 bytes · 7 samples

Finds the front window at a point.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window to start from, 0 for the front (every sample) | [binary] |
| request | 36 | i32 | -1 starts below that window, any other value at it; 1 in every sample | [binary] |
| request | 40 | i32 | x of the point on the desktop | [mac] |
| request | 44 | i32 | y of the point | [mac] |
| request | 48 | u8 | a choice of hit test options; unknown | [binary] |
| request | 52 | u8 | another one; unknown | [binary] |
| reply | 36 | i32 | x of the point in the window, or 0x80000000 | [mac] |
| reply | 40 | i32 | y of the point in the window, or 0x80000000 | [mac] |
| reply | 44 | u32 | window id, or 0; 3 is the menu bar | [mac] |
| reply | 48 | u32 | connection id of the owner, or 0 | [mac] |

- Finding nothing is a success, with the second values above. [binary]
- If the start window does not exist or is not ordered in, the search starts at the front. If it is ordered in but not in the list that is searched, nothing is found. [binary]

Our server: answered, from the lookup that input uses. The two bytes at 48 and 52 are not acted on.

### WindowRoutingRecordsForScreenLocation

`29604` · connection port · request 40 bytes · reply 56 bytes · 45 samples

Finds which connections get an event at a point.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | i32 | x of the point on the desktop | [mac] |
| request | 36 | i32 | y of the point | [mac] |
| reply | 28 | ool | binary plist, below | [mac] |
| reply | 52 | u32 | byte count | [mac] |

- The plist has `WindowID` and `Routing Records`, a list of dictionaries: `Connection ID`, `Context ID` (0 in every sample) and `Location`, the point in the window as the real numbers `X` and `Y`. [mac]
- The window is the one FindWindow finds from the front. With none the status is 1000. [binary]
- Records for structural regions drawn by other processes come before the one of the owner. [binary]

Our server: answered, with the one record of the owner: no region here is drawn by another process.

### SetMouseFocusWindow

`29288` · connection port · request 36 bytes · one-way, no reply · 12 samples

Makes a window the mouse focus window of the session. Calculator sends it for a menu it has just opened. [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |

- The server remembers the window and its event receiver. What reads them is not known. [binary]

Our server: provisional. Not acted on.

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

Our server: answered. 1 up to 0xbd, unless a client has turned the hot key off with [SetSymbolicHotKeyEnabled](#setsymbolichotkeyenabled). Big Sur may start with some of them off, which is not known.

### SetSymbolicHotKeyEnabled

`29814` · session port · request 40 bytes · reply 36 bytes, status only · 8 samples

Turns a system hot key on or off for the whole session. In the recordings it comes twice in each run, both times 0x9c off. [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | hot key id: 0x9c in every sample; what that one does is unknown | [mac] |
| request | 36 | u32 | 0 for off (every sample), anything else for on | [binary] |

- An id above 0xbd gets 1007. [binary]
- The server keeps one bit for each hot key of the session, set for off. [IsSymbolicHotKeyEnabled](#issymbolichotkeyenabled) and [GetSymbolicHotKeyValuesAndStates](#getsymbolichotkeyvaluesandstates) read it. No sample asks about 0x9c afterwards. [binary]
- If the bit changes, clients get a notification, 0x2f9 for off and 0x2fa for on. [binary]

Our server: stored. The two routines above answer from it. No hot key is sent yet, so turning one off has no other effect, and no notification is sent. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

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

Our server: answered. It has the defaults of the 16 ids that recorded clients ask for, here and in the two routines below; any other id up to 0xbd gets 1000 and a warning in the log. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

### GetSymbolicHotKeyValue

`29811` · session port · request 36 bytes · reply 48 bytes · 30 samples

Asks which key a system hot key is pressed with.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | hot key id: 0x32 in every sample | [mac] |
| reply | 36 | u32 | character, 0xffff for none; 0x20 in every sample | [binary] |
| reply | 40 | u32 | virtual key code; 0x31 in every sample | [binary] |
| reply | 44 | u32 | modifiers; 0x140000 in every sample | [binary] |

- An id above 0xbd, and a hot key that is not of kind 1, get 1007. [binary]

Our server: answered, from the defaults of [GetSymbolicHotKeyRepresentation](#getsymbolichotkeyrepresentation).

### GetSymbolicHotKeyValuesAndStates

`29815` · session port · request 36 to 1060 bytes (96 recorded) · reply 52 to 4148 bytes (292 recorded) · 12 samples

Asks which keys several system hot keys are pressed with, and which of them are on.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | number of ids, at most 256; 15 in every sample | [binary] |
| request | 36 | u32[] | hot key ids | [mac] |
| reply | 36 | u32 | number of characters, the number of ids | [binary] |
| reply | 40 | u32[] | characters | [binary] |
| reply | after | u32, u32[] | virtual key codes, after their number | [binary] |
| reply | after | u32, u32[] | modifiers, after their number | [binary] |
| reply | after | u32, u32[] | 1 for a hot key that is on (every sample), after their number | [binary] |

- One id above 0xbd makes the status 1001, with no values. [binary]
- The kind is not checked: the character and the key code are the low halves of the first two words of the hot key's representation, and the modifiers are the third. Hot key 0xa4, which is modifiers alone, has 0xffff, 0 and 0 in every sample. [binary]

Our server: answered, from the defaults of [GetSymbolicHotKeyRepresentation](#getsymbolichotkeyrepresentation), all on but those that [SetSymbolicHotKeyEnabled](#setsymbolichotkeyenabled) turned off. For 0xa4 the character is 0, because our default is not the changed value of the reference VM.

### SetHotKey

`29400` · connection port · request 56 bytes · reply 36 bytes, status only · 6 samples (`goal27-mig-menu3`)

Registers a hot key of the client's own. Calculator registers Control-F4 and Control-F6 while a menu is open. [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | the client's number for it | [mac] |
| request | 40 | u16 | character, 0xffff for any (every sample) | [binary] |
| request | 44 | u32 | virtual key code: 0x76 or 0x61 | [binary] |
| request | 48 | u32 | modifiers, 0xffffffff for any; 0x40000 in every sample | [binary] |
| request | 52 | u32 | options; bit 0 asks for the key alone. 0 in every sample | [binary] |

- Modifiers outside 0xbe0000, not counting bit 21, get 1001. Key code 0x7f without a character gets 1010, and a key that another client has alone gets 1011. [binary]
- A number that is used again replaces the hot key it had. [binary]

Our server: stored. At most 256 per connection, then 1000. No event is sent for one yet, and 1010 and 1011 are never answered.

### RemoveHotKey

`29403` · connection port · request 40 bytes · reply 36 bytes, status only · 6 samples (`goal27-mig-menu3`)

Removes a hot key of the client's own.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | the client's number for it | [mac] |

- A number that the connection has not registered gets 1007. [binary]

Our server: stored: it forgets the hot key.

### SetKeyTranslationTable

`29426` · connection port · request 56 bytes · one-way, no reply · 17 samples

Gives the server the table that turns key codes into characters.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | keyboard layout, 5032 bytes in every sample: `uchr` data as `UCKeyTranslate` reads it. Empty clears the table | [binary] |
| request | 52 | u32 | byte count | [mac] |

- The server keeps one table for the session, whichever client sent it, and fills the character fields of key events from it. [Key characters](../../internals/windowserver-mig.md#key-characters) has the rules. [binary]

Our server: stored, one table for the session as Apple's, and used for the characters of every key event. The table's outline is checked when it arrives, and one that fails leaves the session without a table. Damage deeper inside is found by the first key that reaches it, which drops the table. Both log a warning. At most 64 KiB. Differences from Apple's: a key with no output has 0 in fields 77 and 78, where Apple's sends uninitialized memory; and with no table at all, some Control and Command with Caps Lock combinations may give other characters, because Apple's has a separate Control map. [binary]

### RegisterForKey

`29344` · connection port · request 48 bytes · reply 36 bytes, status only · 4 samples (`goal27-mig-dock`)

Makes the sender's process the one that a special key is for, or gives the key back.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | psn of the sender, high word | [mac] |
| request | 36 | u32 | psn, low word | [mac] |
| request | 40 | u32 | key, 0 to 6: 1 and 2 are recorded. Which key each is, is unknown | [binary] |
| request | 44 | u32 | 1 to register, 0 to give the key back; 1 in every sample | [binary] |

- Status -50 for a key above 6, -600 for an unknown psn, 1010 for a psn that is not the sender's or a key it does not have to give back, and 1011 for a key that another process has. [binary]

Our server: stored, with the statuses above. No special key is ever pressed.

### ExitSpecialKeyMode

`29348` · connection port · request 36 bytes · one-way, no reply · 1 sample (`goal27-mig-dock`)

Ends the mode that a special key is in. Dock sends it as the app switcher closes.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | key; 0x3e7, any, in the sample | [binary] |

- The status is 0 whatever the server makes of it. [binary]

Our server: provisional. Status 0 and no effect.

### SetGlobalHotKeyOperatingMode

`29410` · connection port · request 36 bytes · reply 36 bytes, status only · 2 samples (`goal27-mig-dock`)

Sets which hot keys work [inferred].

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | 2 as the app switcher opens and 0 as it closes | [mac] |

- The server keeps it on the connection. [binary]

Our server: stored. No effect.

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

Our server: answered. `com.apple.coregraphics.Arrow` and `com.apple.coregraphics.IBeam` are known, and what was [registered](#registercursorimages).

### SetRegisteredCursor

`29328` · connection port · request 40 to 168 bytes (60 to 72 recorded) · one-way, no reply · 70 samples

Sets the connection's cursor by name.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 36 | u32 | length of the name with its NUL, at most 128 | [binary] |
| request | 40 | str | cursor name, padded; the three of [IsCursorRegistered](#iscursorregistered) | [mac] |

Our server: stored. The cursor on screen does not change.

### RegisterCursorImages

`29493` · connection port · request 100 to 1252 bytes (152 recorded) · reply 40 bytes · 3 samples, and 1 in `goal27-mig-dock`

Gives a cursor a name (`SLSRegisterCursorWithImages`), for [SetRegisteredCursor](#setregisteredcursor) to use it by. TextEdit registers `com.apple.cursor.34`, and Dock `com.apple.cursor.13` for the app switcher.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | the pixels of all images, 4 bytes each | [mac] |
| request | 52 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 56 | u32 | length of the name with its NUL, at most 128 | [binary] |
| request | 60 | str | cursor name, padded; *n* is its padded length | [mac] |
| request | 60+n | u8 | 1: the name is for the whole session, 0: for this connection; 1 in every sample | [binary] |
| request | 64+n | u8 | 1: the connection takes the cursor at once; 1 in every sample | [binary] |
| request | 68+n | f32 | width and height in points | [binary] |
| request | 76+n | f32 | x and y of the point that is at the pointer | [binary] |
| request | 84+n | u32 | number of frames, 1 in every sample | [binary] |
| request | 88+n | f32 | how long a frame is shown, 0 in every sample | [binary] |
| request | 92+n | u32 | number of words that follow, at most 256: four for each image | [binary] |
| request | 96+n | u32 | for each image: width, height, first pixel, number of pixels (not read) | [binary] |
| request | end - 4 | u32 | number of pixels out of line | [binary] |
| reply | 36 | u32 | the seed of the session's cursor: 14, 16 (twice) and 18 in the samples | [binary] |

- A name that is registered already gets the new cursor, with status 0. An empty name registers nothing. [binary]
- A cursor for the session stays when its connection closes, which is why another TextEdit finds `com.apple.cursor.34`. One for the connection goes with it. A connection's own cursors are found before the session's. [binary]
- The seed goes up with each change of the cursor and is also at 0x10 in the [scoreboard](formats.md#shared-pages) (`SLSCurrentCursorSeed`), so an app can tell whether its cursor is still the current one. The stub leaves the word unset for a cursor that is not taken at once. [binary]
- Status 1001 for an image that is not inside the pixels. [binary]

Our server: stored. It keeps the name, not the pixels: the compositor draws the cursor, so the one on screen does not change. It keeps at most 256 names for the session and 256 for each connection, and answers 1000 for more. The seed counts the cursors that were taken as they were registered. The scoreboard stays zeroed, so an app always finds that its cursor was replaced.

### GetCursorScale

`29335` · connection port · request 24 bytes · reply 40 bytes · 3 samples, and 1 in `goal27-mig-dock`

Gets how much larger than normal the cursor is.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | f32 | 1.0 in every sample | [mac] |

Our server: answered. The compositor draws the cursor at one size, so it is 1.0.

### ForceWaitCursorActive

`29327` · connection port · request 36 bytes · one-way, no reply · 6 samples (`goal27-mig-menu3`)

Turns the wait cursor on or off for the connection. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u8 | 1 for on; 0 in every sample | [mac] |

Our server: provisional. Not acted on: the compositor has no wait cursor.

### ShowCursor

`29817` · session port · request 40 bytes · one-way, no reply · 6 samples (`goal27-mig-menu3`)

Shows the cursor again after `HideCursor` (29816, not recorded). The server counts the hides of each connection.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | connection id; the sender's in every sample | [mac] |
| request | 36 | u8 | 1 to set the count to 0 and show the cursor, 0 to take one off a count above 0; 1 in every sample | [binary] |

- Nothing happens for connection 0 or one that does not exist. The status is always 0. [binary]

Our server: provisional. Not acted on: no connection can hide the cursor with `HideCursor`, and [ObscureCursor](#obscurecursor) is not one of the hides counted.

### ObscureCursor

`29818` · session port · request 36 bytes · reply 36 bytes · 100 samples

Hides the cursor until the pointer moves. AppKit asks while the user types in TextEdit. [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | connection id; the sender's in every sample | [mac] |

Reply: status only, 0 in every sample. [mac]

- Connection 0 and one that does not exist get 1001. [binary]
- Nothing is hidden for a connection that may not set the cursor, and the status is still 0. Nothing changes if the cursor is hidden already. [binary]

Our server: answered. Only the front app may hide the cursor; others get 0 and nothing happens. The cursor is back once the pointer is at another place. The DRM backend stops drawing it, the nested one hides the host's cursor over its window, and screenshots with a cursor go without.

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
| request | 52 | u32 | type: 0 a plain structural region, 1 a tracking region; 1 in every sample | [binary] |
| request | 56 | u32 | window id, 0 in 56 of 1194 samples | [mac] |
| request | 60 | u64 | id of the region this one goes inside, or 0; 0 in every sample | [binary] |
| request | 68 | u32 | layer context id when the window id is 0, otherwise 0 | [mac] |
| request | 72 | u32 | byte count of the shape, 36 in every sample | [mac] |
| request | 76 | u8 | not 0 if the shape's y axis points up, so that the server flips it; 0 in every sample. Then 3 bytes of padding | [binary] |
| request | 80 | u64 | region id | [mac] |

- In all 56 requests without a window, the word at 68 is an id that the same run passed to SetWindowLayerContext. [mac]
- The server has a status for each request it refuses, but the client sends no reply port and never learns it. The checks are in this order: [binary]
  1. 1001 for an id outside the ranges the connection reserved. An id that passes is used up, so a second region cannot have it.
  2. 1008 for a type above 1.
  3. 1001 for both a region at 60 and a layer context at 68.
  4. With neither of them: 1010 for a window that does not exist (window 0 too), and 1001 for one the connection has no rights to. With one of them: 1001 if it is unknown or its window is another than the one named, and 1010 if the connection may not change it.
  5. 1000 for an empty or unreadable shape, and when the region cannot be made.

Our server: stored. Refused with the same statuses: 1001 for an id outside the connection's ranges, 1010 for a window that does not exist and 1001 for one that the sender does not own, then 1000 for a shape over the size limit or more than 4096 regions per connection. The other checks are missing: it accepts window 0 without a layer context, any type, and an id that is in use, whose region it replaces. Events do not use the regions, and the words at 60 to 76 are not read.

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

### TrackingRegionSetForceConfig

`29602` · connection port · request 64 bytes · reply 36 bytes · no samples

By the name, changes how a trackpad with pressure sensing behaves over a tracking region. [inferred] Finder calls it for a few of its regions. [mac] No recording has the message itself: only the call's arguments are [mac], and the layout is from the client and the stub.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist of the kind in [SetPressureConfigurationOverride](#setpressureconfigurationoverride), or nothing to remove the region's | [binary] |
| request | 52 | u64 | region id | [binary] |
| request | 60 | u32 | byte count of the plist | [binary] |

- **The client waits for the reply without a time limit**, so a server must answer every request, a refused one too. [binary]
- Reply: status only. The checks are in this order: 1001 for an id that is no tracking region, 1010 for a region of another process (every connection of its process may change it), and 1000 for bytes that are not a valid configuration. [binary]
- A valid configuration is a dictionary with the number 1 for `Version` and an array for `Behaviors`, of dictionaries that each have a number for `BehaviorID`. [binary]

Our server: provisional. Checked with the same statuses and then dropped, like SetPressureConfigurationOverride: there is no such trackpad. It does not tell tracking regions from other structural regions.

### RemoveStructuralRegion

`29594` · connection port · request 40 bytes · one-way, no reply · 1110 samples

Removes a structural region.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | region id | [mac] |

Our server: stored. Removes the stored region.

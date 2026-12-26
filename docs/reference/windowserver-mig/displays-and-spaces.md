# Displays, color, Spaces and the menu bar

The [index](../windowserver-mig.md) explains the terms, the tags and what the tables leave out.

## Displays

### GetDisplaySystemState

`32003` · session port · request 40 bytes · reply 56 bytes · 2473 samples

Gets the state of all displays, unless the client's cached copy is current.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | seed of the client's cached state, 0 for none; 8 in 2430 samples, 0 in 43 | [mac] |
| reply | 28 | ool | the [state](#display-state), 2534 bytes; empty when the cached state is current | [mac] |
| reply | 52 | u32 | byte count | [mac] |

- A client that never got a full state asks again on every use. [binary]

Our server: answered. One display in one mode, with the session's size, refresh rate and scale, or empty when the seed matches. The seed starts at 8 and goes up when the display configuration changes, which no session does yet. The display's identity (id, vendor, model, UUID, color space) and the fields nobody understands have the values of the reference VM's screen.

#### Display state

What `GetDisplaySystemState` returns: every display and its modes, field by field, little-endian and without alignment. The code is [`display_state.rs`](../../../crates/skylight-protocol/displays/src/display_state.rs), and what our server puts in it is chosen in the [server's module of the same name](../../../crates/windowserver-base/src/skylight/displays/display_state.rs). Offsets and types are [binary]: CoreDisplay writes them and SkyLight reads them. Read this way, the recorded 2534 bytes end exactly at the last field.

| Offset | Type | Meaning | Recorded |
| --- | --- | --- | --- |
| 0x00 | u32 | unknown | 0 |
| 0x04 | u64 | seed of the state, which the client sends back | 8 |
| 0x0c | u32 | display-changed seed (`SLSDisplayChangedSeed`) | 4 |
| 0x10 | u32 | display-mapping-changed seed (`SLSDisplayMappingChangedSeed`) | 1 |
| 0x14 | u32 | a boolean, unknown | 0 |
| 0x18 | u32 | unknown | 0 |
| 0x1c | u32 | where the configuration comes from: 0 unset, 1 hardware default, 2 saved preferences, 3 unknown, 4 app request | 1 |
| 0x20 | u32 | number of displays | 5 |

The reference VM has one real display and four offline 1×1 ones, with ids 0x3f003d to 0x3f0040.

**Display**, from its own start:

| Offset | Type | Meaning | Recorded |
| --- | --- | --- | --- |
| 0x00 | u32 | not 0: a 16-byte link description follows the display | 0 |
| 0x04 | u32 | display id | 0x5b81c5c0 |
| 0x08 | u32 × 2 | mirror parent, hardware mirror master | 0, 0 |
| 0x10 | u32 | unit number | |
| 0x14 | u32 | OpenGL mask, `1 << unit` | |
| 0x18 | u32 | unit again. If it differs from 0x10, the client takes the id XOR 0x7fffffff | |
| 0x1c | u32 × 2 | unknown | 0, 0 (0x33 on the spares) |
| 0x24 | u32 | rotation | 0 |
| 0x28 | u32 | id of the display's color space: the one whose [CopyColorSpace](#copycolorspace) reply is an ICC profile [inferred] | 0x7ba06ee3 (0 on the spares) |
| 0x2c | u32 | unknown | 1 |
| 0x30 | u32 × 3 | vendor, model, serial number | 0x756e6b6e, 0x717, 0 |
| 0x3c | 16 bytes | UUID | all 0xff |
| 0x4c | 4 f64 | bounds in points | 0, 0, 1280, 800 |
| 0x6c | 4 f64 | bounds to use instead while flag 0xc0 is set | the same |
| 0x8c | 4 f64 | unknown rectangle | the same |
| 0xac | 2 f64 | a size, unknown | 0, 0 |
| 0xbc | 20 × u8 | flags, below | |
| 0xd0 | u32 × 2 | unknown | 0, 0 |
| 0xd8 | u32 | number of modes, which follow from 0xdc | 9 |
| end | i32 | index of the current mode | 8 |

Flags, one byte each: 0xbc OpenGL acceleration, 0xbd asleep, 0xbf built in, 0xc0 use the second bounds, 0xc1 does not dim, 0xc3 always in a mirror set, 0xc7 in a hardware mirror set, 0xc8 in a mirror set, 0xc9 main, 0xca online, 0xcd stereo. A display is active if it is online and awake, 0xc2 is 1 and 0xc5 is 0. The others are unknown; 0xbe, 0xc6 and 0xcc are 1 on the recorded display.

**Mode**, from its own start:

| Offset | Type | Meaning | Recorded, current mode |
| --- | --- | --- | --- |
| 0x00 | u32 | not 0: a count and that many 16-byte links follow the mode | 0 |
| 0x04 | u32 × 2 | mode number, IOKit mode id (the number plus 1) | |
| 0x0c | u32 × 2 | IOKit mode flags (`kDisplayMode…Flag`), twice; how the two differ is unknown | 0x2000409, 0x200040b |
| 0x14 | f32 | refresh rate | |
| 0x18 | u32 × 2 | size in **pixels** | 1280, 800 |
| 0x20 | u32 × 2 | size in **points** | 1280, 800 |
| 0x28 | u32 | bytes in a row, 4 per pixel | 5120 |
| 0x2c | u32 × 2 | DPI, horizontal and vertical | 72, 72 |
| 0x34 | f32 | pixels per point | 1 |
| 0x38 | string | pixel encoding, ends with a 0 byte | `--------RRRRRRRRGGGGGGGGBBBBBBBB` |
| then | u32 × 4 | depth, bits per pixel, bits per sample, samples per pixel | 4, 32, 8, 3 |
| then | u8 | not 0: not a valid mode | 0 |

The recording has no 2× mode. On macOS 27.2 the same description of a 2× mode has twice the pixels and DPI of the 1× mode with the same points, and 2 pixels per point. [mac]

### DisplayChangedSeedCheckValidity

`29672` · connection port · request 36 bytes · reply 40 bytes · 52 samples

Asks whether the display configuration is still the one with this seed.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display-changed seed, 4 in every sample | [mac] |
| reply | 36 | u8 | 1 if still current (every sample) | [mac] |

Our server: answered. Compares with the server's own seed, which clients get in the [display state](#display-state). It starts at 4 and goes up when the display configuration changes, which no session does yet.

### DisplayGetRefreshTiming

`30023` · connection port · request 36 bytes · reply 52 bytes · 1235 samples

Gets a display's refresh timing. Always called right after [GetRealtimeDisplayDataShmemPort](#getrealtimedisplaydatashmemport).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display id, 0x5b81c5c0 in every sample | [mac] |
| reply | 36 | u32 | 0 in every sample; unknown | [mac] |
| reply | 40 | u32 | 0 in every sample; unknown | [mac] |
| reply | 44 | u32 | 33,333,333 (0x01fca055) in every sample; a refresh interval of 1/30 s in nanoseconds | [inferred] |
| reply | 48 | u32 | 0 in every sample; unknown | [mac] |

Our server: recorded. The four constants. [#113](https://github.com/SugarplumProject/sugarplum/issues/113).

### CopyManagedDisplayForWindow

`29571` · connection port · request 36 bytes · reply 52 bytes · 8 samples

Gets the managed display that a window is on. The name says what it does; the samples show no display. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u8[16] | display identifier, all 0xff in every sample | [mac] |

Our server: recorded. All 0xff. [#118](https://github.com/SugarplumProject/sugarplum/issues/118).

### ServerMightHaveAcceleration

`29588` · connection port · request 24 bytes · reply 40 bytes · 11 samples

Asks whether the server may use a GPU. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u8 | 0 in every sample; the reference VM has no GPU | [mac] |

Our server: answered. The constant 0.

### GetDisplayShmem

`32006` · session port · request 24 bytes · reply 64 bytes · 43 samples

Gets the shared pages of display state. [Shared pages](formats.md#shared-pages) lists them.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | port | display state page (`MOVE_SEND`) | [binary] |
| reply | 40 | port | read-only display info page (`MOVE_SEND`) | [binary] |
| reply | 52 | port | callbacks page (`MOVE_SEND`) | [binary] |

Our server: provisional. Three zeroed pages. [#108](https://github.com/SugarplumProject/sugarplum/issues/108).

### GetRealtimeDisplayInfoShmem

`29807` · session port · request 24 bytes · reply 40 bytes · 34 samples

Gets the shared page of realtime display info. [Shared pages](formats.md#shared-pages).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | port | memory entry (`MOVE_SEND`) | [mac] |

Our server: provisional. A zeroed page. [#108](https://github.com/SugarplumProject/sugarplum/issues/108).

### GetRealtimeDisplayDataShmemPort

`29703` · connection port · request 36 bytes · reply 40 bytes · 1235 samples

Gets the shared page of one display's realtime data. [Shared pages](formats.md#shared-pages).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display id, 0x5b81c5c0 in every sample | [mac] |
| reply | 28 | port | memory entry (`COPY_SEND`) | [mac] |

Our server: provisional. A zeroed page. [#108](https://github.com/SugarplumProject/sugarplum/issues/108).

### AcceleratorForDisplayNumber

`32005` · session port · request 40 bytes · reply 52 bytes · 40 samples

Gets the graphics accelerator (IOKit service) behind one unit of a display. The client asks once for each unit and keeps the answer.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display id: 0x5b81c5c0, the main display, with unit 0; 0x3f003d to 0x3f0040, probably units with no screen, with units 1 to 4 | [mac] |
| request | 36 | i32 | unit, which Apple calls the device alias | [binary] |
| reply | 28 | port | the accelerator (`COPY_SEND`); null in every sample, as the reference VM has no GPU | [mac] |
| reply | 48 | u32 | the accelerator's id; the request's unit in every sample | [binary] |

- The id is not an echo. CoreDisplay fills it in from the display device (`CGXDisplayAcceleratorID`). A framebuffer without a GPU gets its unit number and this id from one counter, so there they differ only by a fixed offset, 0 on the reference VM. [binary]
- A display with no device gets 1007, and a unit the device does not have gets 1001. [binary]

Our server: provisional. A null port and the request's unit, for any display.

### ServiceForDisplayNumber

`32004` · session port · request 40 bytes · reply 40 bytes · 1 sample (`goal27-mig-status-items`)

Gets the IOKit service of one unit of a display. ControlCenter asks. [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display id, the main one | [mac] |
| request | 36 | i32 | unit, 0 | [mac] |
| reply | 28 | port | the service | [mac] |

Our server: answered. A null port: there is no IOKit service. An unknown display gets 1007 and an unknown unit 1001, as Big Sur does for [AcceleratorForDisplayNumber](#acceleratorfordisplaynumber).

### DisplayGetPresetCount

`29709` · connection port · request 36 bytes · reply 40 bytes · 1 sample (`goal27-mig-status-items`)

Gets how many presets, such as reference modes, a display has. The meaning of "preset" is from the name. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display id, the main one | [mac] |
| reply | 36 | u32 | number of presets, 0 | [mac] |

Our server: answered. The constant 0. An unknown display gets 1001; what Big Sur says to it is unknown.

### DisplayIsThermallyLimited

`29719` · connection port · request 36 bytes · reply 40 bytes · 1 sample (`goal27-mig-status-items`)

By the name, asks whether a display is dimmed because it is too hot. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display id, the main one | [mac] |
| reply | 36 | u8 | 0 | [mac] |

Our server: answered. The constant 0. An unknown display gets 1001; what Big Sur says to it is unknown.

### CopyDisplayInfoDictionary

`30027` · connection port · request 36 bytes · reply 56 bytes · 1 sample (`goal27-mig-status-items`)

Gets a description of a display.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display id, the main one | [mac] |
| reply | 28 | ool | binary property list, a dictionary; 3036 bytes | [mac] |
| reply | 52 | u32 | byte count | [mac] |

- Keys that our server sends too: `kCGDisplayID`, `kCGDisplayUUID`, `kCGDisplayPixelWidth`, `kCGDisplayPixelHeight`, `kCGDisplayIsAirPlay`, `kCGDisplayIsVirtualDevice`, `DisplayVendorID` and `DisplayProductID`. [mac]
- The others are the product name, IOKit paths of the display, and tables named `tinf` and `tovr`. [mac]

Our server: answered. Only the keys named first, with the values of the [display state](#display-state). An unknown display gets 1001; what Big Sur says to it is unknown.

### InitialEnableOfDisplayUpdates

`29810` · session port · request 24 bytes · one-way, no reply · 2 samples (`goal27-mig-dock`)

Starts showing what the windows draw, which WindowServer holds back while it starts. Dock sends it each time it starts.

- Only the first one in WindowServer's lifetime does anything. [binary] It cancels a timer (`startupEnableUpdateTimeout`), which would do the same if none came. [inferred]
- The status is always 0. [binary]

Our server: answered. Status 0 and no effect: it shows windows from the start.

## Color

### CopyColorSpace

`29854` · session port · request 36 bytes · reply 56 bytes · 50 samples

Gets the color space that was registered under an id.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | color space id: 0x7ba06ee3 in 34 samples, 0xdf7d28d9 in 16 | [mac] |
| reply | 28 | ool | binary plist: an ICC profile (3834 bytes) for 0x7ba06ee3, the name `kCGColorSpaceSRGB` (61 bytes) for 0xdf7d28d9 | [mac] |
| reply | 52 | u32 | byte count | [mac] |

Our server: recorded. The two recorded plists, and what clients gave [RegisterColorSpace](#registercolorspace). Any other id gets -304. [#112](https://github.com/SugarplumProject/sugarplum/issues/112).

### RegisterColorSpace

`29853` · session port · request 56 bytes · reply 40 bytes · 8 samples

Registers a color space and gets its id. The server keeps one list for all clients. [binary]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist, 3834 bytes in every sample: the plist [CopyColorSpace](#copycolorspace) returns | [mac] |
| request | 52 | u32 | byte count | [mac] |
| reply | 36 | u32 | color space id, 0x7ba06ee3 in every sample; never 0 | [binary] |

- How the id is derived is [not known](../../internals/windowserver-mig.md#smaller-routines).

Our server: answered. The recorded plists keep their ids; any other gets a small id of our own, which is provisional ([#108](https://github.com/SugarplumProject/sugarplum/issues/108)). At most 64 color spaces and 1 MiB for the session, never freed. A plist it cannot read, or one past a limit, gets 1000.

## Appearance and the Dock

### GetAppearanceTheme

`29376` · connection port · request 24 bytes · reply 40 bytes · 74 samples

Gets the system's appearance. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u32 | 0 in every sample; probably light | [inferred] |

Our server: answered. The constant 0.

### GetSystemUIHasRTLDirection

`29641` · connection port · request 24 bytes · reply 40 bytes · 16 samples

Asks whether the system's interface runs right to left. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u8 | 0 in every sample | [mac] |

Our server: answered. The constant 0.

### GetDockRectWithReason

`29447` · connection port · request 24 bytes · reply 60 bytes · 34 samples

Gets the Dock's frame.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | f32 | x, points (43 recorded) | [mac] |
| reply | 40 | f32 | y, points (730) | [mac] |
| reply | 44 | f32 | width, points (1193) | [mac] |
| reply | 48 | f32 | height, points (70) | [mac] |
| reply | 52 | i32 | reason, 5 in every sample; the values are not decoded | [mac] |
| reply | 56 | i32 | orientation, 2 for a Dock at the bottom | [mac] |

Our server: answered. What [SetDockRectWithReason](#setdockrectwithreason) set or, without that, where the Dock's window has pixels.

### SetDockRectWithReason

`29446` · connection port · request 56 bytes · one-way, no reply · 4 samples (`goal27-mig-dock`)

Says where the Dock is.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | f32[4] | x, y, width, height, in points: 43, 730, 1193, 70 in 3 of the 4 samples | [mac] |
| request | 48 | i32 | reason, 5 in every sample | [mac] |
| request | 52 | i32 | orientation: 2 is the bottom, the only one recorded | [mac] |

- The server keeps it for the session, whoever sent it, and [GetDockRectWithReason](#getdockrectwithreason) returns it. Nothing clears it when the Dock goes. [binary]
- Dock [broadcasts](events.md#postbroadcastnotification) the same 24 bytes 1 or 2 ms earlier. [mac]

Our server: stored, until the connection closes. Any client may set it. Windows snap to it, rounded to whole points.

## Spaces

### GetSpaceManagementMode

`29555` · connection port · request 24 bytes · reply 44 bytes · 35 samples

Gets the Spaces management mode.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u64 | 1 in every sample; the other values are not known | [mac] |

Our server: answered. The constant 1.

### CopySpaces

`29524` · connection port · request 36 bytes · reply 56 bytes · 50 samples

Gets the Spaces that a mask selects.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | mask, 0x80007 in every sample; 5, 0xb and 0x10007 too in `goal27-mig-dock` | [mac] |
| reply | 28 | ool | `u64` Space ids | [mac] |
| reply | 52 | u32 | **number of ids**, 1 in every sample (for 8 bytes) | [mac] |

- Bit 2 selects the Spaces a display can switch to and bit 3 those that belong to a connection. A mask with neither, or with neither of bits 0 and 1, selects none. [binary] In `goal27-mig-dock`, mask 0xb gets the three Spaces that Dock and Notification Center made, the newest first, and the other masks get only the user Space. [mac]
- Bits 16, 18 and 19 narrow the selection. 0x10000 without bit 2 selects none. [binary] What they stand for is not decoded.

Our server: answered. Of the mask, only bits 2 and 3 count, and a mask with neither selects what bit 2 does.

### CopySpacesForWindows

`29525` · connection port · request 60 bytes · reply 56 bytes · 42 samples

Gets the Spaces that hold any of the given windows.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | `u32` window ids | [mac] |
| request | 52 | u32 | mask: 0x10007 in 26 samples, 0x30007 in 8, 5 in 4, 0x40007 in 4 | [mac] |
| request | 56 | u32 | number of windows | [mac] |
| reply | 28 | ool | `u64` Space ids | [mac] |
| reply | 52 | u32 | **number of ids**: 1 in 38 samples, 0 in 4 (every request with mask 0x40007) | [mac] |

- The mask selects as in [CopySpaces](#copyspaces). [binary] A window that is only in Dock's own Space gets no id with masks 0x10007 and 0x80007. [mac]

Our server: answered, with the mask as in [CopySpaces](#copyspaces). So a request with mask 0x40007 gets a Space where Big Sur sent none.

### SpaceCopyName

`29533` · connection port · request 40 bytes · reply 48 bytes · 22 samples

Gets the name of a Space.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | Space id; 1 in every sample | [mac] |
| reply | 36 | u32 | not initialized | [binary] |
| reply | 40 | u32 | length of the name with its NUL, at most 0x400; 1 in every sample | [binary] |
| reply | 44 | char[] | the name in UTF-8, padded to 4; empty in every sample | [mac] |

- A Space that does not exist gets 1010, and one without a name object 1000. [binary]

Our server: answered. A Space that was given no name has an empty one.

### SpaceGetType

`29535` · connection port · request 40 bytes · reply 40 bytes · 33 samples

Gets the type of a Space.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | Space id | [mac] |
| reply | 36 | i32 | type; 0, a user Space, in every sample | [mac] |

- A Space that does not exist gets 1010. [binary]

Our server: answered.

### SpaceCopyManagedShape

`29562` · connection port · request 40 bytes · reply 56 bytes · 4 samples

Gets the part of the desktop that a Space is shown on.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | Space id; 1 in every sample | [mac] |
| reply | 28 | ool | [region](formats.md#regions) on the desktop; the whole display in every sample | [mac] |
| reply | 52 | u32 | byte count | [mac] |

- A Space that does not exist gets 1010. [binary]

Our server: answered, with the whole display for every Space.

### ManagedDisplayGetCurrentSpace

`29558` · connection port · request 48 bytes · reply 44 bytes · 15 samples

Gets the Space that a display shows.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u8[16] | UUID of the display; all 0xff, the main one, in every sample | [mac] |
| reply | 36 | u64 | Space id; 1 in every sample | [mac] |

- A display that does not exist gets 1001. [binary]

Our server: answered. It knows the one display, by its own UUID or as the main one.

### ManagedDisplayCurrentSpaceAllowsWindow

`29573` · connection port · request 52 bytes · reply 40 bytes · 4 samples

Asks whether a window may be on the Space that a display shows.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u8[16] | UUID of the display; all 0xff, the main one, in every sample | [mac] |
| request | 48 | u32 | window id | [mac] |
| reply | 36 | u8 | 1 if it may (every sample) | [mac] |

- A window that does not exist gets 1001, and a display that does not exist gets 1000. [binary]
- A user Space allows every window, except that more rules apply to one with tag bit 42. They are not read. [binary]

Our server: provisional. 1 for every window that exists, also one with tag bit 42.

### ManagedDisplaySetRoleWindow

`29577` · connection port · request 52 to 180 bytes · one-way, no reply · no samples

Names the window that has a role on a display. Finder calls it once when it launches, with role 1 and its desktop window. [mac] No recording has the message itself: only the call's arguments are [mac], and the layout is from the client and the stub.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | the string's offset word; the client writes 0, and the stub does not read it | [binary] |
| request | 36 | u32 | length of the string with its NUL, at most 128 | [binary] |
| request | 40 | str | the display: its UUID as text, or `Main` or a UUID of zeros for the main one; empty for the display that the window is on | [binary] |
| request | after | u64 | role: 1, the desktop window [inferred], is the only one | [binary] |
| request | after | u32 | window id, 0 to end the role | [binary] |

- The status is 0 even when nothing changes: for another role, a window that does not exist, or a string that names no display. [binary]
- There is no check of who asks: any connection may name any window. [binary]
- A display has one window of the role. The role ends when the window does. [binary]
- `ManagedDisplaysCopyRoleWindows` (29576) reads it back: for a list of displays, or all, the window ids of the role. Nothing has been seen to call it, and our server does not handle it. [binary]

Our server: stored, in the session's state that both protocols share. Nothing uses it yet.

### EnsureSpaceSwitchToActiveProcess

`29650` · connection port · request 24 bytes · one-way, no reply · 8 samples

By the name, switches to a Space that shows the active app. [inferred] No arguments.

Our server: provisional. Does nothing. [#108](https://github.com/SugarplumProject/sugarplum/issues/108).

### ReassociateWindowsSpacesByGeometry

`29575` · connection port · request 56 bytes · one-way, no reply · 12 samples, and 3 in `goal27-mig-status-items`, 2 in `goal27-mig-dock` and 1 in `goal27-mig-menu3`

By the name, puts windows in the Spaces of the display they are on now. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | `u32` window ids, one in every sample | [mac] |
| request | 52 | u32 | **number of windows** | [mac] |

Our server: provisional. Changes nothing: there is one display, and it shows one Space.

### SpaceCreate

`29528` · connection port · request 60 bytes · reply 44 bytes · 4 samples, and 7 in `goal27-mig-dock`

Makes a Space.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist, a dictionary: `type` (3), `uuid` (a name) and, from Notification Center, `pid` (a list with its own pid) | [mac] |
| request | 52 | u32 | options: bit 0 makes the Space the connection's; 1 in every sample | [binary] |
| request | 56 | u32 | byte count of the plist | [mac] |
| reply | 36 | u64 | Space id | [mac] |

- `uuid` is a plain name here: `dock`, `mission-control`, `NotificationCenter` or `ApplicationSwitcher`. [mac]
- With bit 0 set the Space goes when the connection does, and a `type` of 0, 1, 2 or 4 becomes 3. Without it only those four are taken, and any other becomes 0. No `type` is 3. [binary]
- Status 1000 if no Space can be made. [binary]
- Ids count up across the session, 0xc to 0x12 in the recording. [mac]

Our server: answered, for a Space of the connection. One without option bit 0 gets 1000 and a warning, because no client was seen asking for it. So do a type that we do not know, a name over 4096 bytes, and a 65th Space of one connection.

### SpaceDestroy

`29529` · connection port · request 40 bytes · one-way, no reply · 1 sample (`goal27-mig-dock`)

Destroys a Space.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | Space id | [mac] |

- Status 1001 for a Space that does not exist. Only a connection of the process that made it can destroy it; for any other the status is 0 and nothing changes. [binary]
- Dock destroys the app switcher's Space 320 ms after making it, when the switcher has closed. [mac]

Our server: answered, with the statuses above.

### ShowSpaces

`29522` · connection port · request 56 bytes · one-way, no reply · 8 samples, and 7 in `goal27-mig-dock`

Shows Spaces over the current one.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | u64 Space ids, one in every sample | [mac] |
| request | 52 | u32 | number of Spaces | [mac] |

- The number is the size of the region divided by 8, without the remainder. [binary]
- The status is 0, and a Space that does not exist is passed over. [binary]

Our server: stored. No effect: a window that is ordered in is drawn whether its Space is shown or not.

### AddWindowsToSpaces

`29519` · connection port · request 76 bytes · one-way, no reply · 4 samples, and 9 in `goal27-mig-dock`

Puts every window in every Space, beside those it is in.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | u32 window ids, one in every sample | [mac] |
| request | 44 | ool | u64 Space ids, one in every sample | [mac] |
| request | 68 | u32 | number of windows | [binary] |
| request | 72 | u32 | number of Spaces | [binary] |

- The numbers are the sizes of the regions divided by 4 and 8, without the remainder. [binary]
- The status is 0, and a Space that does not exist is passed over. [binary]
- Dock puts its desktop pictures in Space 1, and its other windows in a Space of its own. [mac]

Our server: stored. A window that does not exist is passed over too.

### CopyManagedDisplaySpaces

`29556` · connection port · request 24 bytes · reply 56 bytes · 3 samples (`goal27-mig-dock`)

Gets the displays and the Spaces that each can switch to.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | ool | binary plist, a list with a dictionary for each display | [mac] |
| reply | 52 | u32 | byte count, 214 in every sample | [mac] |

- A display has `Display Identifier` (its UUID, all F for the main one), `Current Space` and `Spaces`. A Space has `id64`, `ManagedSpaceID` and `wsid`, all 1, `type` 0, and an empty `uuid`. [mac]
- Only the user Space was in the list, although Dock had made one of its own 7 ms before. [mac]

Our server: answered. The Spaces of connections are not in the list.

### SetPreferencesForWorkspaces

`29456` · connection port · request 56 bytes · reply 36 bytes, status only · 2 samples (`goal27-mig-dock`)

Sets the user's preferences for Spaces.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist, a dictionary: `WorkspaceSwitchOnAppActivation` true | [mac] |
| request | 52 | u32 | byte count, 80 in every sample | [mac] |

- The status is always 0. [binary]

Our server: stored. No effect.

### SetNotificationConnectionForWorkspaces

`29440` · connection port · request 36 bytes · reply 36 bytes, status only · 2 samples (`goal27-mig-dock`)

Says which connection hears of changes to Spaces [inferred].

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | connection id, the sender's own in every sample | [mac] |

- The status is always 0. [binary]

Our server: stored. No effect: the connection is told nothing.

## Menu bar

### SetMenuBars

`29490` · connection port · request 112 bytes · one-way, no reply · 42 samples

Describes the app's menu bar to the server: the two arguments of `SLSSetMenuBars(cid, bars, attributes)`, flattened. The server draws the bar ([Menu bar](../../internals/events-and-menus.md#menu-bar)).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | the bars, 116 bytes each, below; one in every sample | [binary] |
| request | 52 | u32 | number of bars; the stub refuses the request if it is not the region's size divided by 116 | [binary] |
| request | 56 | u32 | `menuBarFullScreenFillWindow`, a window id; 0 in every sample | [binary] |
| request | 60 | u32 | `menuBarFullScreenAppleWindow`, a window id; 0 in every sample | [binary] |
| request | 64 | u32 | `menuBarFilter`; 0 in every sample | [binary] |
| request | 68 | i32 | `menuBarActiveMaterial`, -1 for none (every sample) | [binary] |
| request | 72 | i32 | `menuBarInactiveMaterial`, -1 for none (every sample) | [binary] |
| request | 76 | i32 | `menuBarTitleMaterial`, -1 for none (every sample) | [binary] |
| request | 80 | f32[4] | `menuBarTitleMaterialTintColor` as sRGB red, green, blue, alpha; all 0 without one. (0, 0.4392, 0.9608, 1) in every sample | [binary] |
| request | 96 | bool | `kSLSMenuBarHasHiddenUserspaceBarKey`; 0 in every sample | [binary] |
| request | 100 | bool | `menuBarRTL`; 0 in every sample | [binary] |
| request | 104 | bool | `kSLSMenuBarIncreasedContrast`; 0 in every sample | [binary] |
| request | 108 | bool | `kSLSMenuBarReduceTransparency`; 1 in every sample | [binary] |

The booleans are one byte and three zero bytes. Each bar, with the keys of its dictionary:

| Offset | Type | Meaning | Tag |
| --- | --- | --- | --- |
| 0 | u32 | `menuBarImageWindow`, the window with the titles | [binary] |
| 4, 8 | u32 | `kSLMenuBarImageWindowLight` and `Dark`; 0 in every sample | [binary] |
| 12 | u32 | `menuBarInactiveImageWindow` | [binary] |
| 16, 20 | u32 | `kSLMenuBarInactiveImageWindowLight` and `Dark`; 0 in every sample | [binary] |
| 24 | u32 | `menuBarFlags`; 2 in every sample | [binary] |
| 28 | u32 | `menuBarDisplayID`; 0x5b81c5c0 in every sample | [binary] |
| 32 | u64 | `menuBarSpaceID`; 0 in every sample | [binary] |
| 40 | f32 | how far the bar is revealed: 1 or 0 from `kSLMenuBarIsRevealedKey`, else `menuBarReveal`; 1 in every sample | [binary] |
| 44 | f32 | `kSLMenuBarRevealDurationKey`; 0 in every sample | [binary] |
| 48 | i32 | `menuBarStatusBarAvailableSpace`, -1 if absent: 758 for Calculator, 844 for TextEdit | [binary] |
| 52 | f64[4] | the first rectangle of `menuBarMenuTitlesArray`, x, y, width, height in bar points: the highlighted title. `CGRectNull` (infinity, infinity, 0, 0) when no menu is open | [binary] |
| 84 | f64[4] | the second rectangle, filled only if the array has exactly two; `CGRectNull` in every sample | [binary] |

- With no bars the server forgets what the connection said before. [binary]

Our server: answered. Reads the first bar only, as there is one display. Not used: the light and dark windows, the full-screen windows, the materials, the filter, the space, the display id and the second title ([#69](https://github.com/SugarplumProject/sugarplum/issues/69)).

### GetRevealedMenuBarBounds

`29568` · connection port · request 40 bytes · reply 68 bytes · 3 samples (`goal27-mig-menu3`)

Gets where the menu bar of a Space is when it is shown.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | Space id; 1 in every sample | [mac] |
| reply | 36 | f64[4] | x, y, width, height: 0, 0, 1280, 24 in every sample | [mac] |

- For a Space that does not exist the status is 0 as well, with the null rectangle: infinity, infinity, 0, 0. [binary]

Our server: answered.

### InterruptMenuBarReveal

`29628` · connection port · request 24 bytes · one-way, no reply · 6 samples (`goal27-mig-status-items`)

By the name, stops the animation that shows a hidden menu bar. [inferred] No arguments.

Our server: provisional. Does nothing: the menu bar is never hidden.

### SetActiveMenuBarDisplayIdentifier

`29567` · connection port · request 48 to 176 bytes (88 recorded) · one-way, no reply · 3 samples (`goal27-mig-menu3`)

Says on which display the menu bar in use is. Calculator sends it when it opens a menu. [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 36 | u32 | length of the string with its NUL, at most 128 | [binary] |
| request | 40 | str | UUID of the display as text, padded; all F, the main one, in every sample | [mac] |
| request | after | u64 | time in nanoseconds [inferred] | [mac] |

Our server: provisional. Not acted on: there is one display.

### GetMenuBarAutohideEnabled

`29374` · connection port · request 24 bytes · reply 40 bytes · 4 samples, and 5 in `goal27-mig-dock`

Gets whether the menu bar hides itself.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u8 | 0 in every sample | [mac] |

Our server: answered. The menu bar never hides.

### CopyActiveMenuBarDisplayIdentifier

`29566` · connection port · request 24 bytes · reply 56 bytes · 1 sample (`goal27-mig-dock`)

Gets the display whose menu bar is in use.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | ool | binary plist that is one string, the UUID of the display: all F, the main one | [mac] |
| reply | 52 | u32 | byte count, 80 | [mac] |

Our server: answered. There is one display, and it is the main one.

### MenuBarExists

`29370` · connection port · request 24 bytes · reply 40 bytes · 2 samples (`goal27-mig-status-items`)

Gets whether the session has a menu bar. SystemUIServer waits for one before it loads its menu extras ([more](../../internals/events-and-menus.md#status-items-and-menu-extras)).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 36 | u32 | 1 in both samples. It is a byte of the session's state | [mac] |

Our server: provisional. Always 1, because it draws a bar from the start. It has no session state like Big Sur's.

### GetMenuBarUsesRTLLayoutOnDisplayLegacy

`29639` · connection port · request 40 to 168 bytes (80 recorded) · reply 40 bytes · 7 samples (`goal27-mig-status-items`)

Gets whether the menu bar on a display is laid out from right to left.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 36 | u32 | length of the string with its NUL, at most 128 | [binary] |
| request | 40 | str | UUID of the display as text, padded; all F, the main one, in every sample | [mac] |
| reply | 36 | u8 | 0 in every sample | [mac] |

- An empty text, or a display that does not exist, gets 1001. [binary]

Our server: answered. It is `menuBarRTL` in the record of the [bar](#setmenubars) on screen.

### CopySystemStatusBarMetrics

`29700` · connection port · request 24 bytes · reply 56 bytes · 11 samples (`goal27-mig-status-items`)

Gets the displays that have a status bar and the appearances that items are to be drawn for on each.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | ool | binary plist, the same 226 bytes in every sample | [mac] |
| reply | 52 | u32 | byte count | [mac] |

The plist has `activeDisplayIdentifier`, a display's UUID as text, and `displays`, an array of dictionaries with `identifier`, the same kind of text, `appearances`, an array of integers, and `currentAppearance`, an integer. The samples have one display, all F, with appearances [0] and current appearance 0. [mac]

Our server: provisional. Its one display with appearances [0] and current appearance 0, as in the samples.

### SystemStatusBarGetWindowPreferredPosition

`29274` · connection port · request 36 bytes · reply 40 bytes · 13 samples (`goal27-mig-status-items`)

Gets how far from the right end of the bar a status item wants to be. AppKit asks each time the item moved.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | f32 | the position in points, or the largest `f32` for none (8 of 13) | [mac] |

- A window that does not exist or is no status item gets 1001. [binary]

Our server: answered. Any client may ask; Big Sur's also checks a right to the window. [binary]

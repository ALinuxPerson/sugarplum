# Displays, color, Spaces and the menu bar

The [index](../windowserver-mig.md) explains the terms, the tags and what the tables leave out.

## Displays

### GetDisplaySystemState

`32003` · session port · request 40 bytes · reply 56 bytes · 2473 samples

Gets the state of all displays, unless the client's cached copy is current.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u64 | seed of the client's cached state, 0 for none; 8 in 2430 samples, 0 in 43 | [mac] |
| reply | 28 | ool | the state, 2534 bytes; empty when the cached state is current | [mac] |
| reply | 52 | u32 | byte count | [mac] |

- The state is a field-by-field archive with no alignment: `u32`, the seed as `u64` at byte 4, four `u32`, the display count at byte 0x20, then each display with its modes. [binary] The other fields are not decoded.
- A client that never got a full state asks again on every use. [binary]

Our server: recorded. The reference VM's 2534 bytes (one 1280×800 display) with our seed, or empty when the seed matches. [#110](https://github.com/ALinuxPerson/sugarplum/issues/110).

### DisplayChangedSeedCheckValidity

`29672` · connection port · request 36 bytes · reply 40 bytes · 52 samples

Asks whether the display configuration is still the one with this seed.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display-changed seed, 4 in every sample | [mac] |
| reply | 36 | u8 | 1 if still current (every sample) | [mac] |

Our server: recorded. Compares with our seed, which is fixed at the recorded 4. [#119](https://github.com/ALinuxPerson/sugarplum/issues/119).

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

Our server: recorded. The four constants. [#113](https://github.com/ALinuxPerson/sugarplum/issues/113).

### CopyManagedDisplayForWindow

`29571` · connection port · request 36 bytes · reply 52 bytes · 8 samples

Gets the managed display that a window is on. The name says what it does; the samples show no display. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u8[16] | display identifier, all 0xff in every sample | [mac] |

Our server: recorded. All 0xff. [#118](https://github.com/ALinuxPerson/sugarplum/issues/118).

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

Our server: provisional. Three zeroed pages. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

### GetRealtimeDisplayInfoShmem

`29807` · session port · request 24 bytes · reply 40 bytes · 34 samples

Gets the shared page of realtime display info. [Shared pages](formats.md#shared-pages).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| reply | 28 | port | memory entry (`MOVE_SEND`) | [mac] |

Our server: provisional. A zeroed page. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

### GetRealtimeDisplayDataShmemPort

`29703` · connection port · request 36 bytes · reply 40 bytes · 1235 samples

Gets the shared page of one display's realtime data. [Shared pages](formats.md#shared-pages).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | display id, 0x5b81c5c0 in every sample | [mac] |
| reply | 28 | port | memory entry (`COPY_SEND`) | [mac] |

Our server: provisional. A zeroed page. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

## Color

### CopyColorSpace

`29854` · session port · request 36 bytes · reply 56 bytes · 50 samples

Gets the color space that was registered under an id.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | color space id: 0x7ba06ee3 in 34 samples, 0xdf7d28d9 in 16 | [mac] |
| reply | 28 | ool | binary plist: an ICC profile (3834 bytes) for 0x7ba06ee3, the name `kCGColorSpaceSRGB` (61 bytes) for 0xdf7d28d9 | [mac] |
| reply | 52 | u32 | byte count | [mac] |

Our server: recorded. The two recorded plists, and what clients gave [RegisterColorSpace](#registercolorspace). Any other id gets -304. [#112](https://github.com/ALinuxPerson/sugarplum/issues/112).

### RegisterColorSpace

`29853` · session port · request 56 bytes · reply 40 bytes · 8 samples

Registers a color space and gets its id. The server keeps one list for all clients. [binary]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist, 3834 bytes in every sample: the plist [CopyColorSpace](#copycolorspace) returns | [mac] |
| request | 52 | u32 | byte count | [mac] |
| reply | 36 | u32 | color space id, 0x7ba06ee3 in every sample; never 0 | [binary] |

- How the id is derived is [not known](../../internals/windowserver-mig.md#smaller-routines).

Our server: answered. The recorded plists keep their ids; any other gets a small id of our own, which is provisional ([#108](https://github.com/ALinuxPerson/sugarplum/issues/108)). At most 64 color spaces and 1 MiB for the session, never freed. A plist it cannot read, or one past a limit, gets 1000.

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

Our server: answered. From the state that the Dock reported to our server.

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
| request | 32 | u32 | mask, 0x80007 in every sample | [mac] |
| reply | 28 | ool | `u64` Space ids | [mac] |
| reply | 52 | u32 | **number of ids**, 1 in every sample (for 8 bytes) | [mac] |

Our server: answered. All Spaces, whatever the mask.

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

Our server: answered. Ignores the mask, so a request with mask 0x40007 gets a Space where Big Sur sent none.

### EnsureSpaceSwitchToActiveProcess

`29650` · connection port · request 24 bytes · one-way, no reply · 8 samples

By the name, switches to a Space that shows the active app. [inferred] No arguments.

Our server: provisional. Does nothing. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

## Menu bar

### SetMenuBars

`29490` · connection port · request 112 bytes · one-way, no reply · 42 samples

Describes the app's menu bar to the server. Mostly not decoded.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | 116 bytes: the app's two menu bar window ids at bytes 0 and 12, the display id at byte 28, the rest unknown | [mac] |
| request | 52 | u32 | 1 in every sample; unknown | [mac] |
| request | 56 | u32[3] | 0 in every sample; unknown | [mac] |
| request | 68 | u32[3] | 0xffffffff in every sample; unknown | [mac] |
| request | 80 | u32 | 0 in every sample; unknown | [mac] |
| request | 84 | f32 | 0.4392 (112/255) in every sample; unknown | [mac] |
| request | 88 | f32 | 0.9608 (245/255) in every sample; unknown | [mac] |
| request | 92 | f32 | 1.0 in every sample; unknown | [mac] |
| request | 96 | u32[3] | 0 in every sample; unknown | [mac] |
| request | 108 | u32 | 1 in every sample; unknown | [mac] |

Our server: acknowledged. Nothing is kept, so the menu bar stays empty. [#108](https://github.com/ALinuxPerson/sugarplum/issues/108).

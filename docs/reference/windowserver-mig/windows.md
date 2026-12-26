# Windows

The [index](../windowserver-mig.md) explains the terms, the tags and what the tables leave out.

Our server treats a window id the same way in every routine here, unless the entry says otherwise. A window that does not exist gets status 1000. A `Get` routine and [WindowIsOrderedIn](#windowisorderedin) answer for any window; every other routine gets -304 for a window that the sender may not change. It may change its own, and the [universal owner](connections.md#setuniversalowner) those of its process.

## Creation and attributes

### CreateWindow

`29463` · connection port · request 76 bytes · reply 68 bytes · 80 samples

Makes a window. It is not on screen until it is ordered in.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | initial shape, a [region](formats.md#regions) | [mac] |
| request | 52 | u32 | backing type: 2 in 48 samples, 5 in 32; the stub takes 2, 3 and 5 | [binary] |
| request | 56 | u32 | byte count of the region | [mac] |
| request | 60 | u32 | flags: 0x94 in 40 samples, 0 in 32, 0x20d in 8. Not decoded | [mac] |
| request | 64 | u64 | window tags, 0 in every sample | [binary] |
| request | 72 | u32 | 0 in every sample; goes to the window's layer backing | [binary] |
| reply | 28 | port | memory entry of the window's state page (`MOVE_SEND`), 0x28 bytes; its first word is a [backing generation](formats.md#window-backing) | [binary] |
| reply | 48 | u32 | window id | [mac] |
| reply | 52 | u32 | connection id of the owner | [mac] |
| reply | 56 | u32 | 0x30007 in every sample; unknown | [mac] |
| reply | 60 | u32 | 1 in every sample; unknown | [mac] |
| reply | 64 | u32 | color space id, 0xdf7d28d9 in every sample of `paired`, 0 for Dock's 3 windows in `goal27-mig-dock` and for some in `goal27-mig-status-items`; the rule is not known | [mac] |

- Flags, backing type and shape go together: 0x94 with type 2 and 1280×24, 0x20d with type 2 and 1×1, 0 with type 5 and an empty region. [mac]
- Errors: 1000 for a region that is missing or malformed, 1001 for another backing type. [binary]

Our server: recorded. The window, its id and its owner are real; 0x30007, 1 and the color space are constants. Flags 0x94 give the window alpha, any other value does not. The state page is zeroed and writable by the client. [#114](https://github.com/SugarplumProject/sugarplum/issues/114).

### TerminateWindow

`29205` · connection port · request 36 bytes · one-way, no reply · 24 samples

Releases a window: it leaves the screen, and what the server keeps for it goes.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |

- The status is 0 also for a window that does not exist or that the sender may not release; then nothing happens. [binary]

Our server: answered. Releases a window of the sender's, with its state page, backing and structural regions, and tells the process's presenter that it is gone.

### GetWindowOwner

`29270` · connection port · request 36 bytes · reply 48 bytes · 812 samples

Gets the connection that owns a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u32 | connection id of the owner | [mac] |
| reply | 40 | u32 | the caller's access bits: 0x10000 if the window's sharing state is 1, 0x30000 if it is 2, combined with the result of one more call that is not read yet. 0x10000 in every sample | [binary] |
| reply | 44 | u32 | the window's sharing state, or 0 if the caller may not capture the screen (`_WSAuditTrailerIsScreenCaptureAllowed`). 1 in every sample | [binary] |

- The owner is the connection the window really belongs to (`_WSGetSharedWindow`), not the front app as in [FindWindow](events.md#findwindow). [binary] The menu bar, window 3, has owner 0, as have the server's other windows 2, 4 and 6, with the same two words after it. [mac]
- Window 0xffffffff got status 1000 in all 8 samples. [mac] A caller with no access bits gets 1000 too, unless a flag on its connection is set. [binary]

Our server: recorded. The owner is real, and 0 for the menu bar; the other two words are constants. Left to do: keep a sharing state per window, derive the access bits from it, and refuse a caller without access. [#117](https://github.com/SugarplumProject/sugarplum/issues/117).

### GetWindowRightHolder

`29216` · connection port · request 40 bytes · reply 40 bytes · 81 samples

Gets the connection that has a right to a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | which right: 1 in 17 samples, 4 in 64, or 2 | [binary] |
| reply | 36 | u32 | connection id of the holder | [mac] |

- Right 1 is the owner's. Rights 2 and 4 each have a holder of their own in the window's record, and are the owner's when it is empty. What 2 and 4 allow, and what sets their holders, is not understood. [binary]
- In every sample with an answer the holder is the owner, whether the owner itself asks or another connection. [mac]
- A window that does not exist and any other right get 1000. [binary] All 8 samples with 1000 are an app that asks for right 1 to a window it has just closed with [TerminateWindow](#terminatewindow). [mac]
- The menu bar, window 3, has no holder of its own: `_WSWindowResolveActivationDependentOwnership` answers the front app's connection, as in [FindWindow](events.md#findwindow) and unlike [GetWindowOwner](#getwindowowner). [binary] The one sample for window 3 came from an app and names its own connection. [mac]

Our server: answered. The owner has every right, and the front app those of the menu bar. No right can be given to another connection yet.

### GetWindowDepth

`29222` · connection port · request 36 bytes · reply 40 bytes · 48 samples

Gets a window's depth.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u32 | depth, 4 in every sample; the unit is unknown | [mac] |

Our server: recorded. The constant 4. [#115](https://github.com/SugarplumProject/sugarplum/issues/115).

### SetWindowResolution

`29479` · connection port · request 40 bytes · one-way, no reply · 80 samples

Sets the number of pixels per point of a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | f32 | resolution, 1.0 in every sample | [mac] |

Our server: answered.

### GetWindowResolution

`29480` · connection port · request 36 bytes · reply 40 bytes · 40 samples

Gets the number of pixels per point of a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | f32 | resolution, 1.0 in every sample | [mac] |

Our server: answered.

### SetWindowHasAlpha

`29261` · connection port · request 40 bytes · one-way, no reply · 8 samples

Sets whether a window has an alpha channel.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | 1 for alpha (every sample) | [mac] |

Our server: answered.

### GetWindowHasAlpha

`29262` · connection port · request 36 bytes · reply 40 bytes · 48 samples

Gets whether a window has an alpha channel.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u8 | 1 in 40 samples, 0 in 8 | [mac] |

Our server: answered.

### SetWindowListAlpha

`29241` · connection port · request 44 bytes · no samples · no reply port in our runs [run]

Sets how opaque a window is, at once or over a time. TextEdit sends it. [run]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [binary] |
| request | 36 | f32 | opacity; the server takes less than 0 as 0 and more than 1 as 1 | [binary] |
| request | 40 | f32 | how long the change takes in seconds, 0 for at once | [binary] |

- At once ends a fade that is running. Otherwise the window fades from the opacity it has now. [binary]
- A window that does not exist, or that the sender has no right to, is passed over. [binary]

Our server: answered. The fade has the curve of a menu that closes [inferred]. A number that is not one is refused. The opacity stays when the window is ordered out and in again.

### SetWindowIsOneShot

`29256` · connection port · request 40 bytes · one-way, no reply · 8 samples

Sets the one-shot attribute, by the name AppKit's `NSWindow` attribute of that name. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | flag | [mac] |

Our server: stored. No effect.

### SetWindowColorProfile

`29452` · connection port · request 40 bytes · one-way, no reply · 8 samples

Sets a window's color space.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | color space id from [RegisterColorSpace](displays-and-spaces.md#registercolorspace), 0x7ba06ee3 in every sample | [mac] |

Our server: stored. Returned by [GetWindowColorProfile](#getwindowcolorprofile); colors are not converted.

### GetWindowColorProfile

`29453` · connection port · request 36 bytes · reply 40 bytes · 32 samples

Gets a window's color space.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u32 | color space id, 0xdf7d28d9 (sRGB) in every sample | [mac] |

Our server: stored. The id that was set, or 0xdf7d28d9.

### SetWindowProperty

`29248` · connection port · request 68 to 196 bytes (84 to 92 recorded) · one-way, no reply · 96 samples

Sets a named property of a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist of the value | [mac] |
| request | 52 | u32 | window id | [mac] |
| request | 56 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 60 | u32 | length of the key with its NUL, at most 128 | [binary] |
| request | 64 | str | key, padded | [mac] |
| request | after | u32 | byte count of the plist | [mac] |

- Keys: `kCGSWindowTitle` (a string), `SpacesUnmovable`, `SetsCursorInBackground` and `CaptureOnlyEventRegion` (booleans). [mac]

Our server: stored. The title, `FadeOnOrderOut` and `FadeDuration` also take effect. At most 256 properties per window, 2048 per connection and 4096 bytes each, which bounds the title too.

### DeleteWindowProperty

`29249` · connection port · request 44 to 172 bytes (68 recorded) · one-way, no reply · 16 samples

Removes a named property of a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 40 | u32 | length of the key with its NUL, at most 128 | [binary] |
| request | 44 | str | key, padded: `kCGSActiveWindowLevel` or `kCGSInactiveWindowLevel` | [mac] |

Our server: stored. Deleting the title or a fade key restores its default.

### SetWindowListTags

`29247` · connection port · request 48 to 4144 bytes (52 recorded) · one-way, no reply · 436 samples

Sets or clears tag bits on a list of windows.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | number of windows, 1 in every sample; the stub takes 0 to 1024 | [binary] |
| request | 36 | u32[] | window ids | [mac] |
| request | after | u64 | tag bits, low word first | [mac] |
| request | after | u32 | 0 to set (232 samples), 1 to clear (204) | [mac] |

- With no windows the stub answers 0 and changes nothing. [binary]
- Bits 15, 16, 19, 20 and 21 decide how a click activates the app; [`WindowTags`](../../../crates/models/src/window.rs) names them. [binary] The other bits are not decoded here.

Our server: answered. Changes the windows that the sender owns and skips the rest; status 1000 if the list names windows and it owns none.

### GetWindowTags

`29246` · connection port · request 36 bytes · reply 44 bytes · 208 samples

Gets a window's tag bits.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u64 | tag bits, low word first | [mac] |

Our server: answered.

### PackagesSetWindowConstraints

`29607` · connection port · request 84 bytes · one-way, no reply · 44 samples

Sets size limits of a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | f64 | minimum width | [inferred] |
| request | 44 | f64 | minimum height | [inferred] |
| request | 52 | f64 | maximum width (100000 or the largest double when unlimited) | [inferred] |
| request | 60 | f64 | maximum height | [inferred] |
| request | 68 | f64 | current width | [inferred] |
| request | 76 | f64 | current height | [inferred] |

- Example: 220, 170, 100000, 100000, 232, 321 for a 232×321 window. [mac]

Our server: stored. No effect.

### PackagesEnableWindowOcclusionNotifications

`29471` · connection port · request 40 bytes · reply 40 bytes · 32 samples

Turns on notifications about a window being covered. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | 1 to turn on (every sample) | [mac] |
| reply | 36 | u8 | 0 in every sample; probably whether the window is covered now | [inferred] |

Our server: stored. Replies 0; no notification is sent yet.

### WindowSetTrustedForObscuring

`29679` · connection port · request 40 bytes · one-way, no reply · 2 samples (`goal27-mig-dock`)

Says that a window may cover others without counting as something that hides them [inferred].

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u8 | 1 in every sample | [mac] |

- Status 1001 for a window that does not exist, and 1002 for a process without the entitlement. [binary]

Our server: stored. No effect.

## Shadow and appearance

### SetWindowShadowParametersWithStretch

`29450` · connection port · request 64 bytes · one-way, no reply · 8 samples

Sets a window's shadow.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32[6] | 0 in every sample; unknown | [mac] |
| request | 60 | u32 | 4 in every sample; unknown | [mac] |

Our server: stored. No effect.

### WindowSetShadowProperties

`29224` · connection port · request 60 bytes · one-way, no reply · 32 samples

Sets a window's shadow from a dictionary.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | binary plist: `com.apple.WindowShadow…` keys for density, radius, rim and vertical offset (236, 1118 or 1140 bytes) | [mac] |
| request | 52 | u32 | window id | [mac] |
| request | 56 | u32 | byte count | [mac] |

Our server: stored. No effect.

### WindowSetActiveShadowLegacy

`29644` · connection port · request 40 bytes · one-way, no reply · 68 samples

Chooses the active or the inactive shadow. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | flag | [mac] |

Our server: stored. No effect.

### SetWindowHasKeyAppearance

`29378` · connection port · request 40 bytes · one-way, no reply · 60 samples

Tells the server whether a window looks like the key window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | flag: 1 in 32 samples, 0 in 28 | [mac] |

Our server: stored. No effect.

### SetWindowHasMainAppearance

`29379` · connection port · request 40 bytes · one-way, no reply · 48 samples

Tells the server whether a window looks like the main window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | flag: 1 in 24 samples, 0 in 24 | [mac] |

Our server: stored. No effect.

### SetWindowCornerMask

`29227` · connection port · request 104 bytes · one-way, no reply · 16 samples

Sets the mask that rounds a window's corners.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | mask, one byte per pixel (529, 644 or 1452 bytes) | [inferred] |
| request | 52 | u32 | window id | [mac] |
| request | 56 | u32 | byte count, equal to width times height | [mac] |
| request | 60 | u32 | mask width: 23, 28 or 66 | [inferred] |
| request | 64 | u32 | mask height: 23, 23 or 22 | [inferred] |
| request | 68 | u32 | 15 in every sample; probably one bit per corner | [inferred] |
| request | 72 | f64 | x of the part that stretches, as a fraction of the width | [inferred] |
| request | 80 | f64 | y of that part | [inferred] |
| request | 88 | f64 | width of that part | [inferred] |
| request | 96 | f64 | height of that part | [inferred] |

- Example: 23×23 with 10/23, 10/23, 3/23, 3/23. [mac]

Our server: stored. No effect.

## Geometry and regions

### ShapeWindow

`29442` · connection port · request 88 bytes · reply 36 bytes, status only · 92 samples

Sets a window's size and shape. The region is in window coordinates, and the window's origin stays. [Details](../../internals/windowserver-mig.md#window-geometry-on-the-wire).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | shape, a [region](formats.md#regions) | [mac] |
| request | 44 | ool | a second region, empty in every sample | [mac] |
| request | 68 | u32 | window id | [mac] |
| request | 72 | u32 | 5 in 84 samples, 1 in 8; unknown | [mac] |
| request | 76 | u32 | 1 in 84 samples, 0 in 8, together with the word before; unknown | [mac] |
| request | 80 | u32 | byte count of the first region | [mac] |
| request | 84 | u32 | byte count of the second region | [mac] |

Our server: answered. The size becomes the region's bounds. A size that does not fit the desktop's coordinates gets -304.

### MoveWindowOnMatchingDisplayChangedSeed

`29207` · connection port · request 48 bytes · one-way, no reply · 76 samples

Moves a window, unless the display configuration changed since the client worked out the position.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | i32 | x on the desktop, points | [mac] |
| request | 40 | i32 | y on the desktop, points | [mac] |
| request | 44 | u32 | display-changed seed, 4 in every sample | [mac] |

Our server: answered. Moves the window only if the seed is current.

### GetWindowShapeBounds

`29259` · connection port · request 36 bytes · reply 52 bytes · 207 samples

Gets a window's frame on the desktop.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | i32 | x, points | [mac] |
| reply | 40 | i32 | y, points | [mac] |
| reply | 44 | i32 | width, points | [mac] |
| reply | 48 | i32 | height, points | [mac] |

Our server: answered.

### GetWindowTransform

`29234` · connection port · request 40 bytes · reply 64 bytes · 4 samples

Gets the transform from desktop points to a window's own points.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | which transform: 0x7fffff00, in every sample, is the window's main one; any other value is the placement of a transform that [SetWindowTransform](#setwindowtransform) stored for the window. `SLSGetWindowTransform` always sends 0 | [binary] |
| reply | 36 | u32 | the options of the stored transform, `options & 0xfeffffff`; 0 for the main one, in every sample, and when none is stored | [binary] |
| reply | 40 | f32 × 6 | the transform, as a `CGAffineTransform`: a, b, c, d, tx, ty | [mac] |

- For a placement with no transform stored under it the reply is the identity. [binary]
- At rest the main one is the translation by minus the window's origin: 1, 0, 0, 1, -118, -54 in 3 samples, for a window whose [bounds](#getwindowshapebounds) start at 118, 54 in the same recording. [mac]
- The other sample was taken while the window opened with a scale. It is that translation followed by the transform that [SetWindowTransform](#setwindowtransform) had set just before: a scale of 11.815763, and -4563.279 = 11.815763 × -118 - 3169.019 for x, the same way for y. [mac]

Our server: answered, from the window's origin and its stored transforms, for any window and with the identity for the menu bar, window 3.

### SetWindowTransform

`29233` · connection port · request 68 bytes · one-way, no reply · 92 samples

Draws a window scaled, moved or turned, without changing its frame. AppKit animates TextEdit's window with it when the window opens. [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | i32 | placement: which of the window's transforms this is, and its place among them. 0x8000000 for the animation of a window that opens, 0x8000001 for a slide | [mac] |
| request | 36 | u32 | options, 0 in every sample. Bits 0x1, 0x4 and 0x4000000 do something, not understood | [binary] |
| request | 40 | u32 | window id | [mac] |
| request | 44 | f32 × 6 | the transform, as a `CGAffineTransform`: a, b, c, d, tx, ty | [mac] |

- The transform is the inverse of what is drawn. It takes a point of the picture to the point of the window that is shown there, both from the top left corner of the frame. The opening animation starts at a scale of 1000 with -292707 and -237762: the window at a thousandth of its size, about its centre. [mac]
- The window has one transform for each placement. The server applies them in ascending order of the placement, as a signed number, after the translation by minus the window's origin. [GetWindowTransform](#getwindowtransform) returns that product as the main transform. [binary]
- The identity removes the transform, and is how each animation ends. [binary]
- A transform whose determinant is 0 or not finite, or whose translation is not finite, is logged as a singular matrix and changes nothing. [binary]

Our server: answered. The window is drawn at the scale and place that its transforms give together. It is at least one pixel. If they turn, shear or mirror it, it is drawn as if it had none. Events, [FindWindow](events.md#findwindow), moves and the window lists go by the frame [inferred]. The options are kept and not used, and a window keeps at most 16 transforms, a limit we chose.

### GetWindowSnappingRects2

`29264` · connection port · request 52 bytes · reply 96 bytes and 40 for each rectangle, 32 for each display (208 recorded) · 4 samples

Gets what a window can snap to while it is resized. AppKit asks when a live resize starts.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id of the window that is resized | [mac] |
| request | 36 | u64 | the most rectangles to send, 32 in every sample; the server sends at most 1024 | [binary] |
| request | 44 | u64 | the most displays to send, 4 in every sample; the server sends at most 1024 | [binary] |
| reply | 36 | u32 | number of rectangles, 2 in every sample | [mac] |
| reply | 40 | f64[4][] | the rectangles, front to back: x, y, width, height on the desktop. Calculator's window, then the Dock | [mac] |
| reply | after | u32 | number of edge words, the same | [mac] |
| reply | after | u64[] | the edges of each rectangle to snap to: 1 left, 2 top, 4 right, 8 bottom [inferred]; 15 in every sample | [mac] |
| reply | after | u64 | number of rectangles there are, with those above the limit | [binary] |
| reply | after | u32 | number of displays, 1 in every sample | [mac] |
| reply | after | f64[4][] | the displays' frames | [mac] |
| reply | after | u64 | number of displays there are | [binary] |
| reply | after | f64[4] | the frame of the window asked about | [mac] |

- The windows are those on screen, except the one asked about, from level 0 up to its level, with an opacity of at least 0.2. [binary]
- A window that other windows of the list cover is left out. One that is partly covered gives the rectangles that can be seen, with only the edges that can be seen. [binary]
- Also left out are the windows of the same movement group, and those whose app set the property `SLWindowDisallowSnappingTargetKey`. [binary]
- The Dock's rectangle comes last, if it is wider and taller than 4 points. [binary]
- A window that does not exist gets status 0, no rectangles, the displays, and a frame whose bits are all 1. [binary]

Our server: answered. It sends the whole frame, with all its edges, of a window that is partly covered, and leaves one out only if a single window in front covers it. It ignores movement groups and that property.

### SetWindowOpaqueShape

`29225` · connection port · request 60 bytes · one-way, no reply · 172 samples

Names the part of a window that is opaque.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | [region](formats.md#regions) in window coordinates; empty in 124 of 172 samples | [mac] |
| request | 52 | u32 | window id | [mac] |
| request | 56 | u32 | byte count | [mac] |

Our server: stored. Drawing does not use it.

### SetWindowEventShape

`29425` · connection port · request 60 bytes · one-way, no reply · 56 samples

Names the part of a window that takes events.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | [region](formats.md#regions) in window coordinates; 4 points larger than the window on each side where decoded, and 0 bytes in 4 samples | [mac] |
| request | 52 | u32 | window id | [mac] |
| request | 56 | u32 | byte count | [mac] |

Our server: stored. Event routing does not use it.

### SetWindowRegionInline

`29462` · connection port · request 48 to 16560 bytes (100 to 292 recorded) · one-way, no reply · 221 samples

Sets a named region of a window. The region is inline, not out of line.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 40 | u32 | length of the name with its NUL, at most 128 | [binary] |
| request | 44 | str | name, padded: `kPkgDragRegion`, `kPkgButtonRegion` or `kPkgActivationRegion` | [mac] |
| request | after | u32 | byte count of the region, at most 0x4000 | [binary] |
| request | after | bytes | [region](formats.md#regions) in window coordinates | [mac] |

Our server: stored. At most 64 per window. Event routing does not use it.

### DeleteWindowRegion

`29355` · connection port · request 44 to 172 bytes (60 to 72 recorded) · one-way, no reply · 447 samples

Removes a named region of a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | the string's offset word, 0 in every sample; the stub does not read it | [binary] |
| request | 40 | u32 | length of the name with its NUL, at most 128 | [binary] |
| request | 44 | str | name, padded: the names of [SetWindowRegionInline](#setwindowregioninline), or `kCGSSpecialCommandRegion` | [mac] |

Our server: stored. Removes the stored region.

## Level and ordering

### SetWindowLevel

`29212` · connection port · request 40 bytes · one-way, no reply · 8 samples

Sets a window's level. The window moves to the top of its new level; a level it already has changes nothing ([ordering](../../internals/events-and-menus.md#ordering-on-real-macos)). [mac]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | i32 | level, 24 in every sample | [mac] |

Our server: answered, and the window moves as on Big Sur.

### GetWindowLevel

`29213` · connection port · request 36 bytes · reply 40 bytes · 283 samples

Gets a window's level.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | i32 | level: 0, 20, 23, 24, 25, 2147483630, -2147483603, -2147483624 and -2147483626 recorded | [mac] |

- The menu bar, window 3, has level 24. [mac]
- This is the window's own level, also while a system level ([TransactionCommitAsync](#transactioncommitasync)) is in its place. [binary]

Our server: answered, the menu bar included. [GetWindowOwner](#getwindowowner), [GetWindowRightHolder](#getwindowrightholder) and [GetWindowTransform](#getwindowtransform) answer for window 3 too; the other routines here take it for a window that does not exist.

### WindowIsOrderedIn

`29511` · connection port · request 36 bytes · reply 40 bytes · 331 samples

Gets whether a window is ordered in.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u8 | 1 if ordered in | [mac] |

Our server: answered. A window that is fading out counts as not ordered in.

### OrderFrontConditionally

`29369` · connection port · request 52 bytes · one-way, no reply · 20 samples

Brings a window to the front, unless a newer ordering happened since the given time. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | psn, high word | [mac] |
| request | 36 | u32 | psn, low word | [mac] |
| request | 40 | u32 | window id | [mac] |
| request | 44 | u64 | event time in nanoseconds, or 0 (15 of 20 samples) | [mac] |

Our server: answered. Always brings the window to the front, whatever the time.

### OrderWindow

`29210` · connection port · request 44 bytes · reply 36 bytes, status only · 5 samples (`goal27-mig-menu3`)

Orders one window in or out. Calculator closes a menu with it.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | i32 | order mode: 0 out (every sample), 1 above, -1 below, 2 on top; [others are refused](../../internals/events-and-menus.md#ordering-on-real-macos) | [mac] |
| request | 40 | u32 | the window it is placed against, 0 for none (every sample) | [binary] |

- A window that does not exist, or that the sender may not order, gets 1000. [binary]
- If the connection has a certain transaction open, the order is put in it instead. [binary]
- Before it orders a menu out, the app sets the window's properties `FadeOnOrderOut` and `FadeDuration`, and orders the window out twice about 240 ms apart. [mac]

Our server: answered, by the same code as TransactionCommitAsync. Only the owner may order a window, a mode that does not exist gets 1001, and an ordered-out window fades if its properties ask for it. An order is never put in an open transaction.

### DoDeferredOrdering

`29368` · connection port · request 68 bytes · one-way, no reply · 29 samples

Finishes the ordering that a click on an inactive window put off. [inferred] [How WindowServer decides](../../internals/windowserver-mig.md#smaller-routines).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | psn, high word | [mac] |
| request | 36 | u32 | psn, low word | [mac] |
| request | 40 | u32 | force flag, 0 in every sample | [binary] |
| request | 44 | u32 | activate flag: 1 in 14 samples, 0 in 15 | [binary] |
| request | 48 | u32 | window id | [mac] |
| request | 52 | u64 | event time | [binary] |
| request | 60 | u32 | event number, 0 in every sample | [binary] |
| request | 64 | u32 | activation number; 0 exactly when the activate flag is 0 | [binary] |

Our server: answered. Completes the click that is pending on the window, if the sender owns it. The two flags, the time and the numbers are logged and not acted on.

### BlockWindowOrdering

`29367` · connection port · request 36 bytes · reply 40 bytes · 2 samples (`goal27-mig-menu3`)

Asks whether orderings are still to come. [inferred]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | i32 | a number the server compares with a counter of the session; 0 in every sample | [binary] |
| reply | 36 | i32 | 1 if the counter is below the number, and then two flags for pending orderings are cleared; otherwise 0 (every sample) | [binary] |

Our server: provisional. Always 0: it has no such counter. A number other than 0 is logged at debug.

### TransactionCommitAsync

`29629` · connection port · request 60 to 16444 bytes (68 to 120 recorded) · one-way, no reply · 84 samples, 6 in `goal27-mig-dock` and 29 in `goal27-mig-status-items`

Applies a list of operations on windows as one step ([how AppKit uses it](../../internals/events-and-menus.md#window-levels-and-ordering-through-transactions)).

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | the list, if it is not in the message; empty in every sample | [binary] |
| request | 52 | u32 | byte count of the list in the message, at most 0x4000 | [binary] |
| request | 56 | u8[] | the list, padded to 4 bytes | [binary] |
| request | after | u32 | byte count of the out-of-line list | [binary] |

- The list is in one of the two places. With both or neither the status is 1001. [binary]
- An operation is an opcode byte and its operands. 0xff ends the list, and so do the end of the data, an opcode of 0 or above 0x3d, and an operand that is cut short. What was read before that is applied. [binary]
- A packed integer is a tag byte and then as many bytes as its high nibble says, most significant first. The low bit of the tag is the sign: the value starts from all ones instead of 0. So `00` is 0, `01` is -1 and `10 47` is 0x47. [binary]
- A packed `f32` or `f64` is a packed integer if it is whole. Otherwise it is the tag 0x48 or 0x88 and then the number's own 4 or 8 bytes, least significant first. [binary] In the samples 283 is `20 01 1b`, and the largest `f32` is `48 ff ff 7f 7f`. [mac]
- A text is one byte for its encoding, a `u32` count of units and the units: 1 is UTF-16, whose unit is 2 bytes, 2 is UTF-8, and 0 is no text, without a count. Any other first byte, a count of 0 or a text that is cut short ends the list. [binary] Every sample is UTF-8. [mac]

Our server: answered. Applies the operations below as one step. An operation on a window that the sender may not change or with a mode that does not exist is skipped. Any other opcode cannot be skipped, because its operands are not known: the list ends there, with one warning in the log for each opcode. A packed integer of more than 8 bytes ends the list too.

| Opcode | Operation | Operands |
| --- | --- | --- |
| 0x01 | order a window | packed window id, mode in one signed byte, packed id of the window it is placed against |
| 0x02 | order a window with its group | the same |
| 0x06 | set a window's level | packed window id, packed level |
| 0x13 | set a window's system level, which takes the place of its level until it is cleared; only in `goal27-mig-dock`, for the app switcher | packed window id, packed level |
| 0x16 | reset a window | packed window id |
| 0x3a | make a window a status item, or change how it is one | see [Status items](#status-items) |
| 0x3c | the window is a status item no more; in no recording | packed window id |
| 0x3d | highlight a status item while its menu is open | packed window id, then x, y, width and height as packed `f64`s, in the window's coordinates: (-2, 0) and 4 points wider than the window when it opens, all 0 when it closes |

The opcodes are [binary] and the recorded lists use no others. [mac] 0x3b, which registers a copy of an item for another display, is one of those that are not read.

#### Status items

The operands of 0x3a (`SLSTransactionSystemStatusBarRegisterSortedWindow`), in order:

| Type | Meaning | Tag |
| --- | --- | --- |
| packed | window id | [mac] |
| packed | priority, an `i32`: 1000 for most items, `i32::MAX` - 10 for the clock and - 30 for Control Center | [mac] |
| text | UUID of the display, all F in every sample, or no text | [mac] |
| packed | flags: 0x2 the owner is not told when the item is shown or hidden, 0x40 an item with a preferred position counts as priority 1000. 0x51 or 0x11 in every sample; 0x1 and 0x10 are not understood | [binary] |
| packed | index, an `i32`: after how many of the items that have one it is inserted. Negative for none | [binary] |
| packed `f32` | preferred position: points from the right end of the bar, or the largest `f32` for none | [mac] |
| packed | appearance, 0 in every sample | [mac] |

What the server does with them is in [Status items and menu extras](../../internals/events-and-menus.md#status-items-and-menu-extras).

Our server: 0x3a and 0x3c are applied, and the app is told of its item's place by [events](formats.md#status-item-events). The display of an item is not looked at, because there is one. 0x3d changes nothing: it says which part of an item is highlighted while its menu is open, and this server draws no highlight there.

### ReorderWindows

`29380` · connection port · request 24 bytes · one-way, no reply · 6 samples

By the name, applies pending reordering. [inferred] No arguments.

Our server: provisional. Does nothing. [#108](https://github.com/SugarplumProject/sugarplum/issues/108).

### GetWindowMovementGroup

`29387` · connection port · request 36 bytes · reply 56 bytes · 218 samples

Gets the windows that are attached to a window and move with it.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 28 | ool | `u32` window ids | [mac] |
| reply | 52 | u32 | byte count: 0 in 206 samples, 4 in 12 | [mac] |

- Only the windows attached to this one itself, in the order they were added, and not the window or those attached further down. [binary] After a client [added](#addwindowtowindowmovementgroup) window 0x4b to 0x49, asking about 0x49 gave 0x4b. [mac]

Our server: answered.

### AddWindowToWindowMovementGroup

`29390` · connection port · request 40 bytes · one-way, no reply · 24 samples, and 2 in `goal27-mig-status-items`

Attaches a window to a parent, with which it moves from then on. AppKit sends it for child windows and for the menu of a status item.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | id of the parent | [mac] |
| request | 36 | u32 | id of the window to attach | [mac] |

- The sender needs rights to both windows; otherwise nothing happens. A window has one parent, and a new one takes the place of the old one. [binary]
- A window that gets its first parent gets tag bit 7 (`0x80`), and loses it with its last. [binary]
- The group moves when the server moves the parent itself: while the user drags it, or when a status item gets another place in the bar. A move that an app asks for ([MoveWindowOnMatchingDisplayChangedSeed](#movewindowonmatchingdisplaychangedseed)) moves the one window, and `SLSMoveWindowWithGroup`, a transaction with operation 0x15, moves the group. [binary]
- When a window goes, those attached to it are attached to its own parent, if it has one. [binary] An ordering group only comes apart.

Our server: answered. A window cannot be attached to itself or to one below it. The group follows a status item that moves; the server does not drag windows, and does not read operation 0x15.

### RemoveWindowFromWindowMovementGroup

`29391` · connection port · request 40 bytes · one-way, no reply · 16 samples

Detaches a window from its parent.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | id of the parent | [mac] |
| request | 36 | u32 | id of the window to detach | [mac] |

- Nothing happens if the window has another parent or none. [binary]
- Big Sur also takes the window out of the Spaces that it was in because of its parent. [binary]

Our server: answered. The window's Spaces stay as they are.

### ClearWindowMovementGroup

`29389` · connection port · request 36 bytes · one-way, no reply · in no recording

Detaches every window that is attached to this one. [binary]

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [binary] |

Our server: answered.

### GetWindowOrderingGroup

`29388` · connection port · request 36 bytes · reply 56 bytes · 88 samples, and 12 in `goal27-mig-status-items`

Gets the windows that are ordered together with a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 28 | ool | `u32` window ids, the whole group from top to bottom | [mac] |
| reply | 52 | u32 | byte count; 0 for a window with no group | [mac] |

- It is the whole group whichever window of it is asked about: with 0x47 and 0x48 attached above 0x3f, asking about 0x48 gave 0x48, 0x47, 0x3f. With 0x49 above 0x3f and 0x4b above 0x49, asking about 0x4b gave 0x4b, 0x49, 0x3f. [mac]

Our server: answered.

### AddWindowToWindowOrderingGroup

`29393` · connection port · request 44 bytes · one-way, no reply · 28 samples

Attaches a window to a parent, with which it is ordered from then on.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | id of the window to attach | [mac] |
| request | 36 | i32 | 1 above the parent (every sample), -1 below it | [inferred] |
| request | 40 | u32 | id of the parent | [mac] |

Our server: answered. Both windows must be the sender's.

### RemoveWindowFromWindowOrderingGroup

`29394` · connection port · request 36 bytes · one-way, no reply · 60 samples, and 4 in `goal27-mig-status-items`

Detaches a window from its parent.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |

- Clients also send it for a window that has no parent. [mac]

Our server: answered. The window must be the sender's.

### GetOnScreenWindowCount

`29268` · connection port · request 36 bytes · reply 40 bytes · 96 samples

Counts the windows that are ordered in.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | connection id, or 0 for all connections | [binary] |
| reply | 36 | u32 | count; 0 for an unknown connection | [binary] |

- Counts of 0 (52 samples), 2 (36) and 3 (8) were recorded. [mac]

Our server: answered.

### GetWindowListWithTags

`29266` · connection port · request 60 bytes · reply 44 bytes and 4 for each window · 44 samples

Lists windows by owner and tag bits. In the recordings each one follows a [GetOnScreenWindowCount](#getonscreenwindowcount), whose count it passes as the maximum.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | connection id, or 0 for all connections | [binary] |
| request | 36 | u32 | the most windows to return; the server returns at most 0x400 | [binary] |
| request | 40 | bool | 1 for windows on screen, 0 for the others only; 1 in every sample | [binary] |
| request | 44 | u64 | tag mask: at least one of these bits must be set, or 0 for any window; 0 in every sample | [binary] |
| request | 52 | u64 | tag mask: at least one of these bits must be clear, or 0 for any window; 0 in every sample | [binary] |
| reply | 36 | u32 | number of windows | [binary] |
| reply | 40 | u32[] | window ids, front to back | [mac] |
| reply | after the ids | u32 | the number of windows again | [binary] |

- The windows on screen come front to back: a child window is ahead of its parent, in the order [GetWindowOrderingGroup](#getwindoworderinggroup) gives. [mac] The order of the others is not known.
- The number never exceeds the maximum, so a client cannot tell that windows were left out. [binary]

Our server: answered.

### CopyWindowsWithOptionsAndTags

`29526` · connection port · request 80 bytes · reply 56 bytes · 50 samples

Lists the windows of some Spaces, front to back.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | `u64` Space ids, one in every sample; with none, every Space | [binary] |
| request | 52 | u32 | keep only windows of this connection, 0 for all; the sender in every sample | [mac] |
| request | 56 | u32 | number of Spaces | [binary] |
| request | 60 | u32 | options, below; 0x2a2 or 0x282 | [binary] |
| request | 64 | u64 | tag bits of which a window must have one, 0 for no test (every sample) | [binary] |
| request | 72 | u64 | tag bits of which a window must have none, 0 for no test (every sample) | [binary] |
| reply | 28 | ool | `u32` window ids | [mac] |
| reply | 52 | u32 | **number of ids** | [mac] |

- Space ids that do not exist are skipped. If none of those sent exists, the status is 1001. [binary]
- A window at the level of the desktop icons is listed if and only if option 0x20 is set, whatever its tags. [binary]
- A window is sticky if it has tag bit 11 and not 42, or if it has 44. The server also follows the parent of a window with tag bit 7, and has a rule for windows at the desktop levels. [binary]

Our server: answered. Not modelled: the parent of a window with tag bit 7 (and so option 0x8), the rule for the desktop levels, and option 0x4. A connection has every right on its own windows and none on others.

| Option | Meaning |
| --- | --- |
| 0x1 | also windows that are not ordered in |
| 0x2 | also sticky windows |
| 0x4 | also one more kind of window that is not ordered in; unknown which |
| 0x8 | also the parent of a window with tag bit 7 |
| 0x10 | also windows with tag bit 36 |
| 0x20 | also windows at the level of the desktop icons |
| 0x40, 0x80, 0x100 | keep the windows on which the connection has this right, instead of those it owns |
| 0x200 | also windows with tag bit 44, which also need 0x2 |
| 0x400 | a window must have all bits of the first mask, not one |
| 0x800 | a window is dropped if it has all bits of the second mask, not one |
| 0x80000000 | windows with tag bit 49 need no owner or right |

The options are [binary].

## Surfaces

A surface is a layer of a window that shows something of its own, such as what CoreAnimation draws in a context. Dock draws all of its windows with one. [mac] The [internals note](../../internals/skylight-windows.md) has the client's side.

### AddSurface

`29290` · connection port · request 36 bytes · reply 40 bytes · 7 samples (`goal27-mig-dock`)

Gives a window another surface.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 36 | u32 | surface id: 0x1009, then one more for each new surface of any connection | [mac] |

- Status 1000 for a window that does not exist or that the sender may not change. The window's owner may, and so may the [universal owner](connections.md#setuniversalowner). [binary]
- The server takes the id from IOKit (`IOAccelCreateAccelID`). It is unique among the surfaces that exist, but a number is used again after its surface is gone. [binary]
- The new surface is the first of the window's list. It is not ordered in, has the opacity 1 and shows nothing. [binary]

Our server: stored. Its numbers start at 1 and are never used twice. A window has at most 64 surfaces, and one more gets 1000. The server draws no surface.

### RemoveSurface

`29291` · connection port · request 40 bytes · reply 36 bytes, status only · no samples

Removes a surface.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [binary] |
| request | 36 | u32 | surface id | [binary] |

- Status 1000 for a window the sender may not change, and 0 for a surface that the window does not have. [binary]

Our server: stored.

### RemoveAllSurfaces

`29292` · connection port · request 36 bytes · reply 36 bytes, status only · no samples

Removes every surface of a window.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [binary] |

- Status 1000 for a window the sender may not change. [binary]

Our server: stored.

### BindSurface

`29293` · connection port · request 52 bytes · reply 36 bytes, status only · 7 samples (`goal27-mig-dock`)

Says what a surface shows.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | surface id | [mac] |
| request | 40 | u32 | what the id at 48 is: 0 nothing (ends a binding), 1 a window, 2 a display, 4 a `CAContext`; 4 in every sample | [binary] |
| request | 44 | u32 | flags, 0 in every sample; unknown | [mac] |
| request | 48 | u32 | the id: of a `CAContext`, its `contextId` | [mac] |

- Status 1000 for a window the sender may not change. [binary]
- Status 1001 for a surface that the window does not have, for kind 3, and for a window (kind 1) that does not exist. 1004 for a window of the wrong type. A kind above 4 is status 0 and changes nothing. [binary]
- Binding the context that is already bound, with the same flags, changes nothing. [binary]

Our server: stored, with the statuses above, except that it takes any display, any context and a window of any type.

### OrderSurface

`29295` · connection port · request 48 bytes · one-way, no reply · 7 samples (`goal27-mig-dock`)

Puts a surface above or below another of its window, or takes it out.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | surface id | [mac] |
| request | 40 | i32 | place: 1 above, -1 below, 0 out; 1 in every sample | [binary] |
| request | 44 | u32 | surface id that the place is relative to, 0 for all; 0 in every sample | [binary] |

- The status is 0 whatever the server makes of it. [binary] Nothing changes for another place, or for a relative surface that is not ordered in. [binary]

Our server: stored.

### ShapeSurfaceInline

`29300` · connection port · request 60 to 16444 bytes (60 recorded) · one-way, no reply · 7 samples (`goal27-mig-dock`)

Sets where a surface is in its window. `SLSSetSurfaceBounds` and `SLSSetSurfaceShape` send it.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | surface id | [mac] |
| request | 40 | i32[4] | x, y, width, height, in points from the top left of the window | [mac] |
| request | 56 | u32 | byte count of the shape, at most 0x4000; 0 in every sample | [binary] |
| request | 60 | u8[] | the shape, a [region](formats.md#regions) padded to 4 bytes; none for all of the bounds | [binary] |

- Status 1000 for bytes that are not a region, and 0 for a window the sender may not change. [binary]

Our server: stored, without the shape: the surface fills its bounds.

### SetSurfaceOpacity

`29304` · connection port · request 44 bytes · one-way, no reply · 7 samples (`goal27-mig-dock`)

Says whether a surface is opaque.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| request | 36 | u32 | surface id | [mac] |
| request | 40 | u8 | 1 opaque, 0 not; 0 in every sample | [mac] |

- The status is 0 whatever the server makes of it. [binary]

Our server: stored.

### SetSurfaceResolution

`29481` · connection port · request 44 bytes · one-way, no reply · no samples; Dock sends it to our server on a display with a scale of 2 [run]

Says how many pixels of a surface make a point.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [binary] |
| request | 36 | u32 | surface id | [binary] |
| request | 40 | f32 | resolution; 0 is for 1 | [binary] |

- A value that is not from 1 to 16 changes nothing, and `SLSSetSurfaceResolution` does not send one, except 0. [binary]
- The status is 0 whatever the server makes of it. [binary]

Our server: stored. No effect: the readback library draws a surface at its window's resolution.

## Backing

[Window backing](formats.md#window-backing) describes how these four routines fit together.

### GetWindowBackingInfo

`29283` · connection port · request 36 bytes · reply 40 bytes · 48 samples

Gets the page that holds a window's backing generation.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 28 | port | memory entry (`MOVE_SEND`); the client maps it read-only and reads one `u32` | [binary] |

- A window that does not exist gets 1000. [binary]

Our server: answered. Makes a 4096-byte page on first use; the generation starts at 1. Only the owner gets it, otherwise 1000: the port handle belongs to the owner's connection.

### GetWindowBackingPort

`29284` · connection port · request 36 bytes · reply 64 bytes · 96 samples

Gets a window's pixels.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |
| reply | 28 | port | memory entry of the pixels (`MOVE_SEND`), mapped read-write | [binary] |
| reply | 48 | u64 | size in bytes, 0x1e000 in every sample; the high word was always 0 | [inferred] |
| reply | 56 | u32 | bytes per row, 0x1400 in every sample | [mac] |
| reply | 60 | u8 | whether the window has alpha, 1 in every sample | [binary] |

- 0x1400 × 24 is 0x1e000: every sample is a 1280×24 menu bar window with 4 bytes per pixel. [mac]
- The caller must be allowed to write to the window; otherwise it gets 1000. [binary]

Our server: answered. Makes the memory on first use and again after the pixel size changes, in whole pages. Only the owner gets it. At most 16 MiB for a window and 64 MiB for a connection; past that, or for a window without a size, 1000.

### SynchronizeWindowBackingStore

`29286` · connection port · request 36 bytes · reply 36 bytes, status only · 960 samples

Waits until the display is done with a window's backing, before the client draws.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 32 | u32 | window id | [mac] |

- The status is 0 even for a window that does not exist. [binary]

Our server: answered. Replies at once: the relay has copied the rows of earlier flushes before it passes the reply on.

### FlushRegion

`29281` · connection port · request 60 bytes · one-way, no reply · 58 samples

Shows what the client drew in a window's backing.

| | Offset | Type | Meaning | Tag |
| --- | --- | --- | --- | --- |
| request | 28 | ool | [region](formats.md#regions) in window coordinates; empty means the whole window | [binary] |
| request | 52 | u32 | window id | [mac] |
| request | 56 | u32 | byte count, 36 in every sample | [mac] |

Our server: answered. Copies the rows that the region covers and publishes them as the window's frame. Ignored for a window the sender does not own, that has no backing, or whose frames come from the readback library. Whether the client scales the region at a resolution above 1 is not known, so the rows cover both readings.

# WindowServer's Mach protocol: reference

How to read and answer the Mach messages that Apple's SkyLight sends to WindowServer. Use it to look up one routine: its id, port, layout, how sure we are, and what our server does with it. How we found things out, and how the parts work together, is in the [internals note](../internals/windowserver-mig.md).

Build: Big Sur `20G1443`, Intel `x86_64`. Written December 22, 2026. "Our server" describes the commit this file is part of.

- [Terms and tags](#terms-and-tags)
- [Wire rules](#wire-rules)
- [Shared formats](windowserver-mig/formats.md): regions, property lists, connecting, wakeup, event stream, shared pages, window backing
- Routines: [sessions, connections and processes](windowserver-mig/connections.md), [windows](windowserver-mig/windows.md), [displays, color, Spaces and the menu bar](windowserver-mig/displays-and-spaces.md), [events and input](windowserver-mig/events.md)
- [Routines by id](#routines-by-id)
- [Recorded but not typed](#recorded-but-not-typed)
- [Known unknowns](#known-unknowns)
- [Keeping this current](#keeping-this-current)

## Terms and tags

The tags are those of the [internals notes](../internals/README.md):

- **[mac]** seen on the Big Sur reference VM.
- **[binary]** read from Apple's binary.
- **[run]** seen in one of our runs, on Darling.
- **[inferred]** our conclusion, not checked. A meaning taken only from a routine's name is inferred.

A tag in a table covers the meaning in that row. Offsets, types and the sample counts come from the recordings.

**Samples** are requests in the four recordings of the `paired` scenario (`goal27-mig-paired`, `-2`, `-3` and `-nohost`, December 21, 2026): 24,450 requests of 155 routines. "Every sample" means these. A few routines are only in a fifth one, `goal27-mig-menu3` (December 23, 2026: Calculator's View menu opened and closed three times by mouse), a sixth one, `goal27-mig-dock` (December 25, 2026: Dock restarted twice, an app launched and another activated from it, and the app switcher opened with Command-Tab), or a seventh one, `goal27-mig-status-items` (December 25, 2026: SystemUIServer and ControlCenter restarted, and the menus of their items opened), and there "every sample" means that one; their sample count names it. The recordings cover one scenario on one VM with a 1280×800 display and no GPU, so a constant here may vary elsewhere.

A routine is **typed** when [`sugarplum-skylight-protocol`](../../crates/skylight-protocol/meta/src/lib.rs) decodes its request. "Our server" starts with one of these words:

| Word | Meaning |
| --- | --- |
| answered | Acts on the request, or answers from the server's own state or a fixed value we chose. |
| recorded | Answers, at least in part, with values copied from a recording. Each has an issue under [#109](https://github.com/SugarplumProject/sugarplum/issues/109). |
| stored | Keeps what was sent. The entry says if anything uses it. |
| provisional | Answers with a stand-in, such as a zeroed page or an empty list ([#108](https://github.com/SugarplumProject/sugarplum/issues/108)). |
| unhandled | Not typed, or typed and not acted on yet. The request gets -303, and the server logs the first one of each id. |

The server's log uses its own labels for some of these: a recorded answer is logged as `answered` or `provisional`. To list the gaps, search for the word: `grep -rn "Our server: provisional" docs/reference`.

## Wire rules

These hold for every routine, and the entries do not repeat them. The code is [`message.rs`](../../crates/skylight-protocol/base/src/message.rs) and [`body.rs`](../../crates/skylight-protocol/base/src/body.rs).

### Ports and ids

An id belongs to a subsystem, and each subsystem is served on one port. [`20G1443.tsv`](../../config/skylight-mig/20G1443.tsv) lists all 660 routines with their ids, sizes and whether they are complex.

| Subsystem | Ids | Port |
| --- | --- | --- |
| `CGXRendezvous` | 29000–29034 | service, `com.apple.windowserver.active`; also accepted on the session port |
| `CGXServices` | 29200–29733 | connection, one per `NewConnectionPort` |
| `CGXWindowServer` | 29800–29863 | session, from `GetSessionPort` |
| `WSXServicesRelocated` | 30000–30028 | connection |
| `WSXServerRelocated` | 32000–32007 | session |
| `CGYEventTap`, `CGYSpinControl` | 1–2 | callbacks into a client |

The port is [mac] for the routines in the recordings and [inferred] for the others. Requests on a connection port do not name the connection: the port does.

### Message layout

All integers are little-endian. Offsets are from the start of the message. [mac]

| Offset | Type | Meaning |
| --- | --- | --- |
| 0 | u32 | header bits; `0x80000000` marks a complex message, which has descriptors |
| 4 | u32 | size, without the trailer |
| 8 | u32 | remote port |
| 12 | u32 | local port |
| 16 | u32 | voucher, 0 in every sample |
| 20 | i32 | id; a reply's id is the request's plus 100 |
| 24 | | simple message: NDR record (8 bytes), then the arguments from 32 |
| 24 | u32 | complex message: number of descriptors. They start at 28, then come the NDR record and the arguments |

The NDR record is `00 00 00 00 01 00 00 00`. A message with no arguments ends without one: a bare request is 24 bytes, and a reply with one port and nothing else is 40.

An inline string is an offset word, a length that counts the NUL, and the bytes padded to 4. The length is at most 128 (`NewConnectionPort`: 1024). The string must have a NUL and ends at the first one, and the offset word is never read. A request with a string or an array is exactly as long as its fields. The stub answers -304 to anything else. [binary] The stub also takes a NUL from the fields after the string; our server does not.

| Descriptor | Size | Fields |
| --- | --- | --- |
| port | 12 | name @0, padding @4, disposition (`u8`) @10, kind 0 (`u8`) @11 |
| ool, out-of-line memory | 16 | address (`u64`) @0, deallocate (`u8`) @8, copy option (`u8`) @9, padding @10, kind 1 (`u8`) @11, size @12 |

Port dispositions are 17 `MOVE_SEND`, 19 `COPY_SEND` and 20 `MAKE_SEND`. Out-of-line memory is sent with copy option 1 (virtual copy). An empty region has address 0 and size 0. [mac]

A request with descriptors is refused by these rules, in this order. All 28 typed routines that take descriptors follow them. [binary]

1. -304 if the message is not complex, has another number of descriptors than the routine takes, or has the wrong size.
2. -300 if a descriptor is of another kind: not `ool`, or not a port sent with `MOVE_SEND`.
3. -300 if the size of an `ool` is not the count in the body. The count is in bytes, except for [CopySpacesForWindows](windowserver-mig/displays-and-spaces.md#copyspacesforwindows) and [ReassociateWindowsSpacesByGeometry](windowserver-mig/displays-and-spaces.md#reassociatewindowsspacesbygeometry) (windows of 4 bytes), [AddWindowsToSpaces](windowserver-mig/displays-and-spaces.md#addwindowstospaces) (the same, and Spaces of 8 bytes), [ShowSpaces](windowserver-mig/displays-and-spaces.md#showspaces) and [CopyWindowsWithOptionsAndTags](windowserver-mig/windows.md#copywindowswithoptionsandtags) (Spaces of 8 bytes) and [SetMenuBars](windowserver-mig/displays-and-spaces.md#setmenubars) (bars of 116 bytes). Those six divide the size and drop the remainder, so the bytes left over are ignored; our server refuses them for `SetMenuBars`.

What the region holds is checked after that, and the error for it varies.

### Reading an entry

- The first line has the id, the port, the sizes and the number of samples.
- The tables leave out the header, the descriptor count, the NDR record and the status.
- A simple reply has a status (`i32`) at 32, and its values start at 36. "Status only" means that there are no values.
- A reply with descriptors has no status. An error comes as the 36-byte error reply instead. [binary]
- "After" in the offset column means after the string or array above, whose length varies.
- `u8` is one byte, followed by three bytes that are not initialized. Do not compare them.
- `str` is an inline string with its NUL, padded to 4 bytes. `u32[]` is an inline array.
- 64-bit fields are aligned to 4 bytes, not 8.

### Replies and errors

- A **one-way** request has no reply port (header bits `0x1100`). A request that wants a reply has `0x1112`. The same routine always did the same. [mac]
- The error reply is 36 bytes: header, NDR record, and the code at 32. [mac]

| Code | Name | When |
| --- | --- | --- |
| 0 | success | |
| -300 | `MIG_TYPE_ERROR` | a descriptor of the wrong kind, disposition or size [binary] |
| -303 | `MIG_BAD_ID` | no such routine; also what our server says for an untyped one |
| -304 | `MIG_BAD_ARGUMENTS` | wrong size or shape [binary]; in our server also a request the sender may not make |
| -308 | `MIG_SERVER_DIED` | our relay cannot reach the server |
| 1000 | `kCGErrorFailure` | for example, a window that does not exist [mac] |
| 1001 | `kCGErrorIllegalArgument` | for example, an unknown backing type [binary] |
| 1002 | `kCGErrorInvalidConnection` | for example, a connection that does not exist [binary] |
| 1007 | `kCGErrorRangeCheck` | for example, a hot key id that is too high, or one that is not registered [binary] |
| 1008 | `kCGErrorTypeCheck` | for example, a structural region of an unknown type [binary] |
| 1010 | `kCGErrorInvalidOperation` | for example, a Space that does not exist [binary] |
| 1011 | `kCGErrorNoneAvailable` | a special key that another process has [binary] |
| -600 | `procNotFound` | for example, an app that cannot be asked to hide [binary]; in our server also an unknown process |
| -50 | `paramErr` | our server: a process of another connection |

## Routines by id

The 185 routines that are typed. All but nine of them are in the recordings, eight only in `goal27-mig-menu3`, 19 only in `goal27-mig-dock` and nine only in `goal27-mig-status-items`. RemoveSurface, RemoveAllSurfaces and ClearWindowMovementGroup are known from the binary, and the other six from the binary and from our runs: GetNextToFrontProcess with Dock and other apps, SetWindowListAlpha and ConnectionSetSpinning with TextEdit, ManagedDisplaySetRoleWindow and TrackingRegionSetForceConfig with Finder, SetSurfaceResolution with Dock.

| Id | Routine |
| --- | --- |
| 29000 | [GetCoreGraphicsServerVersion](windowserver-mig/connections.md#getcoregraphicsserverversion) |
| 29004 | [SessionDeathWatchPort](windowserver-mig/connections.md#sessiondeathwatchport) |
| 29010 | [GetSessionPort](windowserver-mig/connections.md#getsessionport) |
| 29016 | [CopySessionClientDictionary](windowserver-mig/connections.md#copysessionclientdictionary) |
| 29201 | [SetUniversalOwner](windowserver-mig/connections.md#setuniversalowner) |
| 29205 | [TerminateWindow](windowserver-mig/windows.md#terminatewindow) |
| 29207 | [MoveWindowOnMatchingDisplayChangedSeed](windowserver-mig/windows.md#movewindowonmatchingdisplaychangedseed) |
| 29210 | [OrderWindow](windowserver-mig/windows.md#orderwindow) |
| 29212 | [SetWindowLevel](windowserver-mig/windows.md#setwindowlevel) |
| 29213 | [GetWindowLevel](windowserver-mig/windows.md#getwindowlevel) |
| 29214 | [FindWindow](windowserver-mig/events.md#findwindow) |
| 29216 | [GetWindowRightHolder](windowserver-mig/windows.md#getwindowrightholder) |
| 29222 | [GetWindowDepth](windowserver-mig/windows.md#getwindowdepth) |
| 29224 | [WindowSetShadowProperties](windowserver-mig/windows.md#windowsetshadowproperties) |
| 29225 | [SetWindowOpaqueShape](windowserver-mig/windows.md#setwindowopaqueshape) |
| 29227 | [SetWindowCornerMask](windowserver-mig/windows.md#setwindowcornermask) |
| 29233 | [SetWindowTransform](windowserver-mig/windows.md#setwindowtransform) |
| 29234 | [GetWindowTransform](windowserver-mig/windows.md#getwindowtransform) |
| 29236 | [DisableUpdateForConnection](windowserver-mig/connections.md#disableupdateforconnection) |
| 29238 | [ReenableUpdateForConnectionSync](windowserver-mig/connections.md#reenableupdateforconnectionsync) |
| 29241 | [SetWindowListAlpha](windowserver-mig/windows.md#setwindowlistalpha) |
| 29246 | [GetWindowTags](windowserver-mig/windows.md#getwindowtags) |
| 29247 | [SetWindowListTags](windowserver-mig/windows.md#setwindowlisttags) |
| 29248 | [SetWindowProperty](windowserver-mig/windows.md#setwindowproperty) |
| 29249 | [DeleteWindowProperty](windowserver-mig/windows.md#deletewindowproperty) |
| 29251 | [SetWindowEventMask](windowserver-mig/events.md#setwindoweventmask) |
| 29253 | [SetBackgroundEventMaskAndShape](windowserver-mig/events.md#setbackgroundeventmaskandshape) |
| 29255 | [SetEventCapture](windowserver-mig/events.md#seteventcapture) |
| 29256 | [SetWindowIsOneShot](windowserver-mig/windows.md#setwindowisoneshot) |
| 29259 | [GetWindowShapeBounds](windowserver-mig/windows.md#getwindowshapebounds) |
| 29261 | [SetWindowHasAlpha](windowserver-mig/windows.md#setwindowhasalpha) |
| 29262 | [GetWindowHasAlpha](windowserver-mig/windows.md#getwindowhasalpha) |
| 29264 | [GetWindowSnappingRects2](windowserver-mig/windows.md#getwindowsnappingrects2) |
| 29266 | [GetWindowListWithTags](windowserver-mig/windows.md#getwindowlistwithtags) |
| 29268 | [GetOnScreenWindowCount](windowserver-mig/windows.md#getonscreenwindowcount) |
| 29270 | [GetWindowOwner](windowserver-mig/windows.md#getwindowowner) |
| 29274 | [SystemStatusBarGetWindowPreferredPosition](windowserver-mig/displays-and-spaces.md#systemstatusbargetwindowpreferredposition) |
| 29281 | [FlushRegion](windowserver-mig/windows.md#flushregion) |
| 29283 | [GetWindowBackingInfo](windowserver-mig/windows.md#getwindowbackinginfo) |
| 29284 | [GetWindowBackingPort](windowserver-mig/windows.md#getwindowbackingport) |
| 29286 | [SynchronizeWindowBackingStore](windowserver-mig/windows.md#synchronizewindowbackingstore) |
| 29288 | [SetMouseFocusWindow](windowserver-mig/events.md#setmousefocuswindow) |
| 29290 | [AddSurface](windowserver-mig/windows.md#addsurface) |
| 29291 | [RemoveSurface](windowserver-mig/windows.md#removesurface) |
| 29292 | [RemoveAllSurfaces](windowserver-mig/windows.md#removeallsurfaces) |
| 29293 | [BindSurface](windowserver-mig/windows.md#bindsurface) |
| 29295 | [OrderSurface](windowserver-mig/windows.md#ordersurface) |
| 29300 | [ShapeSurfaceInline](windowserver-mig/windows.md#shapesurfaceinline) |
| 29304 | [SetSurfaceOpacity](windowserver-mig/windows.md#setsurfaceopacity) |
| 29317 | [GetPortStreamOutofline](windowserver-mig/events.md#getportstreamoutofline) |
| 29318 | [SetFrontProcess](windowserver-mig/connections.md#setfrontprocess) |
| 29319 | [SetNotifications](windowserver-mig/connections.md#setnotifications) |
| 29322 | [PostBroadcastNotification](windowserver-mig/events.md#postbroadcastnotification) |
| 29327 | [ForceWaitCursorActive](windowserver-mig/events.md#forcewaitcursoractive) |
| 29328 | [SetRegisteredCursor](windowserver-mig/events.md#setregisteredcursor) |
| 29329 | [IsCursorRegistered](windowserver-mig/events.md#iscursorregistered) |
| 29335 | [GetCursorScale](windowserver-mig/events.md#getcursorscale) |
| 29337 | [StealKeyFocusReturningID](windowserver-mig/connections.md#stealkeyfocusreturningid) |
| 29338 | [ReleaseKeyFocusWithID](windowserver-mig/connections.md#releasekeyfocuswithid) |
| 29339 | [GetKeyFocusProcess](windowserver-mig/connections.md#getkeyfocusprocess) |
| 29341 | [CompleteServiceReq](windowserver-mig/connections.md#completeservicereq) |
| 29343 | [AppShowHideOp](windowserver-mig/connections.md#appshowhideop) |
| 29344 | [RegisterForKey](windowserver-mig/events.md#registerforkey) |
| 29348 | [ExitSpecialKeyMode](windowserver-mig/events.md#exitspecialkeymode) |
| 29349 | [GetNextToFrontProcess](windowserver-mig/connections.md#getnexttofrontprocess) |
| 29351 | [SetAuxConn](windowserver-mig/connections.md#setauxconn) |
| 29355 | [DeleteWindowRegion](windowserver-mig/windows.md#deletewindowregion) |
| 29367 | [BlockWindowOrdering](windowserver-mig/windows.md#blockwindowordering) |
| 29368 | [DoDeferredOrdering](windowserver-mig/windows.md#dodeferredordering) |
| 29369 | [OrderFrontConditionally](windowserver-mig/windows.md#orderfrontconditionally) |
| 29370 | [MenuBarExists](windowserver-mig/displays-and-spaces.md#menubarexists) |
| 29374 | [GetMenuBarAutohideEnabled](windowserver-mig/displays-and-spaces.md#getmenubarautohideenabled) |
| 29376 | [GetAppearanceTheme](windowserver-mig/displays-and-spaces.md#getappearancetheme) |
| 29378 | [SetWindowHasKeyAppearance](windowserver-mig/windows.md#setwindowhaskeyappearance) |
| 29379 | [SetWindowHasMainAppearance](windowserver-mig/windows.md#setwindowhasmainappearance) |
| 29380 | [ReorderWindows](windowserver-mig/windows.md#reorderwindows) |
| 29381 | [SetConnectionProperty](windowserver-mig/connections.md#setconnectionproperty) |
| 29382 | [GetConnectionProperty](windowserver-mig/connections.md#getconnectionproperty) |
| 29387 | [GetWindowMovementGroup](windowserver-mig/windows.md#getwindowmovementgroup) |
| 29388 | [GetWindowOrderingGroup](windowserver-mig/windows.md#getwindoworderinggroup) |
| 29389 | [ClearWindowMovementGroup](windowserver-mig/windows.md#clearwindowmovementgroup) |
| 29390 | [AddWindowToWindowMovementGroup](windowserver-mig/windows.md#addwindowtowindowmovementgroup) |
| 29391 | [RemoveWindowFromWindowMovementGroup](windowserver-mig/windows.md#removewindowfromwindowmovementgroup) |
| 29393 | [AddWindowToWindowOrderingGroup](windowserver-mig/windows.md#addwindowtowindoworderinggroup) |
| 29394 | [RemoveWindowFromWindowOrderingGroup](windowserver-mig/windows.md#removewindowfromwindoworderinggroup) |
| 29400 | [SetHotKey](windowserver-mig/events.md#sethotkey) |
| 29403 | [RemoveHotKey](windowserver-mig/events.md#removehotkey) |
| 29407 | [EventAppUnresponsiveStatus](windowserver-mig/connections.md#eventappunresponsivestatus) |
| 29408 | [CoalesceEventsInMask](windowserver-mig/events.md#coalesceeventsinmask) |
| 29409 | [SetSymbolicHotKeyWithOption](windowserver-mig/events.md#setsymbolichotkeywithoption) |
| 29410 | [SetGlobalHotKeyOperatingMode](windowserver-mig/events.md#setglobalhotkeyoperatingmode) |
| 29425 | [SetWindowEventShape](windowserver-mig/windows.md#setwindoweventshape) |
| 29426 | [SetKeyTranslationTable](windowserver-mig/events.md#setkeytranslationtable) |
| 29440 | [SetNotificationConnectionForWorkspaces](windowserver-mig/displays-and-spaces.md#setnotificationconnectionforworkspaces) |
| 29442 | [ShapeWindow](windowserver-mig/windows.md#shapewindow) |
| 29446 | [SetDockRectWithReason](windowserver-mig/displays-and-spaces.md#setdockrectwithreason) |
| 29447 | [GetDockRectWithReason](windowserver-mig/displays-and-spaces.md#getdockrectwithreason) |
| 29448 | [DequeueHideOrShowServiceReq](windowserver-mig/connections.md#dequeuehideorshowservicereq) |
| 29450 | [SetWindowShadowParametersWithStretch](windowserver-mig/windows.md#setwindowshadowparameterswithstretch) |
| 29451 | [SetGestureEventSubmask](windowserver-mig/events.md#setgestureeventsubmask) |
| 29452 | [SetWindowColorProfile](windowserver-mig/windows.md#setwindowcolorprofile) |
| 29453 | [GetWindowColorProfile](windowserver-mig/windows.md#getwindowcolorprofile) |
| 29456 | [SetPreferencesForWorkspaces](windowserver-mig/displays-and-spaces.md#setpreferencesforworkspaces) |
| 29462 | [SetWindowRegionInline](windowserver-mig/windows.md#setwindowregioninline) |
| 29463 | [CreateWindow](windowserver-mig/windows.md#createwindow) |
| 29470 | [PackagesEnableConnectionOcclusionNotifications](windowserver-mig/connections.md#packagesenableconnectionocclusionnotifications) |
| 29471 | [PackagesEnableWindowOcclusionNotifications](windowserver-mig/windows.md#packagesenablewindowocclusionnotifications) |
| 29472 | [PackagesEnableConnectionWindowModificationNotifications](windowserver-mig/connections.md#packagesenableconnectionwindowmodificationnotifications) |
| 29479 | [SetWindowResolution](windowserver-mig/windows.md#setwindowresolution) |
| 29480 | [GetWindowResolution](windowserver-mig/windows.md#getwindowresolution) |
| 29481 | [SetSurfaceResolution](windowserver-mig/windows.md#setsurfaceresolution) |
| 29483 | [CreateApplication](windowserver-mig/connections.md#createapplication) |
| 29490 | [SetMenuBars](windowserver-mig/displays-and-spaces.md#setmenubars) |
| 29493 | [RegisterCursorImages](windowserver-mig/events.md#registercursorimages) |
| 29511 | [WindowIsOrderedIn](windowserver-mig/windows.md#windowisorderedin) |
| 29519 | [AddWindowsToSpaces](windowserver-mig/displays-and-spaces.md#addwindowstospaces) |
| 29522 | [ShowSpaces](windowserver-mig/displays-and-spaces.md#showspaces) |
| 29524 | [CopySpaces](windowserver-mig/displays-and-spaces.md#copyspaces) |
| 29525 | [CopySpacesForWindows](windowserver-mig/displays-and-spaces.md#copyspacesforwindows) |
| 29526 | [CopyWindowsWithOptionsAndTags](windowserver-mig/windows.md#copywindowswithoptionsandtags) |
| 29528 | [SpaceCreate](windowserver-mig/displays-and-spaces.md#spacecreate) |
| 29529 | [SpaceDestroy](windowserver-mig/displays-and-spaces.md#spacedestroy) |
| 29533 | [SpaceCopyName](windowserver-mig/displays-and-spaces.md#spacecopyname) |
| 29535 | [SpaceGetType](windowserver-mig/displays-and-spaces.md#spacegettype) |
| 29555 | [GetSpaceManagementMode](windowserver-mig/displays-and-spaces.md#getspacemanagementmode) |
| 29556 | [CopyManagedDisplaySpaces](windowserver-mig/displays-and-spaces.md#copymanageddisplayspaces) |
| 29558 | [ManagedDisplayGetCurrentSpace](windowserver-mig/displays-and-spaces.md#manageddisplaygetcurrentspace) |
| 29562 | [SpaceCopyManagedShape](windowserver-mig/displays-and-spaces.md#spacecopymanagedshape) |
| 29566 | [CopyActiveMenuBarDisplayIdentifier](windowserver-mig/displays-and-spaces.md#copyactivemenubardisplayidentifier) |
| 29567 | [SetActiveMenuBarDisplayIdentifier](windowserver-mig/displays-and-spaces.md#setactivemenubardisplayidentifier) |
| 29568 | [GetRevealedMenuBarBounds](windowserver-mig/displays-and-spaces.md#getrevealedmenubarbounds) |
| 29571 | [CopyManagedDisplayForWindow](windowserver-mig/displays-and-spaces.md#copymanageddisplayforwindow) |
| 29573 | [ManagedDisplayCurrentSpaceAllowsWindow](windowserver-mig/displays-and-spaces.md#manageddisplaycurrentspaceallowswindow) |
| 29575 | [ReassociateWindowsSpacesByGeometry](windowserver-mig/displays-and-spaces.md#reassociatewindowsspacesbygeometry) |
| 29577 | [ManagedDisplaySetRoleWindow](windowserver-mig/displays-and-spaces.md#manageddisplaysetrolewindow) |
| 29578 | [SetProcessNotifyInterests](windowserver-mig/connections.md#setprocessnotifyinterests) |
| 29579 | [SetConnectionNotifyInterests](windowserver-mig/connections.md#setconnectionnotifyinterests) |
| 29582 | [ConnectionSetSpinning](windowserver-mig/connections.md#connectionsetspinning) |
| 29588 | [ServerMightHaveAcceleration](windowserver-mig/displays-and-spaces.md#servermighthaveacceleration) |
| 29592 | [SetPressureConfigurationOverride](windowserver-mig/events.md#setpressureconfigurationoverride) |
| 29593 | [AddStructuralRegionOfType](windowserver-mig/events.md#addstructuralregionoftype) |
| 29594 | [RemoveStructuralRegion](windowserver-mig/events.md#removestructuralregion) |
| 29595 | [StructuralRegionSetShape](windowserver-mig/events.md#structuralregionsetshape) |
| 29598 | [StructuralRegionSetEventMask](windowserver-mig/events.md#structuralregionseteventmask) |
| 29599 | [StructuralRegionSetClippedByWindow](windowserver-mig/events.md#structuralregionsetclippedbywindow) |
| 29601 | [TrackingRegionSetIsEnabled](windowserver-mig/events.md#trackingregionsetisenabled) |
| 29602 | [TrackingRegionSetForceConfig](windowserver-mig/events.md#trackingregionsetforceconfig) |
| 29604 | [WindowRoutingRecordsForScreenLocation](windowserver-mig/events.md#windowroutingrecordsforscreenlocation) |
| 29607 | [PackagesSetWindowConstraints](windowserver-mig/windows.md#packagessetwindowconstraints) |
| 29628 | [InterruptMenuBarReveal](windowserver-mig/displays-and-spaces.md#interruptmenubarreveal) |
| 29629 | [TransactionCommitAsync](windowserver-mig/windows.md#transactioncommitasync) |
| 29639 | [GetMenuBarUsesRTLLayoutOnDisplayLegacy](windowserver-mig/displays-and-spaces.md#getmenubarusesrtllayoutondisplaylegacy) |
| 29641 | [GetSystemUIHasRTLDirection](windowserver-mig/displays-and-spaces.md#getsystemuihasrtldirection) |
| 29644 | [WindowSetActiveShadowLegacy](windowserver-mig/windows.md#windowsetactiveshadowlegacy) |
| 29645 | [ReserveStructuralRegionIDRange](windowserver-mig/events.md#reservestructuralregionidrange) |
| 29650 | [EnsureSpaceSwitchToActiveProcess](windowserver-mig/displays-and-spaces.md#ensurespaceswitchtoactiveprocess) |
| 29655 | [GetDevices](windowserver-mig/events.md#getdevices) |
| 29672 | [DisplayChangedSeedCheckValidity](windowserver-mig/displays-and-spaces.md#displaychangedseedcheckvalidity) |
| 29679 | [WindowSetTrustedForObscuring](windowserver-mig/windows.md#windowsettrustedforobscuring) |
| 29700 | [CopySystemStatusBarMetrics](windowserver-mig/displays-and-spaces.md#copysystemstatusbarmetrics) |
| 29703 | [GetRealtimeDisplayDataShmemPort](windowserver-mig/displays-and-spaces.md#getrealtimedisplaydatashmemport) |
| 29709 | [DisplayGetPresetCount](windowserver-mig/displays-and-spaces.md#displaygetpresetcount) |
| 29719 | [DisplayIsThermallyLimited](windowserver-mig/displays-and-spaces.md#displayisthermallylimited) |
| 29800 | [NewConnectionPort](windowserver-mig/connections.md#newconnectionport) |
| 29801 | [ConnectionGetPIDAndVersion](windowserver-mig/connections.md#connectiongetpidandversion) |
| 29803 | [GetDebugOptions](windowserver-mig/connections.md#getdebugoptions) |
| 29806 | [GetEventShmem](windowserver-mig/events.md#geteventshmem) |
| 29807 | [GetRealtimeDisplayInfoShmem](windowserver-mig/displays-and-spaces.md#getrealtimedisplayinfoshmem) |
| 29810 | [InitialEnableOfDisplayUpdates](windowserver-mig/displays-and-spaces.md#initialenableofdisplayupdates) |
| 29811 | [GetSymbolicHotKeyValue](windowserver-mig/events.md#getsymbolichotkeyvalue) |
| 29813 | [IsSymbolicHotKeyEnabled](windowserver-mig/events.md#issymbolichotkeyenabled) |
| 29814 | [SetSymbolicHotKeyEnabled](windowserver-mig/events.md#setsymbolichotkeyenabled) |
| 29815 | [GetSymbolicHotKeyValuesAndStates](windowserver-mig/events.md#getsymbolichotkeyvaluesandstates) |
| 29817 | [ShowCursor](windowserver-mig/events.md#showcursor) |
| 29818 | [ObscureCursor](windowserver-mig/events.md#obscurecursor) |
| 29822 | [GetSymbolicHotKeyRepresentation](windowserver-mig/events.md#getsymbolichotkeyrepresentation) |
| 29853 | [RegisterColorSpace](windowserver-mig/displays-and-spaces.md#registercolorspace) |
| 29854 | [CopyColorSpace](windowserver-mig/displays-and-spaces.md#copycolorspace) |
| 29863 | [GetWindowServerTimebase](windowserver-mig/connections.md#getwindowservertimebase) |
| 30023 | [DisplayGetRefreshTiming](windowserver-mig/displays-and-spaces.md#displaygetrefreshtiming) |
| 30027 | [CopyDisplayInfoDictionary](windowserver-mig/displays-and-spaces.md#copydisplayinfodictionary) |
| 32003 | [GetDisplaySystemState](windowserver-mig/displays-and-spaces.md#getdisplaysystemstate) |
| 32004 | [ServiceForDisplayNumber](windowserver-mig/displays-and-spaces.md#servicefordisplaynumber) |
| 32005 | [AcceleratorForDisplayNumber](windowserver-mig/displays-and-spaces.md#acceleratorfordisplaynumber) |
| 32006 | [GetDisplayShmem](windowserver-mig/displays-and-spaces.md#getdisplayshmem) |

## Recorded but not typed

15 routines are in the four recordings of `paired`, but our server does not handle them (`unhandled`). `@` marks an offset. Everything here is [mac] unless a cell says otherwise.

| Id | Routine | Port | Samples | Request, reply (bytes) | What is known |
| --- | --- | --- | --- | --- | --- |
| 29003 | CopySessionList | service | 8 | 24, 56 | Binary plist: a list of session dictionaries, each like CopySessionClientDictionary's |
| 29320 | PostEventRecordTo | connection | 8 | 404, 36 | psn @32, byte count 360 @40, then an event in the [event stream](windowserver-mig/formats.md#event-stream) format @44 |
| 29340 | GetTypingFocusProcess | connection | 34 | 24, 40 | Reply: a pid @36 |
| 29386 | SetWindowOriginRelativeToWindow | connection | 24 | 52, one-way | Window id @32, another window id @36, `f32` x and y @40, 0 @48 |
| 29459 | HWCaptureWindowListToIOSurface | connection | 44 | 80, 52 | Request: a count of 1 @64, window id @68, options 0xa00 or 0x30900 @72. Reply: one port (`MOVE_SEND`), a byte 0 @48 |
| 29464 | SetWindowLayerContext | connection | 36 | 40, one-way | Window id @32, layer context id @36. Under Darling the readback library takes this call over in the client ([why](../internals/windowserver-mig.md#layer-contexts-without-a-render-server)) |
| 29563 | CopyPackagesPersistenceDictionary | connection | 8 | 24, 56 | Reply: binary plist (`Management Data`, `Space Properties`), byte count @52 |
| 29633 | WindowSetResizeRegionShape | connection | 4 | 60, one-way | Out-of-line [region](windowserver-mig/formats.md#regions), empty in every sample; window id @52, byte count @56 |
| 29673 | WindowQuery | connection | 16 | 48, 156 to 176 | 2 @32, 0 @36, byte count 4 @40, a packed query @44. Reply: a packed answer; neither is decoded |
| 29825 | PostFilteredEventTapData | session | 514 | 52 to 432, one-way | Sent by the recording probe's event tap. Carries an event in the [event stream](windowserver-mig/formats.md#event-stream) format |
| 29828 | PlaceTap | session | 12 | 68, 44 | One port (`MOVE_SEND`); 1, 0, 0, 1 from 48; the low word of an event mask @64 [inferred]. Reply: tap id @36 |
| 29830 | ReleaseEventTap | session | 8 | 36, 36 | Tap id @32 |
| 29831 | EnableEventTap | session | 12 | 40, 36 | Tap id @32, 1 on or 0 off @36 |
| 29833 | EventTapSendDataProcessedAck | session | 1116 | 44, one-way | Tap id @40 |
| 29841 | CopyWindowDescriptionList | session | 103 | 40, 56 | 1 or 0 @32, 0 @36. Reply: binary plist, a list of dictionaries with the `kCGWindow…` keys; byte count @52 |

One more was seen only when Calculator ran on our server, and is in no recording:

| Id | Routine | Request, largest reply (bytes) | What is known |
| --- | --- | --- | --- |
| 29443 | CreateLayerContext | 24, 52 | Sent only when no render server is registered. The reply has a context id and a port. [binary] The readback library takes the call over in the client ([why](../internals/windowserver-mig.md#layer-contexts-without-a-render-server)). |

## Known unknowns

**Replies copied from recordings.** [#109](https://github.com/SugarplumProject/sugarplum/issues/109) is the central issue. Each sub-issue closes when the server generates the reply and we understand its fields.

| Routine | Issue |
| --- | --- |
| [GetCoreGraphicsServerVersion](windowserver-mig/connections.md#getcoregraphicsserverversion) | [#116](https://github.com/SugarplumProject/sugarplum/issues/116) |
| [GetWindowDepth](windowserver-mig/windows.md#getwindowdepth) | [#115](https://github.com/SugarplumProject/sugarplum/issues/115) |
| [GetWindowOwner](windowserver-mig/windows.md#getwindowowner) | [#117](https://github.com/SugarplumProject/sugarplum/issues/117) |
| [CreateWindow](windowserver-mig/windows.md#createwindow) | [#114](https://github.com/SugarplumProject/sugarplum/issues/114) |
| [CopyManagedDisplayForWindow](windowserver-mig/displays-and-spaces.md#copymanageddisplayforwindow) | [#118](https://github.com/SugarplumProject/sugarplum/issues/118) |
| [GetDevices](windowserver-mig/events.md#getdevices) | [#111](https://github.com/SugarplumProject/sugarplum/issues/111) |
| [CopyColorSpace](windowserver-mig/displays-and-spaces.md#copycolorspace) | [#112](https://github.com/SugarplumProject/sugarplum/issues/112) |
| [DisplayGetRefreshTiming](windowserver-mig/displays-and-spaces.md#displaygetrefreshtiming) | [#113](https://github.com/SugarplumProject/sugarplum/issues/113) |

GetDisplaySystemState still has one as well ([#110](https://github.com/SugarplumProject/sugarplum/issues/110)): the server builds the [state](windowserver-mig/displays-and-spaces.md#display-state), but some of its values are the reference VM's and nobody can explain them yet.

GetPortStreamOutofline is a sub-issue too ([#120](https://github.com/SugarplumProject/sugarplum/issues/120)), although its [entry](windowserver-mig/events.md#getportstreamoutofline) says answered: the server builds the stream itself, in layouts copied from recorded events.

**Other stand-ins**, in [#108](https://github.com/SugarplumProject/sugarplum/issues/108): [SessionDeathWatchPort](windowserver-mig/connections.md#sessiondeathwatchport), [ReorderWindows](windowserver-mig/windows.md#reorderwindows), [EnsureSpaceSwitchToActiveProcess](windowserver-mig/displays-and-spaces.md#ensurespaceswitchtoactiveprocess), [GetRealtimeDisplayDataShmemPort](windowserver-mig/displays-and-spaces.md#getrealtimedisplaydatashmemport), [GetEventShmem](windowserver-mig/events.md#geteventshmem), [GetRealtimeDisplayInfoShmem](windowserver-mig/displays-and-spaces.md#getrealtimedisplayinfoshmem), [GetDisplayShmem](windowserver-mig/displays-and-spaces.md#getdisplayshmem).

**Accepted and not acted on:** [SetMouseFocusWindow](windowserver-mig/events.md#setmousefocuswindow), [ForceWaitCursorActive](windowserver-mig/events.md#forcewaitcursoractive), [ShowCursor](windowserver-mig/events.md#showcursor), [BlockWindowOrdering](windowserver-mig/windows.md#blockwindowordering), [SetActiveMenuBarDisplayIdentifier](windowserver-mig/displays-and-spaces.md#setactivemenubardisplayidentifier), [SetPressureConfigurationOverride](windowserver-mig/events.md#setpressureconfigurationoverride), [TrackingRegionSetForceConfig](windowserver-mig/events.md#trackingregionsetforceconfig), [InterruptMenuBarReveal](windowserver-mig/displays-and-spaces.md#interruptmenubarreveal), [ReassociateWindowsSpacesByGeometry](windowserver-mig/displays-and-spaces.md#reassociatewindowsspacesbygeometry). [ManagedDisplayCurrentSpaceAllowsWindow](windowserver-mig/displays-and-spaces.md#manageddisplaycurrentspaceallowswindow) always allows.

**Where our server differs from Big Sur** in what it answers:

- [CopySpacesForWindows](windowserver-mig/displays-and-spaces.md#copyspacesforwindows) ignores the mask: with mask 0x40007 it sends a Space where Big Sur sent none, in all 4 samples.
- [GetWindowSnappingRects2](windowserver-mig/windows.md#getwindowsnappingrects2) sends the whole frame of a window that is partly covered, where Big Sur sends the parts that can be seen. It ignores the two ways an app can leave a window out.
- [GetNextToFrontProcess](windowserver-mig/connections.md#getnexttofrontprocess) knows neither which apps are hidden nor which are UI elements, and leaves out an app that was never in front.
- [ReleaseKeyFocusWithID](windowserver-mig/connections.md#releasekeyfocuswithid) refuses the id of another connection, which Big Sur releases.
- [SetWindowTransform](windowserver-mig/windows.md#setwindowtransform) keeps a transform that turns, shears or mirrors a window, but the window is then drawn as if it had none.

**Not decoded:**

- The fields of the [shared pages](windowserver-mig/formats.md#shared-pages).
- What each notification kind reports, and the payloads of notifications in the event stream.
- The display state and the packed data of WindowQuery.
- The operations of [TransactionCommitAsync](windowserver-mig/windows.md#transactioncommitasync) other than eight.
- The flag words of NewConnectionPort, and the flags and state page of CreateWindow.

## Keeping this current

Change the entry in the same commit as the code or the note that made it out of date.

| When | Change |
| --- | --- |
| A new recording | The sample counts, any "in every sample" that no longer holds, and the recordings named under [Terms and tags](#terms-and-tags) |
| A finding in the binary | The row's meaning and its tag. Put how you found it in the [internals note](../internals/windowserver-mig.md) |
| A routine is typed | Add an entry in the file for its subject, add it to [Routines by id](#routines-by-id), and remove it from [Recorded but not typed](#recorded-but-not-typed) |
| A handler changes | The "Our server" line, and the lists under [Known unknowns](#known-unknowns) if its first word changes |
| A routine is typed, or its "Our server" status changes | Its row and the counts in the pinned issue [#132](https://github.com/SugarplumProject/sugarplum/issues/132), which lists every call |
| An issue closes | The "Our server" line, its row under [Known unknowns](#known-unknowns), and the constants in the entry that we now understand |

For a new entry, copy one of a similar shape. Its heading is the routine's name exactly as in the TSV, because issues link to it. Take the sizes from the TSV and the offsets from a recording ([`mig-samples.py`](../../harness/macos-probe/mig-samples.py) `--routine NAME`). Write "unknown" when we do not know, and use [inferred] for a guess with a reason. Then run `just check-links`.

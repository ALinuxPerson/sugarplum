// SugarplumProbe: private SkyLight prototypes. Each was verified against the Big Sur 11.7.11
// (20G1443) x86_64 SkyLight with lldb `disassemble -n NAME` on the reference VM (2026-12-20);
// see harness/macos-probe/README.md for the evidence notes. Linked with -framework SkyLight.
#import <CoreFoundation/CoreFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <stdint.h>

// edi = connection id of this process (CGSMainConnectionID).
extern int SLSMainConnectionID(void);
// edi=cid; returns CFArray of CGImage (CFArrayCreateMutable) or NULL. wids is a uint32_t array,
// count and options are 32-bit; the wrapper passes CGRectNull and seed 0 to the common worker.
extern CFArrayRef SLSHWCaptureWindowList(int cid, const uint32_t *wids, uint32_t count, uint32_t options);
// edi=cid; returns +1 CFArray of per-display dictionaries (Spaces).
extern CFArrayRef SLSCopyManagedDisplaySpaces(int cid);
// Window getters, prototypes from our own SkyLight's C ABI (crates/skylight-ffi at commit 1dfc727, not disassembled
// here): cid, window number, out pointer; each returns a 32-bit CGError. `bits` is 64 for one uint64_t of tags.
extern int SLSGetWindowLevel(int cid, uint32_t wid, int32_t *level);
extern int SLSGetWindowTags(int cid, uint32_t wid, uint64_t *tags, uint32_t bits);
extern int SLSWindowIsOrderedIn(int cid, uint32_t wid, uint8_t *ordered);
// edi=cid, rsi=int32_t * (movl store); returns a 32-bit CGError.
extern int SLSGetMenuBarDrawingStyle(int cid, int32_t *style);
extern int SLSGetActiveMenuBarDrawingStyle(int cid, int32_t *style);
// edi=cid, rsi=uint8_t * (movb store); returns a 32-bit CGError.
extern int SLSGetMenuBarAutohideEnabled(int cid, uint8_t *autohide);
// edi=cid; returns an 8-bit bool (zero-extended into r14d before ret).
extern unsigned char SLSMenuBarExists(int cid);
// edi=cid; returns +1 CFString or NULL.
extern CFStringRef SLSCopyActiveMenuBarDisplayIdentifier(int cid);
// edi=cid, esi=unused by the Big Sur body, edx=capacity (uint32), rcx=uint32_t *list,
// r8=uint32_t *count (zeroed on entry); returns a 32-bit CGError.
extern int SLSGetProcessMenuBarWindowList(int cid, int unused, uint32_t capacity, uint32_t *list, uint32_t *count);

// ---- raw window ordering (CommandsOrdering.m) ----
// Sources: [abi] = our own SkyLight's C ABI (crates/skylight-ffi/src/windows.rs at commit 1dfc727), checked there
// against Big Sur; [readme] = the "Verified prototypes" table; [guess] = declared here from the SDK .tbd names and
// classic CGS usage only.
typedef void *SLSTransactionRef;   // a CF object on Big Sur (0x30-byte CF instance, see audit O-3)
typedef void *CGSRegionRef;
// [guess] CoreGraphics: `CGError CGSNewRegionWithRect(const CGRect *rect, CGSRegionRef *out)`, `void CGSReleaseRegion(CGSRegionRef)`
// (names are in the SDK's CoreGraphics.tbd; the signatures are the classic CGS ones, not disassembled).
extern int CGSNewRegionWithRect(const CGRect *rect, CGSRegionRef *region);
extern void CGSReleaseRegion(CGSRegionRef region);
// [abi] cid, backing, x and y (floats, xmm0/xmm1), region, out wid; returns CGError.
extern int SLSNewWindow(int cid, int backing, float x, float y, CGSRegionRef region, int *wid);
// [readme] and [abi]
extern int SLSOrderWindow(int cid, int wid, int mode, int rel_wid);
extern int SLSOrderWindowList(int cid, uint32_t *wids, int *ops, uint32_t *rels, int count);
extern int SLSOrderFrontConditionally(int cid, int wid, uint64_t arg);
extern int SLSSetWindowLevel(int cid, int wid, int level);
extern int SLSReleaseWindow(int cid, int wid);
extern void SLSTransactionOrderWindow(SLSTransactionRef txn, int wid, int mode, int rel_wid);
// [abi] only (not disassembled by us): SLSTransactionSetWindowLevel is void, SLSTransactionCommit takes a one-byte flag
// (the sync flag in the audit's reading) and returns int, SLWindowContextCreate returns a +1 CGContext (third argument
// unknown, NULL), SLSFlushWindow(cid, wid, region or NULL).
extern SLSTransactionRef SLSTransactionCreate(int cid);   // [abi] returns a CF object, Create ownership
extern void SLSTransactionSetWindowLevel(SLSTransactionRef txn, int wid, int level);
extern int SLSTransactionCommit(SLSTransactionRef txn, uint8_t flag);
extern CGContextRef SLWindowContextCreate(int cid, int wid, void *unknown);
extern int SLSFlushWindow(int cid, int wid, void *region);

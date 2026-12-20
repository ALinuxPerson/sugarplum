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
// Window getters, prototypes from skylight-ffi's abi! blocks (not disassembled here): cid, window number, out pointer;
// each returns a 32-bit CGError. `bits` is 64 for one uint64_t of tags.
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

// sugarplum-trace: SkyLight interposers. One wrapper per function; every prototype below was
// verified against the Big Sur 11.7.11 (20G1443) x86_64 SkyLight with lldb `disassemble -n NAME`
// on the reference VM (2026-12-20). Evidence: logs/vm/bigsur/probe-<date>/dis*.txt (gitignored).
// Hand-written wrappers (and typed signatures in signatures.txt) are only for verified prototypes:
// disassemble the function, record the prototype in a comment, add a wrapper and an SP_INTERPOSE
// line. Every other SkyLight export is traced raw by the generic trampoline (trace_generic.S),
// which never depends on the prototype; gen-trace-table.py leaves the names wrapped here out of
// its table, so a function is interposed exactly once.
#include "trace.h"

#include <CoreGraphics/CoreGraphics.h>
#include <stdio.h>
#include <string.h>

// Declared here (not via a header) because SkyLight is private; linked with -framework SkyLight.
extern int SLSSetMenuBars(int cid, CFArrayRef bars, CFDictionaryRef attrs);
extern int SLSSetBackgroundEventMask(int cid, uint32_t mask);
extern int SLSSetBackgroundEventMaskAndShape(int cid, uint32_t mask, CFTypeRef region);
extern unsigned char SLSInputButtonState(uint32_t kind, uint32_t button);
extern unsigned char SLSInputModifierKeyState(uint32_t kind, int key);
extern CFStringRef SLSCopyActiveMenuBarDisplayIdentifier(int cid);
extern int SLSOrderWindow(int cid, int wid, int mode, int rel_wid);
extern int SLSOrderFrontConditionally(int cid, int wid, uint64_t arg);
extern void SLSTransactionOrderWindow(void *txn, int wid, int mode, int rel_wid);
extern int SLSSetWindowAlpha(int cid, int wid, float alpha);
extern int SLSSetWindowLevel(int cid, int wid, int level);
extern int SLSNewWindowWithOpaqueShapeAndContext(int cid, int type, CFTypeRef region, CFTypeRef opaque,
                                                 int options, uint64_t *tags, float x, float y,
                                                 int tag_bits, int *out_wid, void *context);
extern int SLSReleaseWindow(int cid, int wid);
extern CGEventRef SLEventCreateNextEvent(void);
extern CGPoint SLEventGetWindowLocation(CGEventRef event);
extern int SLSSetWindowProperty(int cid, int wid, CFStringRef key, CFTypeRef value);
extern int SLSOrderWindowList(int cid, uint32_t *wids, int *ops, uint32_t *rels, int count);

// SLSSetMenuBars: edi=cid, rsi=CFArray bars (NULL -> error 0x3e9), rdx=CFDictionary attrs; returns
// 32-bit CGError (r12d). Called by HIToolbox with menu bar image windows and title rects.
static int my_SLSSetMenuBars(int cid, CFArrayRef bars, CFDictionaryRef attrs) {
    trace_call c;
    trace_begin(&c, "SLSSetMenuBars");
    trace_arg_int(&c, "cid", cid);
    trace_arg_cf(&c, "bars", bars);
    trace_arg_cf(&c, "attrs", attrs);
    int r = SLSSetMenuBars(cid, bars, attrs);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSSetMenuBars, SLSSetMenuBars)

// SLSSetBackgroundEventMask: edi=cid, esi=mask (32-bit), returns 32-bit CGError (0, 0x3e8, or the
// tail-called _CGSSetBackgroundEventMaskAndShape result).
static int my_SLSSetBackgroundEventMask(int cid, uint32_t mask) {
    trace_call c;
    trace_begin(&c, "SLSSetBackgroundEventMask");
    trace_arg_int(&c, "cid", cid);
    trace_arg_hex(&c, "mask", mask);
    int r = SLSSetBackgroundEventMask(cid, mask);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSSetBackgroundEventMask, SLSSetBackgroundEventMask)

// SLSSetBackgroundEventMaskAndShape: edi=cid, esi=mask (32-bit), rdx=region (serialized via
// SLSRegionPerformWithSerializedBytes). Return value is whatever eax holds after the serialize call
// (effectively void); logged as a 32-bit int for reference only.
static int my_SLSSetBackgroundEventMaskAndShape(int cid, uint32_t mask, CFTypeRef region) {
    trace_call c;
    trace_begin(&c, "SLSSetBackgroundEventMaskAndShape");
    trace_arg_int(&c, "cid", cid);
    trace_arg_hex(&c, "mask", mask);
    trace_arg_ptr(&c, "region", region);
    int r = SLSSetBackgroundEventMaskAndShape(cid, mask, region);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSSetBackgroundEventMaskAndShape, SLSSetBackgroundEventMaskAndShape)

// SLSInputButtonState: edi=kind (1 = pointer; anything else returns 0), esi=button index (<0x20);
// returns an 8-bit bool (setne al). Only the low byte is meaningful: upper bits of rax are garbage
// for callers that do not zero-extend, so the wrapper returns a clean zero-extended int.
static int my_SLSInputButtonState(uint32_t kind, uint32_t button) {
    trace_call c;
    trace_begin(&c, "SLSInputButtonState");
    trace_arg_int(&c, "kind", kind);
    trace_arg_int(&c, "button", button);
    int r = SLSInputButtonState(kind, button);
    r &= 0xff;
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSInputButtonState, SLSInputButtonState)

// SLSInputModifierKeyState: edi=kind (0 = HID lock state, 0x80000000 = scoreboard), esi=modifier
// index (<=8); returns an 8-bit bool (setne al); same masking rule as SLSInputButtonState.
static int my_SLSInputModifierKeyState(uint32_t kind, int key) {
    trace_call c;
    trace_begin(&c, "SLSInputModifierKeyState");
    trace_arg_hex(&c, "kind", kind);
    trace_arg_int(&c, "key", key);
    int r = SLSInputModifierKeyState(kind, key);
    r &= 0xff;
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSInputModifierKeyState, SLSInputModifierKeyState)

// SLSCopyActiveMenuBarDisplayIdentifier: edi=cid; returns a +1 CFString (rax=rbx) or NULL.
static CFStringRef my_SLSCopyActiveMenuBarDisplayIdentifier(int cid) {
    trace_call c;
    trace_begin(&c, "SLSCopyActiveMenuBarDisplayIdentifier");
    trace_arg_int(&c, "cid", cid);
    CFStringRef r = SLSCopyActiveMenuBarDisplayIdentifier(cid);
    trace_ret_cf(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSCopyActiveMenuBarDisplayIdentifier, SLSCopyActiveMenuBarDisplayIdentifier)

// SLSOrderWindow: edi=cid (unused by the body), esi=wid, edx=mode (1 above, -1 below, 0 out),
// ecx=relative wid; returns 32-bit CGError.
static int my_SLSOrderWindow(int cid, int wid, int mode, int rel_wid) {
    trace_call c;
    trace_begin(&c, "SLSOrderWindow");
    trace_arg_int(&c, "cid", cid);
    trace_arg_int(&c, "wid", wid);
    trace_arg_int(&c, "mode", mode);
    trace_arg_int(&c, "rel_wid", rel_wid);
    int r = SLSOrderWindow(cid, wid, mode, rel_wid);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSOrderWindow, SLSOrderWindow)

// SLSOrderFrontConditionally: edi=cid, esi=wid, rdx = one 8-byte INTEGER-class value copied
// verbatim into the mach message (contents not identified, logged raw plus as two int32 halves);
// returns 32-bit CGError (0x3e9/0x3ea on bad args).
static int my_SLSOrderFrontConditionally(int cid, int wid, uint64_t arg) {
    trace_call c;
    trace_begin(&c, "SLSOrderFrontConditionally");
    trace_arg_int(&c, "cid", cid);
    trace_arg_int(&c, "wid", wid);
    trace_arg_hex(&c, "arg", arg);
    int r = SLSOrderFrontConditionally(cid, wid, arg);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSOrderFrontConditionally, SLSOrderFrontConditionally)

// SLSTransactionOrderWindow: rdi=transaction*, esi=wid, edx=mode (encoded as one byte),
// ecx=relative wid; void (eax is not set: the function ends right after encoding).
static void my_SLSTransactionOrderWindow(void *txn, int wid, int mode, int rel_wid) {
    trace_call c;
    trace_begin(&c, "SLSTransactionOrderWindow");
    trace_arg_ptr(&c, "txn", txn);
    trace_arg_int(&c, "wid", wid);
    trace_arg_int(&c, "mode", mode);
    trace_arg_int(&c, "rel_wid", rel_wid);
    SLSTransactionOrderWindow(txn, wid, mode, rel_wid);
    trace_ret_void(&c);
    trace_end(&c);
}
SP_INTERPOSE(my_SLSTransactionOrderWindow, SLSTransactionOrderWindow)

// SLSSetWindowAlpha: edi=cid (unused), esi=wid, xmm0=alpha as a 32-bit float (movss); returns 0.
static int my_SLSSetWindowAlpha(int cid, int wid, float alpha) {
    trace_call c;
    trace_begin(&c, "SLSSetWindowAlpha");
    trace_arg_int(&c, "cid", cid);
    trace_arg_int(&c, "wid", wid);
    trace_arg_dbl(&c, "alpha", alpha);
    int r = SLSSetWindowAlpha(cid, wid, alpha);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSSetWindowAlpha, SLSSetWindowAlpha)

// SLSSetWindowLevel: edi=cid (unused), esi=wid, edx=level (32-bit); returns 32-bit CGError.
static int my_SLSSetWindowLevel(int cid, int wid, int level) {
    trace_call c;
    trace_begin(&c, "SLSSetWindowLevel");
    trace_arg_int(&c, "cid", cid);
    trace_arg_int(&c, "wid", wid);
    trace_arg_int(&c, "level", level);
    int r = SLSSetWindowLevel(cid, wid, level);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSSetWindowLevel, SLSSetWindowLevel)

// SLSNewWindowWithOpaqueShapeAndContext: edi=cid, esi=backing type, rdx=region (CFTypeRef),
// rcx=opaque shape, r8d=options, r9=uint64_t *tags (required non-NULL), xmm0/xmm1=x,y as 32-bit
// floats (cvtss2sd), then stack: [0x10]=int tag bits (must be 32 or 64), [0x18]=int *out_wid
// (stored with movl at the end), [0x20]=void *context. Returns 32-bit CGError.
static int my_SLSNewWindowWithOpaqueShapeAndContext(int cid, int type, CFTypeRef region, CFTypeRef opaque,
                                                    int options, uint64_t *tags, float x, float y,
                                                    int tag_bits, int *out_wid, void *context) {
    trace_call c;
    trace_begin(&c, "SLSNewWindowWithOpaqueShapeAndContext");
    trace_arg_int(&c, "cid", cid);
    trace_arg_int(&c, "type", type);
    trace_arg_ptr(&c, "region", region);
    trace_arg_ptr(&c, "opaque", opaque);
    trace_arg_hex(&c, "options", (uint32_t)options);
    trace_arg_hex(&c, "tags", tags ? tags[0] : 0);
    trace_arg_dbl(&c, "x", x);
    trace_arg_dbl(&c, "y", y);
    trace_arg_int(&c, "tag_bits", tag_bits);
    trace_arg_ptr(&c, "context", context);
    int r = SLSNewWindowWithOpaqueShapeAndContext(cid, type, region, opaque, options, tags, x, y, tag_bits,
                                                  out_wid, context);
    trace_ret_int(&c, r);
    char wid[48];
    snprintf(wid, sizeof(wid), "%d", out_wid && r == 0 ? *out_wid : 0);
    trace_extra_raw(&c, "wid", wid);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSNewWindowWithOpaqueShapeAndContext, SLSNewWindowWithOpaqueShapeAndContext)

// SLSReleaseWindow: edi=cid (unused), esi=wid; returns 0.
static int my_SLSReleaseWindow(int cid, int wid) {
    trace_call c;
    trace_begin(&c, "SLSReleaseWindow");
    trace_arg_int(&c, "cid", cid);
    trace_arg_int(&c, "wid", wid);
    int r = SLSReleaseWindow(cid, wid);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSReleaseWindow, SLSReleaseWindow)

// SLEventCreateNextEvent: no arguments; returns a CGEventRef (NULL when the queue is empty, which
// is not logged: AppKit polls constantly). Fields come from the public CGEvent getters.
static CGEventRef my_SLEventCreateNextEvent(void) {
    CGEventRef ev = SLEventCreateNextEvent();
    if (!ev) {
        return ev;
    }
    trace_call c;
    if (trace_begin(&c, "SLEventCreateNextEvent")) {
        trace_guard_enter();
        jbuf f;
        jb_init(&f);
        CGPoint loc = CGEventGetLocation(ev);
        jb_printf(&f, "{\"type\":%u,\"loc\":{\"x\":", (unsigned)CGEventGetType(ev));
        jb_double(&f, loc.x);
        jb_raw(&f, ",\"y\":");
        jb_double(&f, loc.y);
        jb_raw(&f, "}");
        // SLEventGetWindowLocation: rdi=event; returns a CGPoint (two doubles in xmm0/xmm1) read from
        // the event record at +0x20/+0x28, CGPointZero for an invalid event.
        CGPoint wloc = SLEventGetWindowLocation(ev);
        jb_raw(&f, ",\"window_loc\":{\"x\":");
        jb_double(&f, wloc.x);
        jb_raw(&f, ",\"y\":");
        jb_double(&f, wloc.y);
        jb_printf(&f, "},\"flags\":\"0x%llx\",\"timestamp\":%llu,\"fields\":{", (unsigned long long)CGEventGetFlags(ev),
                  (unsigned long long)CGEventGetTimestamp(ev));
        int n = 0;
        for (int i = 0; i <= 100; ++i) {
            // Mouse (0-12), keyboard (9), targets/sources (36-60), window under pointer (91/92).
            if (!((i <= 12) || (i >= 36 && i <= 60) || i == 91 || i == 92)) {
                continue;
            }
            int64_t v = CGEventGetIntegerValueField(ev, (CGEventField)i);
            if (v) {
                jb_printf(&f, "%s\"%d\":%lld", n++ ? "," : "", i, (long long)v);
            }
        }
        jb_raw(&f, "}}");
        trace_guard_leave();
        trace_arg_raw(&c, "event", f.buf);
        jb_free(&f);
        trace_ret_hex(&c, (uint64_t)(uintptr_t)ev);
        trace_end(&c);
    }
    return ev;
}
SP_INTERPOSE(my_SLEventCreateNextEvent, SLEventCreateNextEvent)

// SLSSetWindowProperty: edi=cid, esi=wid, rdx=CFString key, rcx=property-list value (may be NULL;
// checked with CFPropertyListIsValid); returns 32-bit CGError (ebx: 0, or 0x3e8 for a bad
// connection or window). HIToolbox sets "FadeOnOrderOut" and "FadeDuration" with it before the
// order-out that fades a closing menu.
static int my_SLSSetWindowProperty(int cid, int wid, CFStringRef key, CFTypeRef value) {
    trace_call c;
    trace_begin(&c, "SLSSetWindowProperty");
    trace_arg_int(&c, "cid", cid);
    trace_arg_int(&c, "wid", wid);
    trace_arg_cf(&c, "key", key);
    trace_arg_cf(&c, "value", value);
    int r = SLSSetWindowProperty(cid, wid, key, value);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSSetWindowProperty, SLSSetWindowProperty)

// SLSOrderWindowList: edi=cid, rsi=uint32_t *wids, rdx=int *ops, rcx=uint32_t *rels, r8d=count
// (<= 0x400); returns 32-bit CGError (0x3e8 for a NULL array or zero count). It rewrites op 2 to
// op 1 with relative window 0 in the caller's arrays, and a count of 1 tail-calls _CGSOrderWindow.
// The arrays are logged before the call.
static int my_SLSOrderWindowList(int cid, uint32_t *wids, int *ops, uint32_t *rels, int count) {
    trace_call c;
    if (trace_begin(&c, "SLSOrderWindowList")) {
        trace_arg_int(&c, "cid", cid);
        trace_arg_int(&c, "count", count);
        trace_guard_enter();
        jbuf f;
        jb_init(&f);
        jb_raw(&f, "[");
        for (int i = 0; wids && ops && rels && i < count && i < 64; ++i) {
            jb_printf(&f, "%s{\"wid\":%u,\"op\":%d,\"rel\":%u}", i ? "," : "", wids[i], ops[i], rels[i]);
        }
        jb_raw(&f, "]");
        trace_guard_leave();
        trace_arg_raw(&c, "list", f.buf);
        jb_free(&f);
    }
    int r = SLSOrderWindowList(cid, wids, ops, rels, count);
    trace_ret_int(&c, r);
    trace_end(&c);
    return r;
}
SP_INTERPOSE(my_SLSOrderWindowList, SLSOrderWindowList)

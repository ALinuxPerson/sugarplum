// SugarplumProbe: raw SkyLight window ordering and transaction tests (audit rows O-1 to O-5). The windows are
// created with SLSNewWindow, not NSWindow, so AppKit does not interfere. Every reply carries `stack`: this process's
// windows in stacking order (on-screen ones front to back with z 0 = front, then off-screen ones with z null), each {number, z, layer, onscreen, bounds, ordered_in, level, raw}.
//   raw_window, raw_close, sls_order, sls_order_list, sls_order_front_conditionally, sls_transaction
// Prototypes and their provenance: SPSkyLight.h.
#import "SPCommon.h"
#import "SPSkyLight.h"

#import <AppKit/AppKit.h>
#import <dlfcn.h>
#import <mach/mach_time.h>
#import <unistd.h>

static NSMutableArray<NSNumber *> *gRawWindows;   // wids, creation order
static uint64_t gLastEventNs;                     // timestamp of the last event AppKit delivered, in ns

static uint64_t machNowNs(void) {
    static mach_timebase_info_data_t tb;
    if (!tb.denom) mach_timebase_info(&tb);
    return mach_absolute_time() * tb.numer / tb.denom;
}

static NSArray *stackNow(void) {
    int cid = SLSMainConnectionID();
    NSArray *src = SPWindowListOrdered(YES, getpid());   // on-screen windows front to back (z), then off-screen ones (z null)
    NSMutableArray *out = [NSMutableArray array];
    for (NSDictionary *w in src) {
        uint32_t wid = [w[(id)kCGWindowNumber] unsignedIntValue];
        int32_t level = 0;
        int lerr = SLSGetWindowLevel(cid, wid, &level);
        uint8_t ordered = 0;
        int oerr = SLSWindowIsOrderedIn(cid, wid, &ordered);
        [out addObject:@{@"number": @(wid), @"z": w[@"sp_z"], @"layer": w[(id)kCGWindowLayer] ?: @0,
                         @"onscreen": @([w[(id)kCGWindowIsOnscreen] boolValue]), @"bounds": w[(id)kCGWindowBounds] ?: @{},
                         @"ordered_in": oerr ? [NSNull null] : @(ordered != 0), @"level": lerr ? [NSNull null] : @(level),
                         @"raw": @([gRawWindows containsObject:@(wid)])}];
    }
    return out;
}

static NSArray<NSNumber *> *intArray(NSDictionary *req, NSString *key) {
    id v = req[key];
    return [v isKindOfClass:[NSArray class]] ? v : @[];
}

static void parseColor(NSString *s, CGFloat c[3], NSUInteger index) {
    static const CGFloat palette[6][3] = {{0.9, 0.2, 0.2}, {0.2, 0.7, 0.3}, {0.2, 0.4, 0.9}, {0.9, 0.8, 0.2}, {0.7, 0.3, 0.8}, {0.2, 0.8, 0.8}};
    for (int i = 0; i < 3; i++) c[i] = palette[index % 6][i];
    NSArray *parts = [s componentsSeparatedByString:@","];
    if (parts.count == 3) for (int i = 0; i < 3; i++) c[i] = [parts[i] doubleValue];
}

static NSDictionary *rawWindow(NSDictionary *req) {
    if (!gRawWindows) gRawWindows = [NSMutableArray array];
    int cid = SLSMainConnectionID();
    float x = SPNum(req, @"x", 100), y = SPNum(req, @"y", 100), w = SPNum(req, @"w", 300), h = SPNum(req, @"h", 200);
    int level = (int)SPNum(req, @"level", 0);
    NSString *order = SPStr(req, @"order") ?: @"none";
    CGFloat color[3];
    parseColor(SPStr(req, @"color"), color, gRawWindows.count);
    NSMutableDictionary *rc = [NSMutableDictionary dictionary];   // return codes

    // The region is window-local {0,0,w,h}; x and y place the window (guess: not verified against Big Sur).
    CGRect rect = CGRectMake(0, 0, w, h);
    CGSRegionRef region = NULL;
    rc[@"region"] = @(CGSNewRegionWithRect(&rect, &region));
    int wid = 0;
    rc[@"new_window"] = @(SLSNewWindow(cid, 2, x, y, region, &wid));
    if (region) CGSReleaseRegion(region);
    if (!wid) return SPError(@"SLSNewWindow returned no window (return codes %@)", rc);
    [gRawWindows addObject:@(wid)];
    rc[@"set_level"] = @(SLSSetWindowLevel(cid, wid, level));
    CGContextRef ctx = SLWindowContextCreate(cid, wid, NULL);
    rc[@"context"] = ctx ? @"ok" : @"null";
    if (ctx) {
        CGContextSetRGBFillColor(ctx, color[0], color[1], color[2], 1);
        CGContextFillRect(ctx, rect);
        CGContextFlush(ctx);
        CGContextRelease(ctx);
    }
    if (SPBool(req, @"flush", YES)) rc[@"flush_window"] = @(SLSFlushWindow(cid, wid, NULL));
    if ([order isEqualToString:@"front"] || [order isEqualToString:@"above"]) {
        rc[@"order"] = @(SLSOrderWindow(cid, wid, 1, (int)SPNum(req, @"rel", 0)));
    } else if ([order isEqualToString:@"below"]) {
        rc[@"order"] = @(SLSOrderWindow(cid, wid, -1, (int)SPNum(req, @"rel", 0)));
    } else if (![order isEqualToString:@"none"]) {
        return SPError(@"raw_window: order is none, front, above or below");
    }
    return @{@"wid": @(wid), @"color": @[@(color[0]), @(color[1]), @(color[2])], @"ret": rc, @"stack": stackNow()};
}

static NSDictionary *rawClose(void) {
    int cid = SLSMainConnectionID();
    NSMutableArray *rets = [NSMutableArray array];
    for (NSNumber *w in gRawWindows) [rets addObject:@{@"wid": w, @"ret": @(SLSReleaseWindow(cid, w.intValue))}];
    [gRawWindows removeAllObjects];
    return @{@"released": rets, @"stack": stackNow()};
}

static NSDictionary *slsOrder(NSDictionary *req) {
    int wid = (int)SPNum(req, @"wid", 0), mode = (int)SPNum(req, @"mode", 1), rel = (int)SPNum(req, @"rel", 0);
    NSArray *before = stackNow();
    int ret = SLSOrderWindow(SLSMainConnectionID(), wid, mode, rel);
    return @{@"ret": @(ret), @"stack_before": before, @"stack": stackNow()};
}

static NSDictionary *slsOrderList(NSDictionary *req) {
    NSArray *w = intArray(req, @"wids"), *o = intArray(req, @"ops"), *r = intArray(req, @"rels");
    if (!w.count || w.count != o.count || w.count != r.count || w.count > 0x400) return SPError(@"sls_order_list: wids, ops and rels must have the same length (1..1024)");
    int n = (int)w.count;
    uint32_t *wids = calloc(n, 4), *rels = calloc(n, 4);
    int *ops = calloc(n, 4);
    for (int i = 0; i < n; i++) { wids[i] = [w[i] unsignedIntValue]; ops[i] = [o[i] intValue]; rels[i] = [r[i] unsignedIntValue]; }
    NSMutableDictionary *log = [NSMutableDictionary dictionaryWithDictionary:@{@"wids": w, @"ops": o, @"rels": r}];
    NSLog(@"SugarplumProbe: SLSOrderWindowList before %@", log);
    NSArray *before = stackNow();
    int ret = SLSOrderWindowList(SLSMainConnectionID(), wids, ops, rels, n);
    NSMutableArray *wa = [NSMutableArray array], *oa = [NSMutableArray array], *ra = [NSMutableArray array];
    for (int i = 0; i < n; i++) { [wa addObject:@(wids[i])]; [oa addObject:@(ops[i])]; [ra addObject:@(rels[i])]; }
    free(wids); free(ops); free(rels);
    return @{@"ret": @(ret), @"arrays_before": log, @"arrays_after": @{@"wids": wa, @"ops": oa, @"rels": ra},
             @"stack_before": before, @"stack": stackNow()};
}

static NSDictionary *orderFrontConditionally(NSDictionary *req) {
    int wid = (int)SPNum(req, @"wid", 0);
    id t = req[@"t"];
    uint64_t ns = 0;
    NSString *name = [t isKindOfClass:[NSString class]] ? t : nil;
    if ([t isKindOfClass:[NSNumber class]]) ns = [t unsignedLongLongValue];
    else if ([name isEqualToString:@"zero"]) ns = 0;
    else if ([name isEqualToString:@"now"]) ns = machNowNs();
    else if ([name isEqualToString:@"future"]) ns = machNowNs() + 10ull * NSEC_PER_SEC;
    else if ([name isEqualToString:@"last_event"] || [name isEqualToString:@"stale"]) {
        if (!gLastEventNs) return SPError(@"sls_order_front_conditionally: the probe has seen no event yet");
        ns = [name isEqualToString:@"stale"] ? gLastEventNs - NSEC_PER_SEC : gLastEventNs;
    } else return SPError(@"sls_order_front_conditionally: t is a number, zero, now, last_event, stale or future");
    NSArray *before = stackNow();
    int ret = SLSOrderFrontConditionally(SLSMainConnectionID(), wid, ns);
    return @{@"t_ns": @(ns), @"now_ns": @(machNowNs()), @"last_event_ns": @(gLastEventNs), @"ret": @(ret),
             @"stack_before": before, @"stack": stackNow()};
}

static void sleepMs(double ms) { usleep((useconds_t)(ms * 1000)); }

static NSDictionary *slsTransaction(NSDictionary *req) {
    NSArray *ops = intArray(req, @"ops");
    BOOL sync = SPBool(req, @"sync", NO);
    double gap = SPNum(req, @"gap_ms", 300);
    int cid = SLSMainConnectionID();
    NSArray *before = stackNow();
    SLSTransactionRef txn = SLSTransactionCreate(cid);
    if (!txn) return SPError(@"SLSTransactionCreate returned NULL");
    NSMutableArray *afterEach = [NSMutableArray array];
    for (NSDictionary *op in ops) {
        NSString *kind = SPStr(op, @"op");
        if ([kind isEqualToString:@"order"]) {
            SLSTransactionOrderWindow(txn, (int)SPNum(op, @"wid", 0), (int)SPNum(op, @"mode", 1), (int)SPNum(op, @"rel", 0));
        } else if ([kind isEqualToString:@"level"]) {
            SLSTransactionSetWindowLevel(txn, (int)SPNum(op, @"wid", 0), (int)SPNum(op, @"level", 0));
        } else {
            CFRelease(txn);
            return SPError(@"sls_transaction: op is order or level");
        }
        sleepMs(gap);
        [afterEach addObject:@{@"op": op, @"stack": stackNow()}];
    }
    NSMutableDictionary *info = [NSMutableDictionary dictionary];
    CFTypeID tid = CFGetTypeID(txn);
    info[@"cf_type_id"] = @(tid);
    info[@"cf_type_desc"] = CFBridgingRelease(CFCopyTypeIDDescription(tid)) ?: [NSNull null];
    info[@"retain_count"] = @(CFGetRetainCount(txn));
    info[@"is_dictionary"] = @(tid == CFDictionaryGetTypeID());
    CFTypeID (*getTypeID)(void) = (CFTypeID (*)(void))dlsym(RTLD_DEFAULT, "SLSTransactionGetTypeID");
    info[@"has_SLSTransactionGetTypeID"] = @(getTypeID != NULL);
    if (getTypeID) info[@"SLSTransactionGetTypeID"] = @(getTypeID());
    int ret = SLSTransactionCommit(txn, sync ? 1 : 0);
    sleepMs(gap);
    NSArray *after = stackNow();
    CFRelease(txn);
    return @{@"sync": @(sync), @"gap_ms": @(gap), @"stack_before": before, @"stacks_after_each_op": afterEach,
             @"ret_commit": @(ret), @"stack_after_commit": after, @"transaction": info, @"stack": after};
}

void SPRegisterOrderingCommands(SPServer *server) {
    // The last event AppKit delivered to the probe (any type), for sls_order_front_conditionally's last_event and stale.
    [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskAny handler:^NSEvent *(NSEvent *e) {
        gLastEventNs = (uint64_t)(e.timestamp * 1e9);
        return e;
    }];
    [server registerCommand:@"raw_window" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) { reply(rawWindow(req)); }];
    [server registerCommand:@"raw_close" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) { reply(rawClose()); }];
    [server registerCommand:@"sls_order" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) { reply(slsOrder(req)); }];
    [server registerCommand:@"sls_order_list" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) { reply(slsOrderList(req)); }];
    [server registerCommand:@"sls_order_front_conditionally" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) {
        reply(orderFrontConditionally(req));
    }];
    // Sleeps between operations, so not on the main queue (the windows are raw, AppKit does not need the run loop).
    [server registerCommand:@"sls_transaction" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) { reply(slsTransaction(req)); }];
}

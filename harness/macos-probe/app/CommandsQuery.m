// SugarplumProbe: read-only WindowServer queries: windows, capture, menubar, spaces.
#import "SPCommon.h"
#import "SPSkyLight.h"

#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <CoreServices/CoreServices.h>

// detail adds, from SkyLight on the main connection (null plus *_error when a call fails): level, tags
// ("0x..." of the first 64 tag bits) and ordered_in. `z` is the stacking position among on-screen windows (0 = front, null = off screen); `index` is the position in the reply.
static void addDetail(NSMutableDictionary *e, uint32_t wid) {
    int cid = SLSMainConnectionID();
    int32_t level = 0;
    int err = SLSGetWindowLevel(cid, wid, &level);
    e[@"level"] = err ? [NSNull null] : @(level);
    if (err) e[@"level_error"] = @(err);
    uint64_t tags = 0;
    err = SLSGetWindowTags(cid, wid, &tags, 64);
    e[@"tags"] = err ? [NSNull null] : [NSString stringWithFormat:@"0x%llx", (unsigned long long)tags];
    if (err) e[@"tags_error"] = @(err);
    uint8_t ordered = 0;
    err = SLSWindowIsOrderedIn(cid, wid, &ordered);
    e[@"ordered_in"] = err ? [NSNull null] : @(ordered != 0);
    if (err) e[@"ordered_in_error"] = @(err);
}

NSString *const SPWindowOrderNote = @"windows with z are front to back; windows with z null are off screen and unordered";

NSArray<NSDictionary *> *SPWindowListOrdered(BOOL all, int pid) {
    NSArray *onscreen = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
    NSMutableArray *out = [NSMutableArray array];
    NSMutableSet *seen = [NSMutableSet set];
    NSUInteger z = 0;
    for (NSDictionary *w in onscreen) {
        [seen addObject:w[(id)kCGWindowNumber] ?: @0];
        NSUInteger thisZ = z++;
        if (pid > 0 && [w[(id)kCGWindowOwnerPID] intValue] != pid) continue;
        NSMutableDictionary *e = [w mutableCopy];
        e[@"sp_z"] = @(thisZ);
        [out addObject:e];
    }
    if (all) {
        NSArray *everything = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionAll, kCGNullWindowID));
        for (NSDictionary *w in everything) {
            if ([seen containsObject:w[(id)kCGWindowNumber] ?: @0]) continue;
            if (pid > 0 && [w[(id)kCGWindowOwnerPID] intValue] != pid) continue;
            NSMutableDictionary *e = [w mutableCopy];
            e[@"sp_z"] = [NSNull null];
            [out addObject:e];
        }
    }
    return out;
}

static NSArray *windowList(BOOL all, BOOL detail) {
    NSArray *src = SPWindowListOrdered(all, 0);
    NSMutableArray *out = [NSMutableArray array];
    for (NSDictionary *w in src) {
        NSMutableDictionary *e = [NSMutableDictionary dictionary];
        e[@"index"] = @(out.count);
        e[@"z"] = w[@"sp_z"];
        e[@"number"] = w[(id)kCGWindowNumber] ?: [NSNull null];
        e[@"owner_pid"] = w[(id)kCGWindowOwnerPID] ?: [NSNull null];
        e[@"owner_name"] = w[(id)kCGWindowOwnerName] ?: [NSNull null];
        e[@"layer"] = w[(id)kCGWindowLayer] ?: [NSNull null];
        e[@"bounds"] = w[(id)kCGWindowBounds] ?: [NSNull null];
        e[@"alpha"] = w[(id)kCGWindowAlpha] ?: [NSNull null];
        e[@"onscreen"] = @([w[(id)kCGWindowIsOnscreen] boolValue]);
        e[@"store_type"] = w[(id)kCGWindowStoreType] ?: [NSNull null];
        e[@"sharing_state"] = w[(id)kCGWindowSharingState] ?: [NSNull null];
        e[@"name"] = w[(id)kCGWindowName] ?: [NSNull null];
        e[@"memory"] = w[(id)kCGWindowMemoryUsage] ?: [NSNull null];
        if (detail && w[(id)kCGWindowNumber]) addDetail(e, [w[(id)kCGWindowNumber] unsignedIntValue]);
        [out addObject:e];
    }
    return out;
}

// Counts pixels with non-zero alpha / non-zero colour so a caller can tell an empty capture apart.
static NSDictionary *imageStats(CGImageRef img) {
    size_t w = CGImageGetWidth(img), h = CGImageGetHeight(img);
    if (!w || !h) return @{};
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    uint8_t *px = calloc(w * h, 4);
    CGContextRef ctx = CGBitmapContextCreate(px, w, h, 8, w * 4, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (!ctx || !px) { free(px); return @{}; }
    CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), img);
    size_t nonTransparent = 0, nonBlack = 0;
    for (size_t i = 0; i < w * h; ++i) {
        const uint8_t *p = px + i * 4;
        if (p[3]) nonTransparent++;
        if (p[0] | p[1] | p[2]) nonBlack++;
    }
    CGContextRelease(ctx);
    free(px);
    return @{@"nontransparent_pixels": @(nonTransparent), @"nonblack_pixels": @(nonBlack)};
}

static BOOL writePNG(CGImageRef img, NSString *path) {
    NSURL *url = [NSURL fileURLWithPath:path];
    CGImageDestinationRef dest = CGImageDestinationCreateWithURL((__bridge CFURLRef)url, (CFStringRef)@"public.png", 1, NULL);
    if (!dest) return NO;
    CGImageDestinationAddImage(dest, img, NULL);
    BOOL ok = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    return ok;
}

static NSDictionary *captureWindow(NSDictionary *req) {
    uint32_t wid = (uint32_t)SPNum(req, @"wid", 0);
    NSString *path = SPStr(req, @"path");
    if (!wid || !path) return SPError(@"capture needs wid and path");
    // 0x200 = nominal resolution, 0x800 = ignore the global clip shape (lets off-screen windows
    // render in full). Override with "options".
    uint32_t options = (uint32_t)SPNum(req, @"options", 0x200 | 0x800);
    NSString *method = @"SLSHWCaptureWindowList";
    CGImageRef image = NULL;
    NSArray *images = CFBridgingRelease(SLSHWCaptureWindowList(SLSMainConnectionID(), &wid, 1, options));
    if (images.count) {
        image = CGImageRetain((__bridge CGImageRef)images[0]);
    }
    if (!image && !SPBool(req, @"no_fallback", NO)) {
        method = @"CGWindowListCreateImage";
        image = CGWindowListCreateImage(CGRectNull, kCGWindowListOptionIncludingWindow, wid,
                                        kCGWindowImageBoundsIgnoreFraming | kCGWindowImageNominalResolution);
    }
    if (!image) return SPError(@"capture of window %u returned no image", wid);
    NSMutableDictionary *res = [@{@"wid": @(wid), @"path": path, @"method": method,
                                  @"width": @(CGImageGetWidth(image)), @"height": @(CGImageGetHeight(image))} mutableCopy];
    [res addEntriesFromDictionary:imageStats(image)];
    if (!writePNG(image, path)) {
        CGImageRelease(image);
        return SPError(@"could not write %@", path);
    }
    CGImageRelease(image);
    res[@"bytes"] = @([[[NSFileManager defaultManager] attributesOfItemAtPath:path error:NULL] fileSize]);
    return res;
}

static NSDictionary *menubarState(void) {
    int cid = SLSMainConnectionID();
    NSMutableDictionary *r = [@{@"cid": @(cid)} mutableCopy];
    r[@"exists"] = SLSMenuBarExists(cid) ? @YES : @NO;
    int32_t style = -1;
    int err = SLSGetMenuBarDrawingStyle(cid, &style);
    r[@"drawing_style"] = err ? @{@"error": @(err)} : @{@"value": @(style)};
    style = -1;
    err = SLSGetActiveMenuBarDrawingStyle(cid, &style);
    r[@"active_drawing_style"] = err ? @{@"error": @(err)} : @{@"value": @(style)};
    uint8_t autohide = 0xff;
    err = SLSGetMenuBarAutohideEnabled(cid, &autohide);
    r[@"autohide"] = err ? @{@"error": @(err)} : @{@"value": @(autohide)};
    NSString *display = CFBridgingRelease(SLSCopyActiveMenuBarDisplayIdentifier(cid));
    r[@"active_display"] = display ?: [NSNull null];
    uint32_t list[64];
    uint32_t count = 0;
    err = SLSGetProcessMenuBarWindowList(cid, 0, 64, list, &count);
    if (err) {
        r[@"process_menubar_windows"] = @{@"error": @(err)};
    } else {
        NSMutableArray *ids = [NSMutableArray array];
        for (uint32_t i = 0; i < count && i < 64; ++i) [ids addObject:@(list[i])];
        r[@"process_menubar_windows"] = ids;
    }
    CGDirectDisplayID displays[8];
    uint32_t nd = 0;
    CGGetActiveDisplayList(8, displays, &nd);
    NSMutableArray *ds = [NSMutableArray array];
    for (uint32_t i = 0; i < nd; ++i) {
        CGRect b = CGDisplayBounds(displays[i]);
        [ds addObject:@{@"id": @(displays[i]), @"bounds": @{@"x": @(b.origin.x), @"y": @(b.origin.y), @"w": @(b.size.width), @"h": @(b.size.height)}}];
    }
    r[@"displays"] = ds;
    return r;
}

void SPRegisterQueryCommands(SPServer *server) {
    [server registerCommand:@"windows" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        NSArray *w = windowList(SPBool(req, @"all", NO), SPBool(req, @"detail", NO));
        reply(@{@"count": @(w.count), @"order_note": SPWindowOrderNote, @"windows": w});
    }];
    [server registerCommand:@"capture" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        reply(captureWindow(req));
    }];
    [server registerCommand:@"menubar" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        reply(menubarState());
    }];
    [server registerCommand:@"spaces" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        CFArrayRef spaces = SLSCopyManagedDisplaySpaces(SLSMainConnectionID());
        if (!spaces) {
            reply(SPError(@"SLSCopyManagedDisplaySpaces returned NULL"));
            return;
        }
        reply(@{@"displays": CFBridgingRelease(spaces)});
    }];
}

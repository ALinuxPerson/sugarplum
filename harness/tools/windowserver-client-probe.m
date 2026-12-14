// Second-process Apple SkyLight / CGVirtualDisplay probe for the WindowServer spike (#41).
// Compiled without ARC (MRC) for Intel Big Sur 20G1443.
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <IOSurface/IOSurface.h>
#import <dispatch/dispatch.h>
#include <mach/mach.h>
#include <servers/bootstrap.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define LOG(fmt, ...) do { fprintf(stderr, "[probe] " fmt "\n", ##__VA_ARGS__); fflush(stderr); } while (0)

@interface CGVirtualDisplayMode : NSObject
@property(readonly, nonatomic) unsigned int width;
@property(readonly, nonatomic) unsigned int height;
@property(readonly, nonatomic) double refreshRate;
- (instancetype)initWithWidth:(unsigned int)width height:(unsigned int)height refreshRate:(double)refreshRate;
@end

@interface CGVirtualDisplayDescriptor : NSObject
@property(retain, nonatomic) NSString *name;
@property(nonatomic) unsigned int vendorID;
@property(nonatomic) unsigned int productID;
@property(nonatomic) unsigned int serialNum;
@property(nonatomic) CGSize sizeInMillimeters;
@property(nonatomic) unsigned int maxPixelsWide;
@property(nonatomic) unsigned int maxPixelsHigh;
@property(nonatomic) CGPoint redPrimary;
@property(nonatomic) CGPoint greenPrimary;
@property(nonatomic) CGPoint bluePrimary;
@property(nonatomic) CGPoint whitePoint;
@property(retain, nonatomic) dispatch_queue_t queue;
@property(copy, nonatomic) void (^terminationHandler)(id, id);
@end

@interface CGVirtualDisplaySettings : NSObject
@property(retain, nonatomic) NSArray *modes;
@property(nonatomic) unsigned int hiDPI;
@property(nonatomic) unsigned int rotation;
@end

@interface CGVirtualDisplay : NSObject
@property(readonly, nonatomic) CGDirectDisplayID displayID;
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@end

// Private CoreGraphics / SkyLight symbols verified against Big Sur 20G1443 dyld_shared_cache_x86_64.
extern uint32_t SLSMainConnectionID(void);
extern int32_t SLSNewConnection(int32_t unused, uint32_t *cid_out);
extern int32_t CGSNewRegionWithRect(const CGRect *rect, void **region_out);
extern int32_t CGSReleaseRegion(void *region);
extern int32_t SLSNewWindow(uint32_t cid, int32_t backing, float x, float y, void *region, uint32_t *wid_out);
extern int32_t SLSSetWindowLevel(uint32_t cid, uint32_t wid, int32_t level);
extern int32_t SLSOrderWindow(uint32_t cid, uint32_t wid, int32_t place, uint32_t relative);
extern CGContextRef SLWindowContextCreate(uint32_t cid, uint32_t wid, CFDictionaryRef options);
extern int32_t SLSFlushWindowContentRegion(uint32_t cid, uint32_t wid, void *region);
extern int32_t SLSReleaseWindow(uint32_t cid, uint32_t wid);
extern kern_return_t bootstrap_look_up2(mach_port_t bp, const name_t service,
                                        mach_port_t *port, pid_t target_pid, uint64_t flags);
extern CFTypeRef SLSessionOwnerCreateNewSessionWithAuditSessionID(CFNumberRef asid, CFDictionaryRef launchData);
extern void SLSSessionSwitchToAuditSessionID(int32_t asid);

static void dump_displays(const char *tag) {
    CGDirectDisplayID main_id = CGMainDisplayID();
    CGDirectDisplayID online[16] = {0};
    CGDirectDisplayID active[16] = {0};
    uint32_t online_count = 0, active_count = 0;
    CGError online_err = CGGetOnlineDisplayList(16, online, &online_count);
    CGError active_err = CGGetActiveDisplayList(16, active, &active_count);
    LOG("%s: main=0x%x online_err=%d online_count=%u active_err=%d active_count=%u",
        tag, main_id, (int)online_err, online_count, (int)active_err, active_count);
    for (uint32_t i = 0; i < online_count && i < 16; i++) {
        CGRect b = CGDisplayBounds(online[i]);
        LOG("  online[%u] id=0x%x bounds=(%.1f,%.1f %.1fx%.1f) px=%zux%zu",
            i, online[i], b.origin.x, b.origin.y, b.size.width, b.size.height,
            CGDisplayPixelsWide(online[i]), CGDisplayPixelsHigh(online[i]));
    }
    for (uint32_t i = 0; i < active_count && i < 16; i++) {
        CGRect b = CGDisplayBounds(active[i]);
        LOG("  active[%u] id=0x%x bounds=(%.1f,%.1f %.1fx%.1f) px=%zux%zu",
            i, active[i], b.origin.x, b.origin.y, b.size.width, b.size.height,
            CGDisplayPixelsWide(active[i]), CGDisplayPixelsHigh(active[i]));
    }
}

static int write_ppm_rgb(const char *out_dir, const char *label, size_t w, size_t h, const uint8_t *rgb) {
    if (!out_dir || !*out_dir || !w || !h || !rgb) return -1;
    char path[1024];
    snprintf(path, sizeof(path), "%s/%s.ppm", out_dir, label);
    FILE *fp = fopen(path, "wb");
    if (!fp) {
        LOG("%s: fopen(%s) failed", label, path);
        return -1;
    }
    fprintf(fp, "P6\n%zu %zu\n255\n", w, h);
    size_t wrote = fwrite(rgb, 3, w * h, fp);
    fclose(fp);
    LOG("%s: wrote %s (%zu/%zu pixels)", label, path, wrote, w * h);
    return wrote == w * h ? 0 : -1;
}

static size_t clamp_coord(size_t v, size_t limit) {
    return limit == 0 ? 0 : (v >= limit ? limit - 1 : v);
}

static void log_rgba_samples(const char *label, const uint8_t *rgba, size_t w, size_t h, size_t stride) {
    size_t pts[][2] = {
        {0, 0},
        {clamp_coord(120, w), clamp_coord(90, h)},
        {clamp_coord(280, w), clamp_coord(90, h)},
        {clamp_coord(120, w), clamp_coord(190, h)},
        {clamp_coord(280, w), clamp_coord(190, h)},
        {clamp_coord(w / 4, w), clamp_coord(h / 4, h)},
        {clamp_coord((3 * w) / 4, w), clamp_coord(h / 4, h)},
        {clamp_coord(w / 4, w), clamp_coord((3 * h) / 4, h)},
        {clamp_coord((3 * w) / 4, w), clamp_coord((3 * h) / 4, h)},
        {clamp_coord(w / 2, w), clamp_coord(h / 2, h)},
    };
    for (size_t i = 0; i < sizeof(pts) / sizeof(pts[0]); i++) {
        size_t x = pts[i][0], y = pts[i][1];
        const uint8_t *p = rgba + y * stride + x * 4;
        LOG("  %s sample(%zu,%zu) rgba=(%u,%u,%u,%u)", label, x, y, p[0], p[1], p[2], p[3]);
    }
}

static void inspect_and_save_cgimage(const char *label, CGImageRef img, const char *out_dir) {
    if (!img) {
        LOG("%s: CGImage is NULL", label);
        return;
    }
    size_t w = CGImageGetWidth(img);
    size_t h = CGImageGetHeight(img);
    LOG("%s: CGImage %zux%zu bpc=%zu bpp=%zu bpr=%zu alpha=%d",
        label, w, h, CGImageGetBitsPerComponent(img), CGImageGetBitsPerPixel(img),
        CGImageGetBytesPerRow(img), (int)CGImageGetAlphaInfo(img));
    if (!w || !h || w > 8192 || h > 8192) return;

    size_t stride = w * 4;
    uint8_t *rgba = calloc(h, stride);
    if (!rgba) return;
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(rgba, w, h, 8, stride, cs,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    if (cs) CGColorSpaceRelease(cs);
    if (!ctx) {
        LOG("%s: CGBitmapContextCreate failed", label);
        free(rgba);
        return;
    }
    CFAbsoluteTime draw_t0 = CFAbsoluteTimeGetCurrent();
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), img);
    double draw_ms = (CFAbsoluteTimeGetCurrent() - draw_t0) * 1000.0;
    CGContextRelease(ctx);

    CGDataProviderRef prov = CGImageGetDataProvider(img);
    CFDataRef raw = prov ? CGDataProviderCopyData(prov) : NULL;
    long raw_len = raw ? (long)CFDataGetLength(raw) : -1L;
    size_t raw_nonzero = 0;
    if (raw) {
        const UInt8 *raw_bytes = CFDataGetBytePtr(raw);
        for (CFIndex i = 0; i < CFDataGetLength(raw); i++) {
            if (raw_bytes[i] != 0) raw_nonzero++;
        }
        CFRelease(raw);
    }

    size_t nonzero_rgb = 0, nonzero_a = 0;
    uint8_t *rgb = out_dir ? malloc(w * h * 3) : NULL;
    for (size_t y = 0; y < h; y++) {
        const uint8_t *row = rgba + y * stride;
        for (size_t x = 0; x < w; x++) {
            uint8_t r = row[x * 4 + 0];
            uint8_t g = row[x * 4 + 1];
            uint8_t b = row[x * 4 + 2];
            uint8_t a = row[x * 4 + 3];
            if (r || g || b) nonzero_rgb++;
            if (a) nonzero_a++;
            if (rgb) {
                size_t idx = (y * w + x) * 3;
                rgb[idx + 0] = r;
                rgb[idx + 1] = g;
                rgb[idx + 2] = b;
            }
        }
    }
    LOG("%s: pixels=%zu draw_ms=%.1f raw_len=%ld raw_nonzero=%zu nonzero_rgb=%zu nonzero_alpha=%zu",
        label, w * h, draw_ms, raw_len, raw_nonzero, nonzero_rgb, nonzero_a);
    log_rgba_samples(label, rgba, w, h, stride);
    if (rgb) {
        write_ppm_rgb(out_dir, label, w, h, rgb);
        free(rgb);
    }
    free(rgba);
}

static void inspect_and_save_iosurface(const char *label, IOSurfaceRef surf, const char *out_dir) {
    if (!surf) {
        LOG("%s: IOSurface is NULL", label);
        return;
    }
    IOReturn lrc = IOSurfaceLock(surf, kIOSurfaceLockReadOnly, NULL);
    size_t w = IOSurfaceGetWidth(surf);
    size_t h = IOSurfaceGetHeight(surf);
    size_t bpr = IOSurfaceGetBytesPerRow(surf);
    OSType fmt = IOSurfaceGetPixelFormat(surf);
    const uint8_t *base = (const uint8_t *)IOSurfaceGetBaseAddress(surf);
    LOG("%s: IOSurface lock=%#x %zux%zu bpr=%zu fmt=0x%08x('%c%c%c%c') base=%p",
        label, lrc, w, h, bpr, (unsigned)fmt,
        (char)((fmt >> 24) & 0xff), (char)((fmt >> 16) & 0xff),
        (char)((fmt >> 8) & 0xff), (char)(fmt & 0xff), base);

    if (lrc == kIOReturnSuccess && base && w && h && w <= 8192 && h <= 8192 && fmt == 0x42475241) {
        size_t nonzero_rgb = 0, nonzero_a = 0;
        uint8_t *rgb = out_dir ? malloc(w * h * 3) : NULL;
        uint8_t *rgba_tmp = calloc(h, w * 4);
        for (size_t y = 0; y < h; y++) {
            const uint8_t *row = base + y * bpr;
            for (size_t x = 0; x < w; x++) {
                uint8_t b = row[x * 4 + 0];
                uint8_t g = row[x * 4 + 1];
                uint8_t r = row[x * 4 + 2];
                uint8_t a = row[x * 4 + 3];
                if (r || g || b) nonzero_rgb++;
                if (a) nonzero_a++;
                if (rgba_tmp) {
                    size_t idx4 = (y * w + x) * 4;
                    rgba_tmp[idx4 + 0] = r;
                    rgba_tmp[idx4 + 1] = g;
                    rgba_tmp[idx4 + 2] = b;
                    rgba_tmp[idx4 + 3] = a;
                }
                if (rgb) {
                    size_t idx3 = (y * w + x) * 3;
                    rgb[idx3 + 0] = r;
                    rgb[idx3 + 1] = g;
                    rgb[idx3 + 2] = b;
                }
            }
        }
        LOG("%s: pixels=%zu nonzero_rgb=%zu nonzero_alpha=%zu", label, w * h, nonzero_rgb, nonzero_a);
        if (rgba_tmp) {
            log_rgba_samples(label, rgba_tmp, w, h, w * 4);
            free(rgba_tmp);
        }
        if (rgb) {
            write_ppm_rgb(out_dir, label, w, h, rgb);
            free(rgb);
        }
    }
    if (lrc == kIOReturnSuccess) IOSurfaceUnlock(surf, kIOSurfaceLockReadOnly, NULL);
}

int main(int argc, char **argv) {
    @autoreleasepool {
        const char *out_dir = argc > 1 ? argv[1] : NULL;
        LOG("start pid=%d out_dir=%s", (int)getpid(), out_dir ? out_dir : "(none)");

        // Phase 0: Mach bootstrap namespace, port construction, and IOSurface diagnostics.
        LOG("phase0 uid=%u euid=%u pid=%d bootstrap_port=%u",
            (unsigned)getuid(), (unsigned)geteuid(), (int)getpid(), (unsigned)bootstrap_port);
        audit_token_t audit = {{0}};
        mach_msg_type_number_t audit_count = TASK_AUDIT_TOKEN_COUNT;
        kern_return_t akr = task_info(mach_task_self(), TASK_AUDIT_TOKEN, (task_info_t)&audit, &audit_count);
        LOG("phase0 task_audit_token kr=0x%x val=[%u,%u,%u,%u,%u,%u,%u,%u]",
            (unsigned)akr,
            audit.val[0], audit.val[1], audit.val[2], audit.val[3],
            audit.val[4], audit.val[5], audit.val[6], audit.val[7]);
        static const char *const services[] = {
            "com.apple.coreservices.launchservicesd",
            "com.apple.windowserver.active",
            "com.apple.windowserver",
            "com.apple.VirtualDisplay",
            "com.apple.CoreDisplay.master",
            "com.apple.CARenderServer",
        };
        for (size_t i = 0; i < sizeof(services) / sizeof(services[0]); i++) {
            mach_port_t p1 = MACH_PORT_NULL, p2 = MACH_PORT_NULL;
            kern_return_t kr1 = bootstrap_look_up(bootstrap_port, services[i], &p1);
            kern_return_t kr2 = bootstrap_look_up2(bootstrap_port, services[i], &p2, 0, 8);
            LOG("phase0 service=%s lookup=(kr=0x%x,port=%u) lookup_priv=(kr=0x%x,port=%u)",
                services[i], (unsigned)kr1, kr1 == KERN_SUCCESS ? (unsigned)p1 : 0U,
                (unsigned)kr2, kr2 == KERN_SUCCESS ? (unsigned)p2 : 0U);
            if (kr1 == KERN_SUCCESS && p1 != MACH_PORT_NULL) mach_port_deallocate(mach_task_self(), p1);
            if (kr2 == KERN_SUCCESS && p2 != MACH_PORT_NULL) mach_port_deallocate(mach_task_self(), p2);
        }
        mach_port_t mp1 = MACH_PORT_NULL, mp2 = MACH_PORT_NULL;
        mach_port_options_t opts1 = { .flags = 0x31 };
        kern_return_t mkr1 = mach_port_construct(mach_task_self(), &opts1, 0x1234, &mp1);
        LOG("phase0 mach_port_construct(0x31) -> kr=0x%x port=%u",
            (unsigned)mkr1, mkr1 == KERN_SUCCESS ? (unsigned)mp1 : 0U);
        if (mkr1 == KERN_SUCCESS && mp1 != MACH_PORT_NULL) {
            kern_return_t dkr1 = mach_port_destruct(mach_task_self(), mp1, -1, 0x1234);
            LOG("phase0 mach_port_destruct(0x31) -> kr=0x%x", (unsigned)dkr1);
        }
        mach_port_options_t opts2 = { .flags = 0xf2, .mpl = { .mpl_qlimit = 1 } };
        kern_return_t mkr2 = mach_port_construct(mach_task_self(), &opts2, 0, &mp2);
        LOG("phase0 mach_port_construct(0xf2) -> kr=0x%x port=%u",
            (unsigned)mkr2, mkr2 == KERN_SUCCESS ? (unsigned)mp2 : 0U);
        if (mkr2 == KERN_SUCCESS && mp2 != MACH_PORT_NULL) {
            kern_return_t dkr2 = mach_port_destruct(mach_task_self(), mp2, -1, 0);
            LOG("phase0 mach_port_destruct(0xf2) -> kr=0x%x", (unsigned)dkr2);
        }
        NSDictionary *surfProps = @{
            (__bridge id)kIOSurfaceWidth: @16,
            (__bridge id)kIOSurfaceHeight: @16,
            (__bridge id)kIOSurfaceBytesPerElement: @4,
            (__bridge id)kIOSurfacePixelFormat: @(0x42475241),
        };
        IOSurfaceRef testSurf = IOSurfaceCreate((__bridge CFDictionaryRef)surfProps);
        if (testSurf) {
            IOReturn slrc = IOSurfaceLock(testSurf, 0, NULL);
            LOG("phase0 IOSurfaceCreate -> %p id=%u lock=0x%x",
                testSurf, (unsigned)IOSurfaceGetID(testSurf), (unsigned)slrc);
            if (slrc == kIOReturnSuccess) IOSurfaceUnlock(testSurf, 0, NULL);
            CFRelease(testSurf);
        } else {
            LOG("phase0 IOSurfaceCreate -> NULL");
        }

        // Phase A: Initial connection & display enumeration.
        CFTypeRef sessionOwner = NULL;
        const char *createSession = getenv("A4D_HARNESS_WS_CREATE_SESSION");
        if (createSession && !strcmp(createSession, "1")) {
            int32_t asid = (int32_t)audit.val[6];
            CFNumberRef asidNum = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &asid);
            sessionOwner = SLSessionOwnerCreateNewSessionWithAuditSessionID(asidNum, NULL);
            if (asidNum) CFRelease(asidNum);
            LOG("phaseA SLSessionOwnerCreateNewSessionWithAuditSessionID(asid=%d) -> %p", asid, sessionOwner);
            SLSSessionSwitchToAuditSessionID(asid);
            LOG("phaseA SLSSessionSwitchToAuditSessionID(asid=%d) called", asid);
            usleep(200000);
        }
        uint32_t cid = SLSMainConnectionID();
        LOG("SLSMainConnectionID -> %u", cid);
        if (!cid) {
            int32_t nrc = SLSNewConnection(0, &cid);
            LOG("SLSNewConnection -> rc=%d cid=%u", nrc, cid);
        }
        dump_displays("before-vdisp");

        // Phase B: Create a CoreGraphics virtual display (800x600 @ 60 Hz).
        Class descClass = NSClassFromString(@"CGVirtualDisplayDescriptor");
        Class modeClass = NSClassFromString(@"CGVirtualDisplayMode");
        Class settingsClass = NSClassFromString(@"CGVirtualDisplaySettings");
        Class vdClass = NSClassFromString(@"CGVirtualDisplay");
        LOG("classes desc=%p mode=%p settings=%p vd=%p", descClass, modeClass, settingsClass, vdClass);

        CGVirtualDisplay *vd = nil;
        dispatch_queue_t vq = dispatch_queue_create("a4d.vdisp", DISPATCH_QUEUE_SERIAL);
        if (descClass && modeClass && settingsClass && vdClass) {
            CGVirtualDisplayDescriptor *desc = [[descClass alloc] init];
            desc.name = @"A4D Virtual";
            desc.vendorID = 0x1234;
            desc.productID = 0x5678;
            desc.serialNum = 1;
            desc.sizeInMillimeters = CGSizeMake(300.0, 200.0);
            desc.maxPixelsWide = 800;
            desc.maxPixelsHigh = 600;
            desc.redPrimary = CGPointMake(0.64, 0.33);
            desc.greenPrimary = CGPointMake(0.30, 0.60);
            desc.bluePrimary = CGPointMake(0.15, 0.06);
            desc.whitePoint = CGPointMake(0.3127, 0.3290);
            desc.queue = vq;
            desc.terminationHandler = ^(id d, id e) {
                LOG("vdisp terminationHandler d=%p e=%p", d, e);
            };
            vd = [[vdClass alloc] initWithDescriptor:desc];
            LOG("CGVirtualDisplay initWithDescriptor -> %p displayID=0x%x",
                vd, vd ? vd.displayID : 0);
            [desc release];

            if (vd) {
                CGVirtualDisplayMode *mode = [[modeClass alloc] initWithWidth:800 height:600 refreshRate:60.0];
                CGVirtualDisplaySettings *settings = [[settingsClass alloc] init];
                settings.modes = @[mode];
                settings.hiDPI = 0;
                settings.rotation = 0;
                BOOL applied = [vd applySettings:settings];
                LOG("CGVirtualDisplay applySettings -> %d displayID=0x%x", (int)applied, vd.displayID);
                [settings release];
                [mode release];
            }
        }

        usleep(500000);
        dump_displays("after-vdisp");
        CGDirectDisplayID targetDisplay = (vd && vd.displayID) ? vd.displayID : CGMainDisplayID();
        LOG("targetDisplay=0x%x", targetDisplay);

        // Phase C: Create a SkyLight window, paint 4 quadrants, order front, and flush.
        if (!cid) {
            cid = SLSMainConnectionID();
            LOG("SLSMainConnectionID retry -> %u", cid);
        }
        uint32_t wid = 0;
        void *rgn = NULL;
        void *localRgn = NULL;
        CGContextRef wctx = NULL;
        if (cid) {
            CGRect rect = CGRectMake(40, 40, 320, 200);
            int32_t rrc = CGSNewRegionWithRect(&rect, &rgn);
            CGRect localRect = CGRectMake(0, 0, 320, 200);
            CGSNewRegionWithRect(&localRect, &localRgn);
            LOG("CGSNewRegionWithRect -> rc=%d rgn=%p localRgn=%p", rrc, rgn, localRgn);
            if (rgn) {
                int32_t wrc = SLSNewWindow(cid, 2, 0.0f, 0.0f, rgn, &wid);
                LOG("SLSNewWindow -> rc=%d wid=%u", wrc, wid);
                if (wrc == 0 && wid != 0) {
                    int32_t lrc = SLSSetWindowLevel(cid, wid, 0);
                    int32_t orc = SLSOrderWindow(cid, wid, 1, 0);
                    LOG("SLSSetWindowLevel rc=%d SLSOrderWindow rc=%d", lrc, orc);
                    wctx = SLWindowContextCreate(cid, wid, NULL);
                    LOG("SLWindowContextCreate -> %p", wctx);
                    if (wctx) {
                        CGContextSetRGBFillColor(wctx, 1.0, 0.125, 0.125, 1.0);
                        CGContextFillRect(wctx, CGRectMake(0, 0, 160, 100));
                        CGContextSetRGBFillColor(wctx, 0.125, 1.0, 0.125, 1.0);
                        CGContextFillRect(wctx, CGRectMake(160, 0, 160, 100));
                        CGContextSetRGBFillColor(wctx, 0.125, 0.125, 1.0, 1.0);
                        CGContextFillRect(wctx, CGRectMake(0, 100, 160, 100));
                        CGContextSetRGBFillColor(wctx, 1.0, 1.0, 0.125, 1.0);
                        CGContextFillRect(wctx, CGRectMake(160, 100, 160, 100));
                        CGContextFlush(wctx);
                        CGContextSynchronize(wctx);
                        int32_t frc = SLSFlushWindowContentRegion(cid, wid, localRgn ? localRgn : rgn);
                        LOG("SLSFlushWindowContentRegion -> rc=%d", frc);
                    }
                }
            }
        }

        usleep(500000);

        // Phase D: Capture via CGWindowListCreateImage, CGDisplayCreateImage, and CGDisplayStream.
        if (wid) {
            CFArrayRef winfo = CGWindowListCopyWindowInfo(kCGWindowListOptionIncludingWindow, wid);
            LOG("capture-win info count=%ld %s",
                winfo ? (long)CFArrayGetCount(winfo) : -1L,
                winfo ? [[(__bridge NSArray *)winfo description] UTF8String] : "(null)");
            if (winfo) CFRelease(winfo);
            CFAbsoluteTime win_t0 = CFAbsoluteTimeGetCurrent();
            CGImageRef imgWin = CGWindowListCreateImage(
                CGRectNull, kCGWindowListOptionIncludingWindow, wid, kCGWindowImageBoundsIgnoreFraming);
            LOG("capture-win create_ms=%.1f img=%p", (CFAbsoluteTimeGetCurrent() - win_t0) * 1000.0, imgWin);
            inspect_and_save_cgimage("capture-win", imgWin, out_dir);
            if (imgWin) CGImageRelease(imgWin);
        }
        CFAbsoluteTime all_t0 = CFAbsoluteTimeGetCurrent();
        CGImageRef imgAll = CGWindowListCreateImage(
            CGRectInfinite, kCGWindowListOptionOnScreenOnly, kCGNullWindowID, kCGWindowImageDefault);
        LOG("capture-all create_ms=%.1f img=%p", (CFAbsoluteTimeGetCurrent() - all_t0) * 1000.0, imgAll);
        inspect_and_save_cgimage("capture-all", imgAll, out_dir);
        if (imgAll) CGImageRelease(imgAll);

        if (targetDisplay) {
            CGImageRef imgDisp = CGDisplayCreateImage(targetDisplay);
            inspect_and_save_cgimage("capture-display", imgDisp, out_dir);
            if (imgDisp) CGImageRelease(imgDisp);

            dispatch_queue_t sq = dispatch_queue_create("a4d.stream", DISPATCH_QUEUE_SERIAL);
            dispatch_semaphore_t sem = dispatch_semaphore_create(0);
            __block int saved_stream = 0;
            NSDictionary *props = @{
                (__bridge id)kCGDisplayStreamShowCursor: @NO,
                (__bridge id)kCGDisplayStreamMinimumFrameTime: @(1.0 / 30.0),
            };
            CGDisplayStreamRef stream = CGDisplayStreamCreateWithDispatchQueue(
                targetDisplay, 800, 600, 0x42475241, (__bridge CFDictionaryRef)props, sq,
                ^(CGDisplayStreamFrameStatus status, uint64_t displayTime,
                  IOSurfaceRef frameSurface, CGDisplayStreamUpdateRef updateRef) {
                    LOG("stream callback status=%d time=%llu surface=%p update=%p",
                        (int)status, (unsigned long long)displayTime, frameSurface, updateRef);
                    if (status == kCGDisplayStreamFrameStatusFrameComplete && frameSurface && !saved_stream) {
                        saved_stream = 1;
                        inspect_and_save_iosurface("capture-stream", frameSurface, out_dir);
                        dispatch_semaphore_signal(sem);
                    }
                });
            LOG("CGDisplayStreamCreateWithDispatchQueue -> %p", stream);
            if (stream) {
                CGError s_err = CGDisplayStreamStart(stream);
                LOG("CGDisplayStreamStart -> %d", (int)s_err);
                if (wctx && wid && rgn) {
                    CGContextFlush(wctx);
                    int32_t frc2 = SLSFlushWindowContentRegion(cid, wid, localRgn ? localRgn : rgn);
                    LOG("SLSFlushWindowContentRegion (stream kick) -> rc=%d", frc2);
                }
                long wait_rc = dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC));
                LOG("stream semaphore wait -> %ld (saved=%d)", wait_rc, saved_stream);
                CGError stop_err = CGDisplayStreamStop(stream);
                LOG("CGDisplayStreamStop -> %d", (int)stop_err);
                CFRelease(stream);
            }
            dispatch_release(sem);
            dispatch_release(sq);
        }

        if (wctx) CGContextRelease(wctx);
        if (cid && wid) SLSReleaseWindow(cid, wid);
        if (localRgn) CGSReleaseRegion(localRgn);
        if (rgn) CGSReleaseRegion(rgn);
        [vd release];
        dispatch_release(vq);
        if (sessionOwner) CFRelease(sessionOwner);
        LOG("done");
        return 0;
    }
}

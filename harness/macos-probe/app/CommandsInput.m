// SugarplumProbe: input synthesis (`post`) and a listen-only event tap (`tap_start`/`tap_stop`).
// Needs Accessibility/PostEvent (post) and ListenEvent (tap) grants: see tcc.sh.
#import "SPCommon.h"

#import <ApplicationServices/ApplicationServices.h>
#import <AppKit/AppKit.h>
#import <fcntl.h>
#import <unistd.h>

static CGPoint pointFrom(NSDictionary *req, NSString *xk, NSString *yk) {
    return CGPointMake(SPNum(req, xk, 0), SPNum(req, yk, 0));
}

static CGEventFlags parseFlags(id v) {
    if ([v isKindOfClass:[NSNumber class]]) return (CGEventFlags)[v unsignedLongLongValue];
    if (![v isKindOfClass:[NSString class]]) return 0;
    CGEventFlags f = 0;
    for (NSString *t in [(NSString *)v componentsSeparatedByCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@", +"]]) {
        NSString *s = t.lowercaseString;
        if ([s isEqual:@"cmd"] || [s isEqual:@"command"]) f |= kCGEventFlagMaskCommand;
        else if ([s isEqual:@"shift"]) f |= kCGEventFlagMaskShift;
        else if ([s isEqual:@"alt"] || [s isEqual:@"option"]) f |= kCGEventFlagMaskAlternate;
        else if ([s isEqual:@"ctrl"] || [s isEqual:@"control"]) f |= kCGEventFlagMaskControl;
        else if ([s isEqual:@"fn"]) f |= kCGEventFlagMaskSecondaryFn;
        else if ([s isEqual:@"caps"]) f |= kCGEventFlagMaskAlphaShift;
    }
    return f;
}

static CGMouseButton parseButton(NSDictionary *req) {
    id b = req[@"button"];
    if ([b isKindOfClass:[NSNumber class]]) return (CGMouseButton)[b intValue];
    NSString *s = [b isKindOfClass:[NSString class]] ? [b lowercaseString] : @"left";
    if ([s isEqual:@"right"]) return kCGMouseButtonRight;
    if ([s isEqual:@"other"] || [s isEqual:@"middle"]) return kCGMouseButtonCenter;
    return kCGMouseButtonLeft;
}

static CGEventType downType(CGMouseButton b) {
    return b == kCGMouseButtonLeft ? kCGEventLeftMouseDown : b == kCGMouseButtonRight ? kCGEventRightMouseDown : kCGEventOtherMouseDown;
}
static CGEventType upType(CGMouseButton b) {
    return b == kCGMouseButtonLeft ? kCGEventLeftMouseUp : b == kCGMouseButtonRight ? kCGEventRightMouseUp : kCGEventOtherMouseUp;
}
static CGEventType dragType(CGMouseButton b) {
    return b == kCGMouseButtonLeft ? kCGEventLeftMouseDragged : b == kCGMouseButtonRight ? kCGEventRightMouseDragged : kCGEventOtherMouseDragged;
}

static void postMouse(CGEventType type, CGPoint p, CGMouseButton b, int clickState, CGEventFlags flags) {
    CGEventRef e = CGEventCreateMouseEvent(NULL, type, p, b);
    if (!e) return;
    if (clickState) CGEventSetIntegerValueField(e, kCGMouseEventClickState, clickState);
    if (flags) CGEventSetFlags(e, flags);
    CGEventPost(kCGHIDEventTap, e);
    CFRelease(e);
}

static void sleepSeconds(double s) {
    if (s > 0) usleep((useconds_t)(s * 1e6));
}

static NSDictionary *doPost(NSDictionary *req) {
    NSString *action = SPStr(req, @"action");
    CGEventFlags flags = parseFlags(req[@"flags"]);
    CGMouseButton button = parseButton(req);
    if ([action isEqual:@"move"]) {
        postMouse(kCGEventMouseMoved, pointFrom(req, @"x", @"y"), button, 0, flags);
    } else if ([action isEqual:@"down"]) {
        postMouse(downType(button), pointFrom(req, @"x", @"y"), button, 1, flags);
    } else if ([action isEqual:@"up"]) {
        postMouse(upType(button), pointFrom(req, @"x", @"y"), button, 1, flags);
    } else if ([action isEqual:@"click"]) {
        CGPoint p = pointFrom(req, @"x", @"y");
        int count = (int)SPNum(req, @"count", 1);
        postMouse(kCGEventMouseMoved, p, button, 0, flags);
        sleepSeconds(SPNum(req, @"settle", 0.05));
        for (int i = 1; i <= count; ++i) {
            postMouse(downType(button), p, button, i, flags);
            sleepSeconds(SPNum(req, @"hold", 0.03));
            postMouse(upType(button), p, button, i, flags);
            sleepSeconds(0.03);
        }
    } else if ([action isEqual:@"drag"]) {
        CGPoint a = pointFrom(req, @"x1", @"y1"), b = pointFrom(req, @"x2", @"y2");
        int steps = MAX(1, (int)SPNum(req, @"steps", 10));
        double duration = SPNum(req, @"duration", 0.3);
        postMouse(kCGEventMouseMoved, a, button, 0, flags);
        sleepSeconds(0.05);
        postMouse(downType(button), a, button, 1, flags);
        for (int i = 1; i <= steps; ++i) {
            CGPoint p = CGPointMake(a.x + (b.x - a.x) * i / steps, a.y + (b.y - a.y) * i / steps);
            sleepSeconds(duration / steps);
            postMouse(dragType(button), p, button, 1, flags);
        }
        sleepSeconds(0.03);
        postMouse(upType(button), b, button, 1, flags);
    } else if ([action isEqual:@"key"]) {
        CGKeyCode code = (CGKeyCode)SPNum(req, @"keycode", 0);
        BOOL downOnly = SPBool(req, @"down_only", NO), upOnly = SPBool(req, @"up_only", NO);
        if (!upOnly) {
            CGEventRef e = CGEventCreateKeyboardEvent(NULL, code, true);
            if (flags) CGEventSetFlags(e, flags);
            CGEventPost(kCGHIDEventTap, e);
            CFRelease(e);
            sleepSeconds(SPNum(req, @"hold", 0.03));
        }
        if (!downOnly) {
            CGEventRef e = CGEventCreateKeyboardEvent(NULL, code, false);
            if (flags) CGEventSetFlags(e, flags);
            CGEventPost(kCGHIDEventTap, e);
            CFRelease(e);
        }
    } else if ([action isEqual:@"scroll"]) {
        CGScrollEventUnit unit = [SPStr(req, @"units") isEqual:@"line"] ? kCGScrollEventUnitLine : kCGScrollEventUnitPixel;
        if (req[@"x"]) postMouse(kCGEventMouseMoved, pointFrom(req, @"x", @"y"), kCGMouseButtonLeft, 0, flags);
        CGEventRef e = CGEventCreateScrollWheelEvent(NULL, unit, 2, (int32_t)SPNum(req, @"dy", 0), (int32_t)SPNum(req, @"dx", 0));
        if (flags) CGEventSetFlags(e, flags);
        CGEventPost(kCGHIDEventTap, e);
        CFRelease(e);
    } else {
        return SPError(@"post: unknown action %@ (move down up click drag key scroll)", action ?: @"(none)");
    }
    return @{@"posted": action};
}

// ---- event tap ----
static CFMachPortRef gTap;
static CFRunLoopRef gTapLoop;
static int gTapFD = -1;
static unsigned long long gTapCount;
static dispatch_semaphore_t gTapDone;

static CGEventRef tapCallback(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void *refcon) {
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        if (gTap) CGEventTapEnable(gTap, true);
        return event;
    }
    CGPoint loc = CGEventGetLocation(event);
    NSMutableDictionary *fields = [NSMutableDictionary dictionary];
    for (int i = 0; i <= 100; ++i) {
        if (!(i <= 12 || (i >= 36 && i <= 60) || i == 91 || i == 92)) continue;
        int64_t v = CGEventGetIntegerValueField(event, (CGEventField)i);
        if (v) fields[[NSString stringWithFormat:@"%d", i]] = @(v);
    }
    NSDictionary *line = @{@"ns": @(clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW)), @"type": @(type),
                           @"loc": @{@"x": @(loc.x), @"y": @(loc.y)},
                           @"flags": [NSString stringWithFormat:@"0x%llx", (unsigned long long)CGEventGetFlags(event)],
                           @"timestamp": @(CGEventGetTimestamp(event)),
                           @"target_pid": @(CGEventGetIntegerValueField(event, kCGEventTargetUnixProcessID)),
                           @"source_pid": @(CGEventGetIntegerValueField(event, kCGEventSourceUnixProcessID)),
                           @"window_51": @(CGEventGetIntegerValueField(event, 51)),
                           @"window_under_pointer": @(CGEventGetIntegerValueField(event, kCGMouseEventWindowUnderMousePointer)),
                           @"fields": fields};
    NSString *s = [SPJSONLine(line) stringByAppendingString:@"\n"];
    const char *c = s.UTF8String;
    if (gTapFD >= 0) {
        (void)!write(gTapFD, c, strlen(c));
        gTapCount++;
    }
    return event;
}

static NSDictionary *tapStart(NSDictionary *req) {
    if (gTap) return SPError(@"tap already running");
    NSString *path = SPStr(req, @"path");
    if (!path) return SPError(@"tap_start needs path");
    gTapFD = open(path.fileSystemRepresentation, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (gTapFD < 0) return SPError(@"cannot open %@", path);
    CGEventTapLocation where = [SPStr(req, @"where") isEqual:@"hid"] ? kCGHIDEventTap : kCGSessionEventTap;
    gTap = CGEventTapCreate(where, kCGHeadInsertEventTap, kCGEventTapOptionListenOnly, kCGEventMaskForAllEvents, tapCallback, NULL);
    if (!gTap) {
        close(gTapFD);
        gTapFD = -1;
        return SPError(@"CGEventTapCreate failed (grant ListenEvent/Accessibility: run tcc.sh)");
    }
    gTapCount = 0;
    gTapDone = dispatch_semaphore_create(0);
    CFMachPortRef tap = gTap;
    dispatch_semaphore_t ready = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        gTapLoop = CFRunLoopGetCurrent();
        CFRunLoopSourceRef src = CFMachPortCreateRunLoopSource(NULL, tap, 0);
        CFRunLoopAddSource(gTapLoop, src, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        dispatch_semaphore_signal(ready);
        CFRunLoopRun();
        CFRunLoopRemoveSource(gTapLoop, src, kCFRunLoopCommonModes);
        CFRelease(src);
        dispatch_semaphore_signal(gTapDone);
    });
    dispatch_semaphore_wait(ready, DISPATCH_TIME_FOREVER);
    return @{@"tap": @"started", @"path": path};
}

static NSDictionary *tapStop(void) {
    if (!gTap) return SPError(@"no tap running");
    CGEventTapEnable(gTap, false);
    CFRunLoopStop(gTapLoop);
    dispatch_semaphore_wait(gTapDone, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC));
    CFMachPortInvalidate(gTap);
    CFRelease(gTap);
    gTap = NULL;
    gTapLoop = NULL;
    close(gTapFD);
    gTapFD = -1;
    return @{@"tap": @"stopped", @"events": @(gTapCount)};
}

void SPRegisterInputCommands(SPServer *server) {
    [server registerCommand:@"post" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        reply(doPost(req));
    }];
    [server registerCommand:@"tap_start" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        reply(tapStart(req));
    }];
    [server registerCommand:@"tap_stop" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        reply(tapStop());
    }];
}

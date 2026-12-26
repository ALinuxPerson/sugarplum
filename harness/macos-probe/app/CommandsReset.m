// SugarplumProbe: reset helpers for reset.sh. `close_windows {pid | bundle_id}` presses the close button of
// every AX window of an app; `input_reset` releases stuck modifiers and mouse buttons, turns Caps Lock off and
// selects the US keyboard layout; `input_source {id}` selects another input source and returns the previous one.
#import "SPCommon.h"

#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>
#import <IOKit/IOKitLib.h>
#import <IOKit/hidsystem/IOHIDLib.h>
#import <IOKit/hidsystem/IOHIDParameter.h>
#import <unistd.h>

extern AXError _AXUIElementGetWindow(AXUIElementRef element, CGWindowID *windowID);   // private, ApplicationServices

static NSArray *axWindows(AXUIElementRef app) {
    CFTypeRef v = NULL;
    if (AXUIElementCopyAttributeValue(app, kAXWindowsAttribute, &v) != kAXErrorSuccess) return @[];
    return CFBridgingRelease(v);
}

static NSDictionary *windowDesc(AXUIElementRef w) {
    CFTypeRef t = NULL;
    NSString *title = @"";
    if (AXUIElementCopyAttributeValue(w, kAXTitleAttribute, &t) == kAXErrorSuccess) title = CFBridgingRelease(t) ?: @"";
    if (![title isKindOfClass:[NSString class]]) title = @"";
    CGWindowID wid = 0;
    AXError err = _AXUIElementGetWindow(w, &wid);
    return @{@"title": title, @"window": err == kAXErrorSuccess ? @(wid) : (id)[NSNull null]};
}

static NSDictionary *closeWindows(NSDictionary *req) {
    NSRunningApplication *app = nil;
    if (req[@"pid"]) {
        app = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)SPNum(req, @"pid", 0)];
    } else if (SPStr(req, @"bundle_id")) {
        app = [NSRunningApplication runningApplicationsWithBundleIdentifier:SPStr(req, @"bundle_id")].firstObject;
    }
    if (!app) return SPError(@"close_windows: no such running app (give pid or bundle_id)");
    AXUIElementRef axApp = AXUIElementCreateApplication(app.processIdentifier);
    AXUIElementSetMessagingTimeout(axApp, 0.5);
    int closed = 0;
    for (id win in axWindows(axApp)) {
        AXUIElementRef w = (__bridge AXUIElementRef)win;
        CFTypeRef btn = NULL;
        if (AXUIElementCopyAttributeValue(w, kAXCloseButtonAttribute, &btn) != kAXErrorSuccess || !btn) continue;
        if (AXUIElementPerformAction((AXUIElementRef)btn, kAXPressAction) == kAXErrorSuccess) closed++;
        CFRelease(btn);
    }
    NSMutableArray *remaining = [NSMutableArray array];
    for (int i = 0; i < 10; ++i) {   // up to 1 s for the windows to go
        usleep(100000);
        [remaining removeAllObjects];
        for (id win in axWindows(axApp)) [remaining addObject:windowDesc((__bridge AXUIElementRef)win)];
        if (!remaining.count) break;
    }
    CFRelease(axApp);
    return @{@"pid": @(app.processIdentifier), @"closed": @(closed), @"remaining": remaining};
}

static const CGEventFlags kModifierMask = kCGEventFlagMaskAlphaShift | kCGEventFlagMaskShift | kCGEventFlagMaskControl |
    kCGEventFlagMaskAlternate | kCGEventFlagMaskCommand | kCGEventFlagMaskHelp | kCGEventFlagMaskSecondaryFn;

static NSDictionary *flagStates(void) {
    return @{@"hid": [NSString stringWithFormat:@"0x%llx", (unsigned long long)CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState)],
             @"session": [NSString stringWithFormat:@"0x%llx", (unsigned long long)CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState)]};
}

static BOOL capsOn(void) {
    return (CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState) & kCGEventFlagMaskAlphaShift) ||
           (CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState) & kCGEventFlagMaskAlphaShift);
}

static BOOL modifiersLeft(void) {
    return (CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState) & kModifierMask) ||
           (CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState) & kModifierMask);
}

static void postKey(CGKeyCode code, BOOL down) {
    CGEventRef e = CGEventCreateKeyboardEvent(NULL, code, down);
    if (!e) return;
    CGEventSetFlags(e, 0);
    CGEventPost(kCGHIDEventTap, e);
    CFRelease(e);
}

static void postMouseUp(CGEventType type, CGMouseButton b, CGPoint p) {
    CGEventRef e = CGEventCreateMouseEvent(NULL, type, p, b);
    if (!e) return;
    CGEventSetFlags(e, 0);
    CGEventPost(kCGHIDEventTap, e);
    CFRelease(e);
}

static NSString *inputSourceID(void) {
    TISInputSourceRef src = TISCopyCurrentKeyboardInputSource();
    if (!src) return nil;
    NSString *ident = (__bridge NSString *)TISGetInputSourceProperty(src, kTISPropertyInputSourceID);
    ident = [ident copy];
    CFRelease(src);
    return ident;
}

// Caps Lock through the HID system connection when key 57 did not clear it.
static void clearCapsViaIOKit(void) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    io_service_t svc = IOServiceGetMatchingService(kIOMasterPortDefault, IOServiceMatching(kIOHIDSystemClass));
#pragma clang diagnostic pop
    if (!svc) return;
    io_connect_t conn = 0;
    if (IOServiceOpen(svc, mach_task_self(), kIOHIDParamConnectType, &conn) == KERN_SUCCESS) {
        IOHIDSetModifierLockState(conn, kIOHIDCapsLockState, false);
        IOServiceClose(conn);
    }
    IOObjectRelease(svc);
}

static NSDictionary *inputReset(void) {
    NSMutableDictionary *r = [NSMutableDictionary dictionary];
    r[@"flags_before"] = flagStates();
    for (NSNumber *code in @[@56, @60, @59, @62, @58, @61, @55, @54, @63]) postKey((CGKeyCode)code.intValue, NO);
    CGEventRef cur = CGEventCreate(NULL);
    CGPoint p = cur ? CGEventGetLocation(cur) : CGPointZero;
    if (cur) CFRelease(cur);
    postMouseUp(kCGEventLeftMouseUp, kCGMouseButtonLeft, p);
    postMouseUp(kCGEventRightMouseUp, kCGMouseButtonRight, p);
    postMouseUp(kCGEventOtherMouseUp, kCGMouseButtonCenter, p);
    usleep(150000);
    NSMutableArray *caps = [NSMutableArray array];
    if (capsOn()) {
        postKey(57, YES);
        postKey(57, NO);
        usleep(200000);
        [caps addObject:capsOn() ? @"key 57: still on" : @"key 57: off"];
        if (capsOn()) {
            clearCapsViaIOKit();
            usleep(200000);
            [caps addObject:capsOn() ? @"IOHIDSetModifierLockState: still on" : @"IOHIDSetModifierLockState: off"];
        }
    }
    r[@"caps_actions"] = caps;
    r[@"flags_after"] = flagStates();
    r[@"caps_lock_after"] = @(capsOn());
    r[@"modifiers_left"] = @(modifiersLeft());
    NSString *before = inputSourceID();
    r[@"input_source_before"] = before ?: (id)[NSNull null];
    if (![before isEqual:@"com.apple.keylayout.US"]) {
        NSDictionary *filter = @{(__bridge NSString *)kTISPropertyInputSourceID: @"com.apple.keylayout.US"};
        NSArray *list = CFBridgingRelease(TISCreateInputSourceList((__bridge CFDictionaryRef)filter, true));
        if (list.count) {
            OSStatus st = TISSelectInputSource((__bridge TISInputSourceRef)list[0]);
            r[@"input_source_select_status"] = @((int)st);
            usleep(200000);
        } else {
            r[@"input_source_select_status"] = @"com.apple.keylayout.US not found";
        }
    }
    NSString *after = inputSourceID();
    r[@"input_source_after"] = after ?: (id)[NSNull null];
    return r;
}

// `input_source`: select the input source with ID `id` (enabling it first) and report the one that was current
// before (`before`) and the one that is after (`after`). Without `id` it only reports.
static NSDictionary *inputSourceCommand(NSDictionary *req) {
    NSMutableDictionary *r = [NSMutableDictionary dictionary];
    NSString *before = inputSourceID();
    r[@"before"] = before ?: (id)[NSNull null];
    NSString *wanted = [req[@"id"] isKindOfClass:[NSString class]] ? req[@"id"] : nil;
    if (wanted && ![wanted isEqual:before]) {
        NSDictionary *filter = @{(__bridge NSString *)kTISPropertyInputSourceID: wanted};
        NSArray *list = CFBridgingRelease(TISCreateInputSourceList((__bridge CFDictionaryRef)filter, true));
        if (list.count) {
            TISInputSourceRef src = (__bridge TISInputSourceRef)list[0];
            r[@"enable_status"] = @((int)TISEnableInputSource(src));
            r[@"select_status"] = @((int)TISSelectInputSource(src));
            usleep(300000);
        } else {
            r[@"select_status"] = [wanted stringByAppendingString:@" not found"];
        }
    }
    NSString *after = inputSourceID();
    r[@"after"] = after ?: (id)[NSNull null];
    return r;
}

void SPRegisterResetCommands(SPServer *server) {
    [server registerCommand:@"close_windows" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        reply(closeWindows(req));
    }];
    // main queue: the Text Input Source calls belong there
    [server registerCommand:@"input_reset" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) {
        reply(inputReset());
    }];
    [server registerCommand:@"input_source" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) {
        reply(inputSourceCommand(req));
    }];
}

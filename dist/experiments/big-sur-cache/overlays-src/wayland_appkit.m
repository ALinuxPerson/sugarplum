#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <QuartzCore/CATransaction.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <unistd.h>
#include <xpc/xpc.h>

#include "wayland_appkit.h"

static NSApplication *aqua_application(void) {
    Class application = objc_getClass("NSApplication");
    return [application sharedApplication];
}

void aqua_appkit_open_application(void) {
    CFRunLoopRef loop = CFRunLoopGetMain();
    CFRunLoopPerformBlock(loop, kCFRunLoopDefaultMode, ^{
        @autoreleasepool {
            Class descriptor = objc_getClass("NSAppleEventDescriptor");
            Class manager = objc_getClass("NSAppleEventManager");
            NSAppleEventDescriptor *event = [descriptor appleEventWithEventClass:kCoreEventClass
                eventID:kAEOpenApplication targetDescriptor:[descriptor descriptorWithProcessIdentifier:getpid()]
                returnID:kAutoGenerateReturnID transactionID:kAnyTransactionID];
            if (!event) {
                fprintf(stderr, "[skylight] could not create open-application AppleEvent\n");
                return;
            }
            AppleEvent reply = {0};
            OSErr status = [[manager sharedAppleEventManager] dispatchRawAppleEvent:event.aeDesc
                withRawReply:&reply handlerRefCon:manager];
            OSErr (*dispose)(AEDesc *) = dlsym(RTLD_DEFAULT, "AEDisposeDesc");
            if (dispose) {
                dispose(&reply);
            }
            fprintf(stderr, "[skylight] open-application AppleEvent status=%d\n", status);
        }
    });
    CFRunLoopWakeUp(loop);
}

typedef struct {
    unsigned short mac_code;
    unichar plain;
    unichar shifted;
    NSEventModifierFlags modifier;
} AquaKey;

#define KEY(mac, plain, shifted) {mac, plain, shifted, 0}
#define MOD(mac, flag) {mac, 0, 0, flag}

// Indexed by Linux evdev code. Text follows the US ANSI layout.
static const AquaKey keys[] = {
    [1] = KEY(53, 0x1b, 0x1b),
    [2] = KEY(18, '1', '!'), [3] = KEY(19, '2', '@'), [4] = KEY(20, '3', '#'),
    [5] = KEY(21, '4', '$'), [6] = KEY(23, '5', '%'), [7] = KEY(22, '6', '^'),
    [8] = KEY(26, '7', '&'), [9] = KEY(28, '8', '*'), [10] = KEY(25, '9', '('),
    [11] = KEY(29, '0', ')'), [12] = KEY(27, '-', '_'), [13] = KEY(24, '=', '+'),
    [14] = KEY(51, 0x7f, 0x7f), [15] = KEY(48, '\t', '\t'),
    [16] = KEY(12, 'q', 'Q'), [17] = KEY(13, 'w', 'W'), [18] = KEY(14, 'e', 'E'),
    [19] = KEY(15, 'r', 'R'), [20] = KEY(17, 't', 'T'), [21] = KEY(16, 'y', 'Y'),
    [22] = KEY(32, 'u', 'U'), [23] = KEY(34, 'i', 'I'), [24] = KEY(31, 'o', 'O'),
    [25] = KEY(35, 'p', 'P'), [26] = KEY(33, '[', '{'), [27] = KEY(30, ']', '}'),
    [28] = KEY(36, '\r', '\r'), [29] = MOD(59, NSEventModifierFlagControl),
    [30] = KEY(0, 'a', 'A'), [31] = KEY(1, 's', 'S'), [32] = KEY(2, 'd', 'D'),
    [33] = KEY(3, 'f', 'F'), [34] = KEY(5, 'g', 'G'), [35] = KEY(4, 'h', 'H'),
    [36] = KEY(38, 'j', 'J'), [37] = KEY(40, 'k', 'K'), [38] = KEY(37, 'l', 'L'),
    [39] = KEY(41, ';', ':'), [40] = KEY(39, '\'', '"'), [41] = KEY(50, '`', '~'),
    [42] = MOD(56, NSEventModifierFlagShift), [43] = KEY(42, '\\', '|'),
    [44] = KEY(6, 'z', 'Z'), [45] = KEY(7, 'x', 'X'), [46] = KEY(8, 'c', 'C'),
    [47] = KEY(9, 'v', 'V'), [48] = KEY(11, 'b', 'B'), [49] = KEY(45, 'n', 'N'),
    [50] = KEY(46, 'm', 'M'), [51] = KEY(43, ',', '<'), [52] = KEY(47, '.', '>'),
    [53] = KEY(44, '/', '?'), [54] = MOD(60, NSEventModifierFlagShift),
    [55] = KEY(67, '*', '*'), [56] = MOD(58, NSEventModifierFlagOption),
    [57] = KEY(49, ' ', ' '),
    [71] = KEY(89, '7', '7'), [72] = KEY(91, '8', '8'), [73] = KEY(92, '9', '9'),
    [74] = KEY(78, '-', '-'), [75] = KEY(86, '4', '4'), [76] = KEY(87, '5', '5'),
    [77] = KEY(88, '6', '6'), [78] = KEY(69, '+', '+'), [79] = KEY(83, '1', '1'),
    [80] = KEY(84, '2', '2'), [81] = KEY(85, '3', '3'), [82] = KEY(82, '0', '0'),
    [83] = KEY(65, '.', '.'), [96] = KEY(76, 0x03, 0x03),
    [97] = MOD(62, NSEventModifierFlagControl), [98] = KEY(75, '/', '/'),
    [100] = MOD(61, NSEventModifierFlagOption),
    [103] = KEY(126, NSUpArrowFunctionKey, NSUpArrowFunctionKey),
    [105] = KEY(123, NSLeftArrowFunctionKey, NSLeftArrowFunctionKey),
    [106] = KEY(124, NSRightArrowFunctionKey, NSRightArrowFunctionKey),
    [108] = KEY(125, NSDownArrowFunctionKey, NSDownArrowFunctionKey),
    [111] = KEY(117, NSDeleteFunctionKey, NSDeleteFunctionKey),
    [117] = KEY(81, '=', '='),
    [125] = MOD(55, NSEventModifierFlagCommand), [126] = MOD(54, NSEventModifierFlagCommand),
};

static NSEventModifierFlags flags;
static BOOL modifiers_down[sizeof(keys) / sizeof(keys[0])];
static BOOL left_down;
static BOOL right_down;
static NSInteger event_number;
static NSInteger left_event_number;
static NSInteger right_event_number;
static BOOL repaint_pending;

void aqua_appkit_schedule_repaint(void) {
    dispatch_queue_t main_queue = dispatch_get_main_queue();
    if (!pthread_main_np()) {
        dispatch_async(main_queue, ^{
            aqua_appkit_schedule_repaint();
        });
        return;
    }
    if (repaint_pending) {
        return;
    }
    repaint_pending = YES;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_MSEC), main_queue, ^{
        @autoreleasepool {
            [aqua_application() updateWindows];
            Class transaction = objc_getClass("CATransaction");
            [transaction flush];
            aqua_repaint_layer_windows();
            repaint_pending = NO;
        }
    });
}

static const NSEventMask tracking_events = NSEventMaskLeftMouseUp | NSEventMaskLeftMouseDragged |
    NSEventMaskRightMouseUp | NSEventMaskRightMouseDragged;
static NSEvent *(*next_native_event)(id, SEL, NSEventMask, NSDate *, NSString *, BOOL);
static NSMutableArray<NSEvent *> *tracking_queue;
static NSInteger tracking_window;
static BOOL waiting_for_tracking_event;

static NSEvent *take_tracking_event(NSEventMask mask, BOOL dequeue) {
    for (NSUInteger i = 0; i < tracking_queue.count; ++i) {
        NSEvent *event = [tracking_queue objectAtIndex:i];
        if (mask & (1ULL << event.type)) {
            if (dequeue) {
                [[event retain] autorelease];
                [tracking_queue removeObjectAtIndex:i];
            }
            return event;
        }
    }
    return nil;
}

static NSEvent *next_wayland_event(id application, SEL cmd, NSEventMask mask, NSDate *until,
                                  NSString *mode, BOOL dequeue) {
    if (!tracking_window || !(mask & tracking_events)) {
        return next_native_event(application, cmd, mask, until, mode, dequeue);
    }
    NSEvent *event = take_tracking_event(mask, dequeue);
    NSTimeInterval timeout = MIN(until.timeIntervalSinceNow, 5.0);
    if (!event && timeout > 0) {
        // NSCell enters a nested event loop during sendEvent: for mouse-down.
        // Let the main loop deliver the Wayland release into this queue.
        waiting_for_tracking_event = YES;
        CFRunLoopRunInMode((CFStringRef)mode, timeout, false);
        waiting_for_tracking_event = NO;
        event = take_tracking_event(mask, dequeue);
    }
    return event;
}

static void send_wayland_event(NSApplication *app, NSEvent *event) {
    if (event.type == NSEventTypeLeftMouseDown || event.type == NSEventTypeRightMouseDown) {
        if (!next_native_event) {
            Class array = objc_getClass("NSMutableArray");
            tracking_queue = [array new];
            Method method = class_getInstanceMethod(objc_getClass("NSApplication"),
                @selector(nextEventMatchingMask:untilDate:inMode:dequeue:));
            next_native_event = (void *)method_setImplementation(method, (IMP)next_wayland_event);
        }
        if (!tracking_window) {
            tracking_window = event.windowNumber;
            [app sendEvent:event];
            tracking_window = 0;
            [tracking_queue removeAllObjects];
            return;
        }
    }
    if (tracking_window == event.windowNumber && (tracking_events & (1ULL << event.type))) {
        [tracking_queue addObject:event];
        if (waiting_for_tracking_event) {
            CFRunLoopStop(CFRunLoopGetMain());
        }
        return;
    }
    [app sendEvent:event];
}

static NSEvent *aqua_key_event(Class event_class, AquaIpcMsg input, NSPoint point,
                              NSInteger number, NSTimeInterval timestamp) {
    // Smithay's key_code() reports XKB keycodes, which are evdev + 8.
    if (input.w < 8 || input.w - 8 >= sizeof(keys) / sizeof(keys[0])) {
        return nil;
    }
    unsigned int code = input.w - 8;
    AquaKey key = keys[code];
    if (!key.plain && !key.modifier) {
        return nil;
    }
    NSEventType type = input.arg0 ? NSEventTypeKeyDown : NSEventTypeKeyUp;
    if (key.modifier) {
        modifiers_down[code] = input.arg0 != 0;
        flags = 0;
        for (size_t i = 0; i < sizeof(keys) / sizeof(keys[0]); i++) {
            if (modifiers_down[i]) {
                flags |= keys[i].modifier;
            }
        }
        type = NSEventTypeFlagsChanged;
    }
    unichar ch = flags & NSEventModifierFlagShift ? key.shifted : key.plain;
    Class string = objc_getClass("NSString");
    NSString *characters = [string stringWithCharacters:&ch length:ch != 0];
    return [event_class keyEventWithType:type location:point modifierFlags:flags
        timestamp:timestamp windowNumber:number context:nil characters:characters
        charactersIgnoringModifiers:characters isARepeat:NO keyCode:key.mac_code];
}

static NSEvent *aqua_mouse_event(Class event_class, AquaIpcMsg input, NSPoint point,
                                NSInteger number, NSTimeInterval timestamp) {
    NSEventType type;
    NSInteger number_for_event = 0;
    if (input.op == AQUA_OP_POINTER_MOTION) {
        type = left_down ? NSEventTypeLeftMouseDragged :
            right_down ? NSEventTypeRightMouseDragged : NSEventTypeMouseMoved;
        number_for_event = left_down ? left_event_number : right_down ? right_event_number : 0;
    } else if (input.w == 0x110) {
        left_down = input.arg0 != 0;
        type = left_down ? NSEventTypeLeftMouseDown : NSEventTypeLeftMouseUp;
        if (left_down) {
            left_event_number = ++event_number;
        }
        number_for_event = left_event_number;
    } else if (input.w == 0x111) {
        right_down = input.arg0 != 0;
        type = right_down ? NSEventTypeRightMouseDown : NSEventTypeRightMouseUp;
        if (right_down) {
            right_event_number = ++event_number;
        }
        number_for_event = right_event_number;
    } else {
        return nil;
    }
    return [event_class mouseEventWithType:type location:point modifierFlags:flags
        timestamp:timestamp windowNumber:number context:nil eventNumber:number_for_event
        clickCount:input.op == AQUA_OP_POINTER_BUTTON ? 1 : 0
        pressure:(left_down || right_down) ? 1.0 : 0.0];
}

void aqua_appkit_post_input(AquaIpcMsg input, double x, double y) {
    CFRunLoopRef loop = CFRunLoopGetMain();
    CFRunLoopPerformBlock(loop, kCFRunLoopCommonModes, ^{
        @autoreleasepool {
            NSApplication *app = aqua_application();
            NSWindow *window = [app windowWithWindowNumber:input.wid];
            if (!window || !app.running) {
                return;
            }
            Class event_class = objc_getClass("NSEvent");
            Class process_info_class = objc_getClass("NSProcessInfo");
            NSTimeInterval timestamp = [[process_info_class processInfo] systemUptime];
            NSPoint point = NSMakePoint(x, y);
            NSEvent *event = input.op == AQUA_OP_KEYBOARD_KEY
                ? aqua_key_event(event_class, input, point, input.wid, timestamp)
                : aqua_mouse_event(event_class, input, point, input.wid, timestamp);
            if (!event) {
                return;
            }
            if (window.visible && !window.keyWindow &&
                (event.type == NSEventTypeLeftMouseDown || event.type == NSEventTypeKeyDown)) {
                [window makeKeyWindow];
            }
            if (input.op != AQUA_OP_POINTER_MOTION) {
                fprintf(stderr, "[skylight] Wayland input op=%u wid=%u code=%u pressed=%d point=(%.0f,%.0f)\n",
                        input.op, input.wid, input.w, input.arg0, x, y);
            }
            // Post directly to AppKit because the SkyLight event port and
            // AppKit's WindowServer-backed dequeue path are still stubs.
            send_wayland_event(app, event);
            if (input.op != AQUA_OP_POINTER_MOTION || left_down || right_down) {
                aqua_appkit_schedule_repaint();
            }
        }
    });
    CFRunLoopWakeUp(loop);
}

// Tell launchservicesd this app is now front; async on a private queue so the
// main thread never blocks on LaunchServices.
static void aqua_notify_launchservices_front(void) {
    static xpc_connection_t conn;
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        queue = dispatch_queue_create("aqua.lsd-front", DISPATCH_QUEUE_SERIAL);
        conn = xpc_connection_create_mach_service("com.apple.coreservices.launchservicesd", queue, 0);
        xpc_connection_set_event_handler(conn, ^(xpc_object_t event) {
            if (xpc_get_type(event) == XPC_TYPE_ERROR) {
                fprintf(stderr, "[skylight] launchservicesd connection error: %s\n",
                        xpc_dictionary_get_string(event, XPC_ERROR_KEY_DESCRIPTION) ?: "?");
            }
        });
        xpc_connection_resume(conn);
    });
    xpc_object_t msg = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(msg, "darling-op", "aqua-set-front");
    xpc_connection_send_message_with_reply(conn, msg, queue, ^(xpc_object_t reply) {
        long long err = xpc_get_type(reply) == XPC_TYPE_DICTIONARY
            ? xpc_dictionary_get_int64(reply, "err") : -1;
        fprintf(stderr, "[skylight] launchservicesd aqua-set-front err=%lld\n", err);
    });
    xpc_release(msg);
}

void aqua_appkit_set_active(int active) {
    CFRunLoopRef loop = CFRunLoopGetMain();
    CFRunLoopPerformBlock(loop, kCFRunLoopCommonModes, ^{
        @autoreleasepool {
            NSApplication *app = aqua_application();
            fprintf(stderr, "[skylight] app activation request=%d before=%d\n", active, app.active);
            const char *mode = getenv("AQUA_ACTIVATION_MODE");
            if (mode && !strcmp(mode, "api")) {
                if (active) {
                    [app activateIgnoringOtherApps:YES];
                } else {
                    [app deactivate];
                }
            } else if ((int)app.active != (active != 0)) {
                Class event_class = objc_getClass("NSEvent");
                Class process_info_class = objc_getClass("NSProcessInfo");
                NSTimeInterval timestamp = [[process_info_class processInfo] systemUptime];
                NSEvent *event = [event_class otherEventWithType:NSEventTypeAppKitDefined
                                                        location:NSMakePoint(0, 0)
                                                   modifierFlags:0
                                                       timestamp:timestamp
                                                    windowNumber:0
                                                         context:nil
                                                         subtype:(active ? NSEventSubtypeApplicationActivated
                                                                         : NSEventSubtypeApplicationDeactivated)
                                                           data1:0
                                                           data2:0];
                [app sendEvent:event];
            }
            if (active) {
                if (!app.keyWindow) {
                    for (NSWindow *window in app.orderedWindows) {
                        if (window.visible && window.canBecomeKeyWindow &&
                            ![window.title isEqualToString:@"Menubar"]) {
                            [window makeKeyWindow];
                            break;
                        }
                    }
                }
            }
            if (active) {
                aqua_notify_launchservices_front();
            }
            fprintf(stderr, "[skylight] app activation after=%d keyWindow=%ld\n", app.active,
                    (long)(app.keyWindow ? app.keyWindow.windowNumber : 0));
            aqua_appkit_schedule_repaint();
        }
    });
    CFRunLoopWakeUp(loop);
}

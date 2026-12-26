// SugarplumProbe: `test` scenarios the probe stages on itself so a tracer or screenshot can observe
// how AppKit/HIToolbox talk to WindowServer. Request: {"cmd":"test","scenario":NAME,...}.
//   activate, window, panel, tooltip, status_item, close_key, menubar_titles, sheet, modal, popup_menu, close
// Every reply carries `windows` (this process's CGWindows after the step) and `new_windows` (the
// ones that appeared during it). Coordinates are global points, origin top-left.
#import "SPCommon.h"

#import <AppKit/AppKit.h>
#import <unistd.h>

static NSMutableArray<NSWindow *> *gTestWindows;
static NSAlert *gSheetAlert;
static NSWindow *gSheetParent;
static NSMenu *gPopupMenu;
static BOOL gModalActive;
static NSStatusItem *gStatusItem;

@interface SPStatusTarget : NSObject
- (void)statusAction:(id)sender;
@end
@implementation SPStatusTarget
- (void)statusAction:(id)sender {
    SPStatusItemActionBump();
}
@end
static SPStatusTarget *gStatusTarget;

static NSArray *ownWindows(void) {
    NSArray *src = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionAll, kCGNullWindowID));
    NSMutableArray *out = [NSMutableArray array];
    int pid = getpid();
    for (NSDictionary *w in src) {
        if ([w[(id)kCGWindowOwnerPID] intValue] != pid) continue;
        [out addObject:@{@"number": w[(id)kCGWindowNumber] ?: @0, @"layer": w[(id)kCGWindowLayer] ?: @0,
                         @"bounds": w[(id)kCGWindowBounds] ?: @{}, @"onscreen": @([w[(id)kCGWindowIsOnscreen] boolValue]),
                         @"name": w[(id)kCGWindowName] ?: [NSNull null], @"alpha": w[(id)kCGWindowAlpha] ?: @1}];
    }
    return out;
}

static NSSet *idsOf(NSArray *windows) {
    NSMutableSet *s = [NSMutableSet set];
    for (NSDictionary *w in windows) [s addObject:w[@"number"]];
    return s;
}

static NSDictionary *withWindows(NSDictionary *base, NSSet *before) {
    NSArray *now = ownWindows();
    NSMutableArray *fresh = [NSMutableArray array];
    for (NSDictionary *w in now) {
        if (![before containsObject:w[@"number"]]) [fresh addObject:w];
    }
    NSMutableDictionary *r = [base mutableCopy];
    r[@"windows"] = now;
    r[@"new_windows"] = fresh;
    r[@"app_active"] = @(NSApp.active);
    return r;
}

static CGFloat primaryHeight(void) {
    return NSScreen.screens.firstObject.frame.size.height;
}

static NSRect frameFrom(NSDictionary *req, NSRect fallbackTopLeft) {
    CGFloat x = SPNum(req, @"x", fallbackTopLeft.origin.x), y = SPNum(req, @"y", fallbackTopLeft.origin.y);
    CGFloat w = SPNum(req, @"w", fallbackTopLeft.size.width), h = SPNum(req, @"h", fallbackTopLeft.size.height);
    return NSMakeRect(x, primaryHeight() - y - h, w, h);
}

static NSWindow *makeTestWindow(NSDictionary *req) {
    if (!gTestWindows) gTestWindows = [NSMutableArray array];
    NSWindow *w = [[NSWindow alloc] initWithContentRect:frameFrom(req, NSMakeRect(220, 160, 480, 320))
                                              styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
    w.title = SPStr(req, @"title") ?: @"Sugarplum Test Window";
    w.releasedWhenClosed = NO;
    NSTextField *label = [NSTextField labelWithString:@"Sugarplum probe test window"];
    label.frame = NSMakeRect(20, 20, 300, 24);
    [w.contentView addSubview:label];
    [w makeKeyAndOrderFront:nil];
    [gTestWindows addObject:w];
    return w;
}

static NSMenu *buildMenu(NSArray<NSString *> *titles) {
    NSMenu *main = [[NSMenu alloc] initWithTitle:@""];
    NSMenuItem *appItem = [[NSMenuItem alloc] initWithTitle:@"SugarplumProbe" action:nil keyEquivalent:@""];
    NSMenu *appMenu = [[NSMenu alloc] initWithTitle:@"SugarplumProbe"];
    [appMenu addItemWithTitle:@"Quit SugarplumProbe" action:@selector(terminate:) keyEquivalent:@"q"];
    appItem.submenu = appMenu;
    [main addItem:appItem];
    for (NSString *t in titles) {
        NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:t action:nil keyEquivalent:@""];
        NSMenu *sub = [[NSMenu alloc] initWithTitle:t];
        for (int i = 1; i <= 3; ++i) {
            [sub addItemWithTitle:[NSString stringWithFormat:@"%@ Item %d", t, i] action:@selector(noop:) keyEquivalent:i == 1 ? [t substringToIndex:1].lowercaseString : @""];
            if (i == 2) [sub addItem:[NSMenuItem separatorItem]];
        }
        item.submenu = sub;
        [main addItem:item];
    }
    return main;
}

// A rect in global top-left points from an AppKit screen rect (bottom-left origin).
static NSDictionary *topLeftRect(NSRect r) {
    return @{@"x": @(r.origin.x), @"y": @(primaryHeight() - NSMaxY(r)), @"w": @(r.size.width), @"h": @(r.size.height)};
}

static NSPanel *makePanel(NSDictionary *req) {
    if (!gTestWindows) gTestWindows = [NSMutableArray array];
    NSUInteger mask = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable;
    if (SPBool(req, @"nonactivating", NO)) mask |= NSWindowStyleMaskNonactivatingPanel;
    NSPanel *p = [[NSPanel alloc] initWithContentRect:frameFrom(req, NSMakeRect(780, 160, 300, 160))
                                            styleMask:mask backing:NSBackingStoreBuffered defer:NO];
    p.title = SPStr(req, @"title") ?: @"Sugarplum Test Panel";
    p.releasedWhenClosed = NO;
    p.floatingPanel = SPBool(req, @"floating", YES);
    p.becomesKeyOnlyIfNeeded = SPBool(req, @"becomes_key_only_if_needed", NO);
    p.hidesOnDeactivate = SPBool(req, @"hides_on_deactivate", NO);
    NSTextField *field = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 100, 240, 24)];
    field.editable = YES;
    field.bezeled = YES;
    [p.contentView addSubview:field];
    NSButton *button = [NSButton buttonWithTitle:@"Button" target:nil action:nil];
    button.frame = NSMakeRect(20, 50, 120, 28);
    [p.contentView addSubview:button];
    [p makeKeyAndOrderFront:nil];
    [gTestWindows addObject:p];
    return p;
}

static void removeStatusItem(void) {
    if (gStatusItem) [NSStatusBar.systemStatusBar removeStatusItem:gStatusItem];
    gStatusItem = nil;
}

static void closeAll(void) {
    if (gModalActive) [NSApp abortModal];
    [gPopupMenu cancelTracking];
    if (gSheetAlert && gSheetParent) [gSheetParent endSheet:gSheetAlert.window];
    gSheetAlert = nil;
    gSheetParent = nil;
    for (NSWindow *w in gTestWindows) [w close];
    [gTestWindows removeAllObjects];
    removeStatusItem();
}

static void replyLater(double delay, SPReply reply, NSSet *before, NSDictionary *(^base)(void)) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(delay * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        reply(withWindows(base(), before));
    });
}

// While a menu or modal session tracks events the main queue is not serviced, so the reply goes out
// from a background queue (CGWindowList is thread-safe) and the teardown from a common-modes timer.
static void replyInTracking(double delay, SPReply reply, NSSet *before, NSDictionary *(^base)(void), NSWindow *window) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(delay * NSEC_PER_SEC)),
                   dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSMutableDictionary *r = [base() mutableCopy];
        if (window) r[@"modal_window_number"] = @(window.windowNumber);
        reply(withWindows(r, before));
    });
}

static void endInTracking(double seconds, void (^end)(void)) {
    NSTimer *t = [NSTimer timerWithTimeInterval:seconds repeats:NO block:^(NSTimer *timer) { end(); }];
    [[NSRunLoop mainRunLoop] addTimer:t forMode:NSRunLoopCommonModes];
}

static void runScenario(NSDictionary *req, SPReply reply) {
    NSString *name = SPStr(req, @"scenario");
    NSSet *before = idsOf(ownWindows());
    double settle = SPNum(req, @"settle", 0.4);

    if ([name isEqual:@"activate"]) {
        [NSApp activateIgnoringOtherApps:YES];
        replyLater(settle, reply, before, ^{ return @{@"scenario": name}; });
    } else if ([name isEqual:@"window"]) {
        NSWindow *w = makeTestWindow(req);
        if (SPBool(req, @"activate", YES)) [NSApp activateIgnoringOtherApps:YES];
        replyLater(settle, reply, before, ^{ return @{@"scenario": name, @"window_number": @(w.windowNumber)}; });
    } else if ([name isEqual:@"panel"]) {
        NSPanel *p = makePanel(req);
        if (SPBool(req, @"activate", YES)) [NSApp activateIgnoringOtherApps:YES];
        replyLater(settle, reply, before, ^{
            return @{@"scenario": name, @"panel_window_number": @(p.windowNumber), @"level": @(p.level)};
        });
    } else if ([name isEqual:@"tooltip"]) {
        NSWindow *w = makeTestWindow(req);
        NSButton *button = [NSButton buttonWithTitle:@"Hover me" target:nil action:nil];
        NSSize cs = [w.contentView bounds].size;
        button.frame = NSMakeRect(MAX(0, (cs.width - 200) / 2), MAX(0, (cs.height - 60) / 2), 200, 60);
        button.toolTip = @"Sugarplum tooltip";
        [w.contentView addSubview:button];
        if (SPBool(req, @"activate", YES)) [NSApp activateIgnoringOtherApps:YES];
        replyLater(settle, reply, before, ^{
            NSRect r = [w convertRectToScreen:[button convertRect:button.bounds toView:nil]];
            return @{@"scenario": name, @"window_number": @(w.windowNumber),
                     @"tooltip_target": @{@"x": @(NSMidX(r)), @"y": @(primaryHeight() - NSMidY(r))}};
        });
    } else if ([name isEqual:@"status_item"]) {
        removeStatusItem();
        gStatusItem = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
        gStatusItem.button.title = @"SP";
        if (SPBool(req, @"menu", NO)) {
            NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Status"];
            for (NSString *t in @[@"One", @"Two"]) [menu addItemWithTitle:t action:@selector(noop:) keyEquivalent:@""];
            gStatusItem.menu = menu;
        } else {
            if (!gStatusTarget) gStatusTarget = [[SPStatusTarget alloc] init];
            gStatusItem.button.target = gStatusTarget;
            gStatusItem.button.action = @selector(statusAction:);
        }
        if (SPBool(req, @"activate", NO)) [NSApp activateIgnoringOtherApps:YES];
        replyLater(settle, reply, before, ^{
            NSWindow *sw = gStatusItem.button.window;
            return @{@"scenario": name, @"status_window_number": sw ? @(sw.windowNumber) : (id)[NSNull null],
                     @"status_frame": sw ? topLeftRect(sw.frame) : (id)[NSNull null]};
        });
    } else if ([name isEqual:@"close_key"]) {
        NSWindow *k = NSApp.keyWindow;
        NSInteger closed = k ? k.windowNumber : 0;
        [k close];
        if (k) [gTestWindows removeObject:k];
        replyLater(settle, reply, before, ^{
            return @{@"scenario": name, @"closed_window_number": closed ? @(closed) : (id)[NSNull null],
                     @"key_window": NSApp.keyWindow ? @(NSApp.keyWindow.windowNumber) : (id)[NSNull null],
                     @"main_window": NSApp.mainWindow ? @(NSApp.mainWindow.windowNumber) : (id)[NSNull null]};
        });
    } else if ([name isEqual:@"menubar_titles"]) {
        NSArray *titles = [req[@"titles"] isKindOfClass:[NSArray class]] ? req[@"titles"] : @[@"Alpha", @"Beta", @"Gamma"];
        NSApp.mainMenu = buildMenu(titles);
        if (SPBool(req, @"activate", YES)) [NSApp activateIgnoringOtherApps:YES];
        replyLater(settle, reply, before, ^{ return @{@"scenario": name, @"titles": titles}; });
    } else if ([name isEqual:@"sheet"]) {
        NSWindow *parent = gTestWindows.lastObject ?: makeTestWindow(req);
        [NSApp activateIgnoringOtherApps:YES];
        NSAlert *alert = [[NSAlert alloc] init];
        alert.messageText = SPStr(req, @"message") ?: @"Sugarplum test sheet";
        [alert addButtonWithTitle:@"OK"];
        [alert addButtonWithTitle:@"Cancel"];
        gSheetAlert = alert;
        gSheetParent = parent;
        [alert beginSheetModalForWindow:parent completionHandler:^(NSModalResponse r) {}];
        replyLater(settle, reply, before, ^{
            return @{@"scenario": name, @"parent_window_number": @(parent.windowNumber), @"sheet_window_number": @(alert.window.windowNumber)};
        });
    } else if ([name isEqual:@"modal"]) {
        double seconds = SPNum(req, @"modal_seconds", 8);
        [NSApp activateIgnoringOtherApps:YES];
        NSAlert *alert = [[NSAlert alloc] init];
        alert.messageText = SPStr(req, @"message") ?: @"Sugarplum test modal";
        [alert addButtonWithTitle:@"OK"];
        // runModal blocks this block, but the main queue keeps draining in the modal run loop mode.
        replyInTracking(settle, reply, before, ^{ return @{@"scenario": name, @"auto_abort_seconds": @(seconds)}; }, alert.window);
        endInTracking(seconds, ^{ if (gModalActive) [NSApp abortModal]; });
        gModalActive = YES;
        [alert runModal];
        gModalActive = NO;
    } else if ([name isEqual:@"popup_menu"]) {
        double seconds = SPNum(req, @"menu_seconds", 6);
        if (SPBool(req, @"activate", NO)) [NSApp activateIgnoringOtherApps:YES];
        NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Popup"];
        for (NSString *t in @[@"First", @"Second", @"Third"]) [menu addItemWithTitle:t action:@selector(noop:) keyEquivalent:@""];
        gPopupMenu = menu;
        NSPoint at = NSMakePoint(SPNum(req, @"x", 400), primaryHeight() - SPNum(req, @"y", 300));
        replyInTracking(settle, reply, before, ^{ return @{@"scenario": name, @"menu_seconds": @(seconds)}; }, nil);
        endInTracking(seconds, ^{ [menu cancelTracking]; });
        [menu popUpMenuPositioningItem:nil atLocation:at inView:nil];
        gPopupMenu = nil;
    } else if ([name isEqual:@"close"]) {
        closeAll();
        replyLater(0.2, reply, before, ^{ return @{@"scenario": name}; });
    } else {
        reply(SPError(@"unknown scenario %@ (activate window panel tooltip status_item close_key menubar_titles sheet modal popup_menu close)", name ?: @"(none)"));
    }
}

void SPRegisterScenarioCommands(SPServer *server) {
    [server registerCommand:@"test" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) {
        runScenario(req, reply);
    }];
}

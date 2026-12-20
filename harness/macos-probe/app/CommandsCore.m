// SugarplumProbe: ping, help, trace (dlopen of the tracer) and quit.
#import "SPCommon.h"

#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <dlfcn.h>
#import <unistd.h>

void SPRegisterCoreCommands(SPServer *server) {
    [server registerCommand:@"ping" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        reply(@{@"pong": @YES, @"pid": @(getpid()), @"uid": @(getuid()),
                @"version": @"1", @"commands": SPServer.shared.commandNames,
                @"permissions": @{@"accessibility": AXIsProcessTrusted() ? @YES : @NO,
                                  @"screen_capture": CGPreflightScreenCaptureAccess() ? @YES : @NO,
                                  @"listen_event": CGPreflightListenEventAccess() ? @YES : @NO,
                                  @"post_event": CGPreflightPostEventAccess() ? @YES : @NO},
                @"tracer_inserted": getenv("DYLD_INSERT_LIBRARIES") ? @YES : @NO});
    }];

    // dlopen() the tracer. Its constructor runs and opens the trace file, but dyld only applies a
    // dylib's __interpose tuples when it is inserted at launch, so nothing is intercepted from here:
    // launch the probe with launch.sh --trace instead. The reply says what actually happened.
    [server registerCommand:@"trace" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        NSString *path = SPStr(req, @"path") ?: [NSHomeDirectory() stringByAppendingPathComponent:@"sugarplum-probe/libsugarplum-trace.dylib"];
        void *h = dlopen(path.fileSystemRepresentation, RTLD_NOW);
        if (!h) {
            reply(SPError(@"dlopen %@: %s", path, dlerror()));
            return;
        }
        reply(@{@"loaded": @YES, @"path": path,
                @"warning": @"dlopen'd interposers are not applied by dyld; launch the probe with launch.sh --trace to trace it"});
    }];

    // activate_app {pid | bundle_id}: bring another app to the front (NSRunningApplication).
    // Also `apps`: the running GUI apps with pid, bundle id and active flag.
    [server registerCommand:@"activate_app" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) {
        NSRunningApplication *app = nil;
        if (req[@"pid"]) {
            app = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)SPNum(req, @"pid", 0)];
        } else if (SPStr(req, @"bundle_id")) {
            app = [NSRunningApplication runningApplicationsWithBundleIdentifier:SPStr(req, @"bundle_id")].firstObject;
        }
        if (!app) {
            reply(SPError(@"activate_app: no such running app (give pid or bundle_id)"));
            return;
        }
        BOOL ok = [app activateWithOptions:NSApplicationActivateIgnoringOtherApps | NSApplicationActivateAllWindows];
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(SPNum(req, @"settle", 0.5) * NSEC_PER_SEC)),
                       dispatch_get_main_queue(), ^{
            reply(@{@"requested": ok ? @YES : @NO, @"pid": @(app.processIdentifier), @"active": app.active ? @YES : @NO,
                    @"frontmost_pid": @(NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier)});
        });
    }];
    [server registerCommand:@"apps" queue:SPQueueMain handler:^(NSDictionary *req, SPReply reply) {
        NSMutableArray *out = [NSMutableArray array];
        for (NSRunningApplication *a in NSWorkspace.sharedWorkspace.runningApplications) {
            if (a.activationPolicy == NSApplicationActivationPolicyProhibited && !SPBool(req, @"all", NO)) continue;
            [out addObject:@{@"pid": @(a.processIdentifier), @"bundle_id": a.bundleIdentifier ?: [NSNull null],
                             @"name": a.localizedName ?: [NSNull null], @"active": a.active ? @YES : @NO,
                             @"policy": @(a.activationPolicy)}];
        }
        reply(@{@"apps": out});
    }];

    [server registerCommand:@"quit" queue:SPQueueBackground handler:^(NSDictionary *req, SPReply reply) {
        reply(@{@"quitting": @YES});
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 200 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
            exit(0);
        });
    }];
}

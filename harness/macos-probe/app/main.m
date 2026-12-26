// SugarplumProbe: a normal AppKit app (bundle org.sugarplum.probe, not LSUIElement) so it can own a
// menu bar. It serves the JSON protocol described in harness/macos-probe/README.md on a Unix socket
// (SUGARPLUM_HARNESS_PROBE_SOCKET, default /tmp/sugarplum-probe.sock, mode 0600).
#import "SPCommon.h"

#import <AppKit/AppKit.h>

@interface SPAppDelegate : NSObject <NSApplicationDelegate>
@end

// Held for the app's lifetime: without it App Nap stretches the usleep() calls of the post commands
// to ~10 s whenever the probe is not the frontmost app.
static id gActivity;

@implementation SPAppDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    gActivity = [[NSProcessInfo processInfo]
        beginActivityWithOptions:(NSActivityUserInitiatedAllowingIdleSystemSleep | NSActivityLatencyCritical)
                          reason:@"sugarplum probe"];
    SPServer *server = SPServer.shared;
    SPRegisterCoreCommands(server);
    SPRegisterQueryCommands(server);
    SPRegisterInputCommands(server);
    SPRegisterScenarioCommands(server);
    SPRegisterStateCommands(server);
    SPRegisterResetCommands(server);
    SPRegisterOrderingCommands(server);
    const char *envPath = getenv("SUGARPLUM_HARNESS_PROBE_SOCKET");
    NSString *path = envPath && *envPath ? @(envPath) : @"/tmp/sugarplum-probe.sock";
    NSString *err = nil;
    if (![server startOnPath:path error:&err]) {
        NSLog(@"SugarplumProbe: %@", err);
        exit(1);
    }
    NSLog(@"SugarplumProbe: listening on %@ (pid %d)", path, getpid());
}
- (void)noop:(id)sender {}  // target of the test menu items, so they validate as enabled
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {
    return NO;
}
@end

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        app.activationPolicy = NSApplicationActivationPolicyRegular;
        SPAppDelegate *delegate = [[SPAppDelegate alloc] init];
        app.delegate = delegate;
        [app run];
    }
    return 0;
}

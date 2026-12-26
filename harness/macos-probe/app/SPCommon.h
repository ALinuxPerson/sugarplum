// SugarplumProbe: shared types. Commands register a handler with the server; the handler gets the
// request dictionary and calls `reply` exactly once (from any thread) with a result dictionary
// (the server adds "ok") or an SPError(...) dictionary.
#import <Foundation/Foundation.h>

typedef void (^SPReply)(NSDictionary *result);
typedef void (^SPHandler)(NSDictionary *req, SPReply reply);

typedef NS_ENUM(NSInteger, SPQueue) {
    SPQueueMain,        // AppKit work
    SPQueueBackground,  // anything that sleeps or blocks (input posting, captures)
};

@interface SPServer : NSObject
+ (instancetype)shared;
- (void)registerCommand:(NSString *)name queue:(SPQueue)queue handler:(SPHandler)handler;
- (BOOL)startOnPath:(NSString *)path error:(NSString **)error;
@property(readonly) NSArray<NSString *> *commandNames;
@end

// Registration entry points, one per Commands*.m file.
void SPRegisterCoreCommands(SPServer *server);
void SPRegisterQueryCommands(SPServer *server);
void SPRegisterInputCommands(SPServer *server);
void SPRegisterScenarioCommands(SPServer *server);
void SPRegisterResetCommands(SPServer *server);   // close_windows, input_reset, input_source
void SPRegisterStateCommands(SPServer *server);   // also installs the mouse-down and activation logs (main thread)
void SPRegisterOrderingCommands(SPServer *server); // raw SkyLight ordering and transaction tests (also installs the all-events monitor)
// CGWindowListCopyWindowInfo entries in stacking order: the on-screen windows front to back (the order of
// kCGWindowListOptionOnScreenOnly; kCGWindowListOptionAll is NOT in stacking order), each with "sp_z" (0 = frontmost),
// then, when `all`, the windows only the All list has (off screen) with "sp_z" NSNull, in the order reported.
// pid > 0 keeps only that process's windows (z still counts every on-screen window).
NSArray<NSDictionary *> *SPWindowListOrdered(BOOL all, int pid);
extern NSString *const SPWindowOrderNote;
void SPStatusItemActionBump(void);                // the status item button's action counts itself here

NSDictionary *SPError(NSString *format, ...) NS_FORMAT_FUNCTION(1, 2);
// Converts an NS/CF object graph into something NSJSONSerialization accepts (data -> hex string,
// NaN -> null, unknown objects -> their description).
id SPJSONSafe(id object);
NSString *SPJSONLine(id object);   // compact single-line JSON (no trailing newline)

static inline double SPNum(NSDictionary *d, NSString *key, double fallback) {
    id v = d[key];
    return [v isKindOfClass:[NSNumber class]] ? [v doubleValue] : fallback;
}
static inline NSString *SPStr(NSDictionary *d, NSString *key) {
    id v = d[key];
    return [v isKindOfClass:[NSString class]] ? v : nil;
}
static inline BOOL SPBool(NSDictionary *d, NSString *key, BOOL fallback) {
    id v = d[key];
    return [v isKindOfClass:[NSNumber class]] ? [v boolValue] : fallback;
}

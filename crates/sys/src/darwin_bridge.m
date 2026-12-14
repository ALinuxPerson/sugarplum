#import <AppKit/AppKit.h>
#include <CoreFoundation/CoreFoundation.h>
#include <dlfcn.h>
#include <objc/runtime.h>
#include <stdbool.h>
#include <stdlib.h>
#include <unistd.h>

/* AppleEvent is a by-value Carbon record. Keep its ABI in a SDK-typed adapter. */
int32_t sugarplum_open_application_event(void) {
    Class descriptor = objc_getClass("NSAppleEventDescriptor");
    Class manager = objc_getClass("NSAppleEventManager");
    NSAppleEventDescriptor *event = [descriptor appleEventWithEventClass:kCoreEventClass
        eventID:kAEOpenApplication targetDescriptor:[descriptor descriptorWithProcessIdentifier:getpid()]
        returnID:kAutoGenerateReturnID transactionID:kAnyTransactionID];
    if (!event) return -1;
    AppleEvent reply = {0};
    OSErr status = [[manager sharedAppleEventManager] dispatchRawAppleEvent:event.aeDesc
        withRawReply:&reply handlerRefCon:manager];
    OSErr (*dispose)(AEDesc *) = dlsym(RTLD_DEFAULT, "AEDisposeDesc");
    if (dispose) dispose(&reply);
    return status;
}

/* Big Sur uses the version-zero CoreFoundation runtime class layout. */
typedef struct {
    CFIndex version;
    const char *name;
    void (*init)(CFTypeRef);
    CFTypeRef (*copy)(CFAllocatorRef, CFTypeRef);
    void (*finalize)(void *);
    Boolean (*equal)(CFTypeRef, CFTypeRef);
    CFHashCode (*hash)(CFTypeRef);
    CFStringRef (*describe_with_options)(CFTypeRef, CFDictionaryRef);
    void *(*describe)(void *);
} aqua_cf_class_v0;

extern CFTypeID _CFRuntimeRegisterClass(const aqua_cf_class_v0 *);

/* The registered class and callback function pointers are process-long, so the
 * class record is allocated once per registration and never freed. */
size_t sugarplum_register_cf_type(void (*finalize)(void *), void *(*describe)(void *)) {
    aqua_cf_class_v0 *cls = calloc(1, sizeof *cls);
    if (!cls) return 0;
    cls->name = "CGEvent";
    cls->finalize = finalize;
    cls->describe = describe;
    return _CFRuntimeRegisterClass(cls);
}

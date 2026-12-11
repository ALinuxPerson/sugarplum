#include <CoreFoundation/CoreFoundation.h>
#include <dlfcn.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>

typedef Boolean (*CopyResourceProperty)(CFURLRef, CFStringRef, void *, void *, CFErrorRef *);
static _Atomic(CopyResourceProperty) original_copy_property;

static Boolean aqua_copy_property(CFURLRef url, CFStringRef key, void *value,
                                  void *cache, CFErrorRef *error) {
    CFBooleanRef result = NULL;
    if (key && value) {
        // The Linux host does not provide macOS App Nap or Finder magnification.
        if (CFEqual(key, CFSTR("_NSURLApplicationNapIsDisabledKey"))) {
            result = kCFBooleanTrue;
            fprintf(stderr, "[aqua-app-metadata] App Nap disabled\n");
        } else if (CFEqual(key, CFSTR("_NSURLApplicationHighResolutionModeIsMagnifiedKey"))) {
            result = kCFBooleanFalse;
            fprintf(stderr, "[aqua-app-metadata] using native display resolution\n");
        }
    }
    if (result) {
        *(CFTypeRef *)value = CFRetain(result);
        return true;
    }
    return atomic_load(&original_copy_property)(url, key, value, cache, error);
}

static void *aqua_dlsym(void *handle, const char *name) {
    if (!name || strcmp(name, "_FSURLCopyResourcePropertyForKey") != 0) {
        // dyld uses the caller address for special handles such as RTLD_NEXT.
        __attribute__((musttail)) return dlsym(handle, name);
    }
    void *symbol = dlsym(handle, name);
    if (!symbol) {
        return NULL;
    }
    atomic_store(&original_copy_property, (CopyResourceProperty)symbol);
    return (void *)aqua_copy_property;
}

__attribute__((used, section("__DATA,__interpose")))
static const void *const bindings[][2] = {
    { (const void *)aqua_dlsym, (const void *)dlsym },
};

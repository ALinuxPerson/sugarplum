#include <CoreFoundation/CoreFoundation.h>
#include <IOSurface/IOSurface.h>
#include <stdio.h>

// Bypass the IOSurface service limit query for the software readback probe.
static size_t local_property_maximum(CFStringRef property) {
    if (property && (CFEqual(property, kIOSurfaceWidth) ||
                     CFEqual(property, kIOSurfaceHeight) ||
                     CFEqual(property, kIOSurfaceBytesPerRow))) {
        fprintf(stderr, "[aqua-iosurface-test] returning a local backing-store limit\n");
        return 4096 * 4;
    }
    return IOSurfaceGetPropertyMaximum(property);
}

__attribute__((used, section("__DATA,__interpose")))
static const void *const bindings[][2] = {
    { (const void *)local_property_maximum, (const void *)IOSurfaceGetPropertyMaximum },
};

// Read-only service registration check. Never open devices or read SMC properties.
#include <IOKit/IOKitLib.h>
#include <stdio.h>

int main(void) {
    const char *classes[] = {"IOSurfaceRoot", "AppleSMC", "Dont_Steal_Mac_OS_X"};
    int control = 0;
    for (size_t i = 0; i < sizeof(classes) / sizeof(classes[0]); ++i) {
        CFMutableDictionaryRef query = IOServiceMatching(classes[i]);
        if (!query) return 2;
        io_service_t service = IOServiceGetMatchingService(MACH_PORT_NULL, query);
        printf("service=%s matched=%d\n", classes[i], service != IO_OBJECT_NULL);
        if (service) {
            if (i == 0) control = 1;
            IOObjectRelease(service);
        }
    }
    // A failed positive control makes negative lookups inconclusive.
    return control ? 0 : 1;
}

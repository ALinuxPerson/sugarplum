// Diagnostic: why IOServiceGetMatchingService(IOSurfaceRoot) returns 0 in a second app.
// Usage: iosurface_service_probe [iterations] [interval_ms] [--limits]
#pragma clang diagnostic ignored "-Wdeprecated-declarations"

#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOKitLib.h>
#include <IOSurface/IOSurfaceRef.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <servers/bootstrap.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

// Newer SDKs only declare host_get_io_main; Big Sur's libsystem exports host_get_io_master.
extern kern_return_t host_get_io_master(host_t host, mach_port_t *io_master);

#define TAG "[aqua-iosurface-service] "

static mach_timebase_info_data_t g_tb;

static uint64_t now_ticks(void) { return mach_absolute_time(); }

static double elapsed_ms(uint64_t start) {
    uint64_t d = mach_absolute_time() - start;
    return (double)d * g_tb.numer / g_tb.denom / 1e6;
}

int main(int argc, char **argv) {
    setvbuf(stderr, NULL, _IONBF, 0);
    mach_timebase_info(&g_tb);

    long iterations = 5;
    long interval_ms = 1000;
    int limits = 0;
    int positional = 0;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--limits") == 0) {
            limits = 1;
        } else if (argv[i][0] == '-') {
            continue;
        } else {
            char *end = NULL;
            long v = strtol(argv[i], &end, 10);
            if (end == argv[i]) continue;
            if (positional == 0) iterations = v;
            else if (positional == 1) interval_ms = v;
            positional++;
        }
    }
    if (iterations < 0) iterations = 0;
    if (interval_ms < 0) interval_ms = 0;

    fprintf(stderr, TAG "pid=%d iterations=%ld interval_ms=%ld limits=%d\n",
            (int)getpid(), iterations, interval_ms, limits);

    mach_port_t mp = MACH_PORT_NULL;
    kern_return_t kr = IOMasterPort(MACH_PORT_NULL, &mp);
    fprintf(stderr, TAG "IOMasterPort kr=0x%x port=0x%x\n", (unsigned)kr, (unsigned)mp);

    mach_port_t hp = MACH_PORT_NULL;
    kr = host_get_io_master(mach_host_self(), &hp);
    fprintf(stderr, TAG "host_get_io_master kr=0x%x port=0x%x\n", (unsigned)kr, (unsigned)hp);

    mach_port_t bp = MACH_PORT_NULL;
    kr = bootstrap_look_up(bootstrap_port, "org.darlinghq.iokitd", &bp);
    fprintf(stderr, TAG "bootstrap_look_up(org.darlinghq.iokitd) kr=0x%x port=0x%x\n",
            (unsigned)kr, (unsigned)bp);

    for (long i = 1; i <= iterations; i++) {
        fprintf(stderr, TAG "iteration %ld/%ld\n", i, iterations);

        uint64_t t = now_ticks();
        io_service_t svc = IOServiceGetMatchingService(kIOMasterPortDefault,
                                                       IOServiceMatching("IOSurfaceRoot"));
        fprintf(stderr, TAG "  GetMatchingService(IOSurfaceRoot) service=0x%x elapsed=%.3f ms\n",
                (unsigned)svc, elapsed_ms(t));

        t = now_ticks();
        io_iterator_t iter = 0;
        kr = IOServiceGetMatchingServices(kIOMasterPortDefault,
                                          IOServiceMatching("IOSurfaceRoot"), &iter);
        int count = 0;
        if (kr == KERN_SUCCESS && iter) {
            io_object_t o;
            while ((o = IOIteratorNext(iter)) != 0) {
                count++;
                IOObjectRelease(o);
            }
            IOObjectRelease(iter);
        }
        fprintf(stderr, TAG "  GetMatchingServices(IOSurfaceRoot) kr=0x%x count=%d elapsed=%.3f ms\n",
                (unsigned)kr, count, elapsed_ms(t));

        t = now_ticks();
        io_service_t res = IOServiceGetMatchingService(kIOMasterPortDefault,
                                                       IOServiceMatching("IOResources"));
        fprintf(stderr, TAG "  GetMatchingService(IOResources) service=0x%x elapsed=%.3f ms\n",
                (unsigned)res, elapsed_ms(t));
        if (res) IOObjectRelease(res);

        if (svc) {
            t = now_ticks();
            io_connect_t conn = 0;
            kr = IOServiceOpen(svc, mach_task_self(), 0, &conn);
            fprintf(stderr, TAG "  IOServiceOpen kr=0x%x conn=0x%x elapsed=%.3f ms\n",
                    (unsigned)kr, (unsigned)conn, elapsed_ms(t));
            if (kr == KERN_SUCCESS) IOServiceClose(conn);
            IOObjectRelease(svc);
        }

        mach_port_type_t type = 0;
        kr = mach_port_type(mach_task_self(), mp, &type);
        fprintf(stderr, TAG "  mach_port_type(master 0x%x) kr=0x%x type=0x%x\n",
                (unsigned)mp, (unsigned)kr, (unsigned)type);

        if (i < iterations) usleep((useconds_t)(interval_ms * 1000));
    }

    if (limits) {
        fprintf(stderr, TAG "limits: calling\n");
        alarm(15);
        uint64_t t = now_ticks();
        size_t v = IOSurfaceGetPropertyMaximum(kIOSurfaceWidth);
        fprintf(stderr, TAG "limits: IOSurfaceGetPropertyMaximum(kIOSurfaceWidth)=%zu elapsed=%.3f ms\n",
                v, elapsed_ms(t));
        alarm(0);
    }

    fprintf(stderr, TAG "done\n");
    return 0;
}

// Intel Big Sur WindowServer launch diagnostics. Preserve errno across all logging.
#define _DARWIN_C_SOURCE
#include <IOKit/IOKitLib.h>
#include <errno.h>
#include <mach/mach.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <servers/bootstrap.h>
#include <xpc/xpc.h>
#include <unistd.h>

#define TRACE(...) do { int saved = errno; dprintf(2, "[ws] " __VA_ARGS__); errno = saved; } while (0)
#define HOOK(name) __attribute__((used, section("__DATA,__interpose"))) \
    static const struct { const void *replacement, *original; } hook_##name = { trace_##name, name }

static size_t trace_confstr(int key, char *buf, size_t len) {
    size_t result = confstr(key, buf, len);
    if (!result && key == _CS_DARWIN_USER_CACHE_DIR) {
        static const char cache[] = "/private/tmp/WindowServerCache/";
        TRACE("Darling returned no user cache directory, supplying %s\n", cache);
        if (buf && len) strlcpy(buf, cache, len);
        return sizeof(cache);
    }
    TRACE("confstr %#x -> %zu %s\n", key, result, result && len && buf ? buf : "");
    return result;
}
HOOK(confstr);

extern int sandbox_init_with_parameters(const char *, uint64_t, const char *const *, char **);
static int trace_sandbox_init_with_parameters(const char *profile, uint64_t flags,
                                               const char *const *params, char **error) {
    int result = sandbox_init_with_parameters(profile, flags, params, error);
    TRACE("sandbox %s -> %d errno=%d\n", profile, result, result ? errno : 0);
    return result;
}
HOOK(sandbox_init_with_parameters);

// Big Sur x86_64 WSInitialize tests EAX after passing four pointers and options.
// Inventory only. Pretending the session opened provides no HID events.
extern int IOHIDEventSystemOpen(void *, void *, void *, void *, uint32_t);
static int trace_IOHIDEventSystemOpen(void *system, void *callback, void *target,
                                      void *refcon, uint32_t options) {
    const char *skip = getenv("A4D_HARNESS_WS_SKIP_HID_OPEN");
    if (skip && !strcmp(skip, "1")) {
        TRACE("IOHIDEventSystemOpen synthetic success (no input)\n");
        return 1;
    }
    TRACE("IOHIDEventSystemOpen options=%#x\n", options);
    int result = IOHIDEventSystemOpen(system, callback, target, refcon, options);
    TRACE("IOHIDEventSystemOpen -> %d\n", result);
    return result;
}
HOOK(IOHIDEventSystemOpen);

// Big Sur GPUWranglerOpen tail-calls OpenWithTimeout(0), which polls forever.
// Request one 100 ms interval and let Apple's code handle the missing service.
extern void *GPUWranglerOpen(void);
extern void *GPUWranglerOpenWithTimeout(int64_t milliseconds);
static void *trace_GPUWranglerOpen(void) {
    const char *limit = getenv("A4D_HARNESS_WS_LIMIT_GPU_WAIT");
    void *handle = limit && !strcmp(limit, "1")
        ? GPUWranglerOpenWithTimeout(100) : GPUWranglerOpen();
    TRACE("GPUWranglerOpen -> %p\n", handle);
    return handle;
}
HOOK(GPUWranglerOpen);

// Reserve dead names for this probe only. Any unhandled Mach call fails
// immediately rather than reaching a real service or waiting for a reply.
static mach_port_t gpu_service, gpu_client;
__attribute__((constructor))
static void prepare_gpu_probe(void) {
    const char *fake = getenv("A4D_HARNESS_WS_FAKE_WRANGLER");
    if (!fake || strcmp(fake, "1")) return;
    if (mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_DEAD_NAME, &gpu_client) ||
        mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_DEAD_NAME, &gpu_service))
        TRACE("failed to reserve GPU probe port names\n");
}

static CFMutableDictionaryRef trace_IOServiceMatching(const char *name) {
    TRACE("IOServiceMatching %s\n", name);
    return IOServiceMatching(name);
}
HOOK(IOServiceMatching);

static CFMutableDictionaryRef trace_IOServiceNameMatching(const char *name) {
    TRACE("IOServiceNameMatching %s\n", name);
    return IOServiceNameMatching(name);
}
HOOK(IOServiceNameMatching);

static io_service_t trace_IOServiceGetMatchingService(mach_port_t main, CFDictionaryRef match) {
    // Matching consumes the dictionary. Inspect its class before forwarding.
    CFTypeRef cls = gpu_service && match ? CFDictionaryGetValue(match, CFSTR(kIOProviderClassKey)) : NULL;
    int fake = cls && CFEqual(cls, CFSTR("AppleGPUWrangler"));
    io_service_t service = IOServiceGetMatchingService(main, match);
    if (fake && !service) {
        TRACE("synthetic AppleGPUWrangler service=%u\n", gpu_service);
        return gpu_service;
    }
    TRACE("IOServiceGetMatchingService -> %u\n", service);
    return service;
}
HOOK(IOServiceGetMatchingService);

static kern_return_t trace_IOServiceGetMatchingServices(mach_port_t main, CFDictionaryRef match,
                                                        io_iterator_t *iterator) {
    kern_return_t rc = IOServiceGetMatchingServices(main, match, iterator);
    TRACE("IOServiceGetMatchingServices rc=%#x iterator=%u\n", rc, rc ? 0 : *iterator);
    return rc;
}
HOOK(IOServiceGetMatchingServices);

static io_object_t trace_IOIteratorNext(io_iterator_t iterator) {
    io_object_t obj = IOIteratorNext(iterator);
    TRACE("IOIteratorNext iterator=%u -> %u\n", iterator, obj);
    return obj;
}
HOOK(IOIteratorNext);

static kern_return_t trace_IOServiceOpen(io_service_t service, task_port_t task,
                                         uint32_t type, io_connect_t *port) {
    if (service && service == gpu_service) {
        if (type != 0) return kIOReturnUnsupported;
        TRACE("synthetic IOServiceOpen type=%u client=%u\n", type, gpu_client);
        *port = gpu_client;
        return gpu_client ? KERN_SUCCESS : KERN_FAILURE;
    }
    kern_return_t rc = IOServiceOpen(service, task, type, port);
    TRACE("IOServiceOpen service=%u type=%u rc=%#x port=%u\n", service, type, rc, rc ? 0 : *port);
    return rc;
}
HOOK(IOServiceOpen);

static kern_return_t trace_IOServiceAddInterestNotification(IONotificationPortRef notify,
    io_service_t service, const io_name_t interest, IOServiceInterestCallback callback,
    void *context, io_object_t *notification) {
    if (service && service == gpu_service && !strcmp(interest, kIOGeneralInterest)) {
        // Model a static GPU configuration. No change callbacks are delivered.
        kern_return_t rc = mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_DEAD_NAME,
                                              notification);
        TRACE("synthetic GPUWrangler %s rc=%#x\n", interest, rc);
        return rc;
    }
    kern_return_t rc = IOServiceAddInterestNotification(notify, service, interest, callback,
                                                       context, notification);
    TRACE("IOServiceAddInterestNotification service=%u %s rc=%#x\n", service, interest, rc);
    return rc;
}
HOOK(IOServiceAddInterestNotification);

static kern_return_t trace_IOConnectCallMethod(mach_port_t port, uint32_t selector,
    const uint64_t *in, uint32_t count, const void *data, size_t size,
    uint64_t *out, uint32_t *outCount, void *outData, size_t *outSize) {
    // Failed waits can retry millions of times. Report the first call and
    // powers of two for consecutive repeats on each thread.
    static _Thread_local uint32_t last_port, last_selector;
    static _Thread_local uint64_t calls;
    if (last_port != port || last_selector != selector) {
        last_port = port;
        last_selector = selector;
        calls = 0;
    }
    ++calls;
    if (!(calls & (calls - 1)))
        TRACE("IOConnectCallMethod calls=%llu port=%u selector=%#x inputs=%u bytes=%zu outputs=%u bytes=%zu\n",
              calls, port, selector, count, size, outCount ? *outCount : 0, outSize ? *outSize : 0);
    if (port && port == gpu_client) {
        // GPUWranglerOpenWithTimeout in 20G1443 passes one in-place word.
        const uint32_t version = 0x47570002;
        if (selector == 0xa0000001 && !count && !outCount && data && data == outData &&
            size == sizeof(version) && outSize && *outSize == size &&
            !memcmp(data, &version, size)) {
            TRACE("synthetic GPUWrangler handshake %#x\n", version);
            return KERN_SUCCESS;
        }
        // GPUWranglerWaitForPublish retries until success or its deadline.
        if (selector == 0xa0000004 && !count && data && size == 8 && !outData && !outCount)
            return KERN_SUCCESS;
        return kIOReturnUnsupported;
    }
    return IOConnectCallMethod(port, selector, in, count, data, size, out, outCount, outData, outSize);
}
HOOK(IOConnectCallMethod);

static xpc_connection_t trace_xpc_connection_create_mach_service(const char *name,
    dispatch_queue_t queue, uint64_t flags) {
    TRACE("XPC %s flags=%llu\n", name, flags);
    return xpc_connection_create_mach_service(name, queue, flags);
}
HOOK(xpc_connection_create_mach_service);

#define BOOTSTRAP(name) \
    static kern_return_t trace_##name(mach_port_t bp, const name_t service, mach_port_t *port) { \
        TRACE(#name " %s\n", service); \
        kern_return_t rc = name(bp, service, port); \
        TRACE(#name " %s rc=%#x port=%u\n", service, rc, rc ? 0 : *port); \
        return rc; \
    } \
    HOOK(name)
BOOTSTRAP(bootstrap_look_up);
BOOTSTRAP(bootstrap_check_in);

#include <execinfo.h>
static void trace_exit(int status) {
    void *frames[16];
    TRACE("exit %d\n", status);
    backtrace_symbols_fd(frames, backtrace(frames, 16), 2);
    exit(status);
}
HOOK(exit);

static void trace__exit(int status) {
    TRACE("_exit %d caller=%p\n", status, __builtin_return_address(0));
    _exit(status);
}
HOOK(_exit);

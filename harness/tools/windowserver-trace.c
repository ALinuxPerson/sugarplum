// Intel Big Sur WindowServer launch diagnostics. Preserve errno across all logging.
#define _DARWIN_C_SOURCE
#include <IOKit/IOKitLib.h>
#include <errno.h>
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

static kern_return_t trace_IOServiceOpen(io_service_t service, task_port_t task,
                                         uint32_t type, io_connect_t *port) {
    kern_return_t rc = IOServiceOpen(service, task, type, port);
    TRACE("IOServiceOpen service=%u type=%u rc=%#x port=%u\n", service, type, rc, rc ? 0 : *port);
    return rc;
}
HOOK(IOServiceOpen);

static kern_return_t trace_IOConnectCallMethod(mach_port_t port, uint32_t selector,
    const uint64_t *in, uint32_t count, const void *data, size_t size,
    uint64_t *out, uint32_t *outCount, void *outData, size_t *outSize) {
    TRACE("IOConnectCallMethod port=%u selector=%u\n", port, selector);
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
        return name(bp, service, port); \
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

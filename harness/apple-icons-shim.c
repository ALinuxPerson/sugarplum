// Identify the runtime and errno behind the Big Sur agent's startup failure.
#include <dlfcn.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <xpc/xpc.h>

// Log the connection handshake without dumping application payloads.
static void observe(xpc_connection_t connection, xpc_handler_t handler) {
    void *identity = (void *)connection;
    xpc_connection_set_event_handler(connection, ^(xpc_object_t event) {
        xpc_type_t type = xpc_get_type(event);
        const char *kind = type == XPC_TYPE_CONNECTION ? "peer" :
            type == XPC_TYPE_DICTIONARY ? "message" : "other";
        fprintf(stderr, "[icons] %p %s pid=%d\n", identity, kind,
                type == XPC_TYPE_CONNECTION ? xpc_connection_get_pid(event) : -1);
        handler(event);
        fprintf(stderr, "[icons] %p handled %s\n", identity, kind);
    });
}

// In this test prefix only, use Darling's sandbox initialization behavior
// when the kernel cannot apply one of the two original Apple profiles.
// The marker tracks process state. It does not enforce the macOS policy.
extern int sandbox_init_with_parameters(const char *, unsigned long long,
                                        const char *const *, char **);
extern void sandbox_free_error(char *);

static int initialize(const char *profile, unsigned long long flags,
                      const char *const *params, char **error) {
    int rc = sandbox_init_with_parameters(profile, flags, params, error);
    if (!rc || flags != 1 || !profile || !error || !*error ||
        (strcmp(profile, "com.apple.iconservicesagent") &&
         strcmp(profile, "com.apple.iconservicesd")) ||
        strcmp(*error, "Operation not supported"))
        return rc;

    void (*mark)(void) = dlsym(RTLD_DEFAULT, "__darling_sandbox_mark_applied");
    fprintf(stderr, "[icons] %s unsupported, Darling marker=%p\n", profile, (void *)mark);
    if (!mark) return rc;
    mark();
    sandbox_free_error(*error);
    *error = NULL;
    return 0;
}

extern int _qtn_proc_init_with_self(void *);
extern int _qtn_proc_apply_to_self(void *);

static int trace_call(const char *name, int (*call)(void *), void *state) {
    Dl_info info = {0};
    dladdr((void *)call, &info);
    errno = 0;
    int result = call(state);
    int error = errno;
    fprintf(stderr, "[icons] %s library=%s result=%d errno=%d\n",
            name, info.dli_fname, result, error);
    // Darling's libquarantine clears the state but omits ENOATTR. Let the
    // agent initialize and apply its flags using Darling's process model.
    if (call == _qtn_proc_init_with_self && state && result == -1 && error == 0)
        error = ENOATTR;
    errno = error;
    return result;
}

static int init_with_self(void *state) {
    return trace_call("init", _qtn_proc_init_with_self, state);
}

static int apply_to_self(void *state) {
    return trace_call("apply", _qtn_proc_apply_to_self, state);
}

__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *replacement, *original; } interpose[] = {
    {(const void *)observe, (const void *)xpc_connection_set_event_handler},
    {(const void *)initialize, (const void *)sandbox_init_with_parameters},
    {(const void *)init_with_self, (const void *)_qtn_proc_init_with_self},
    {(const void *)apply_to_self, (const void *)_qtn_proc_apply_to_self},
};

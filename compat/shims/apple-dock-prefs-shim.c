// Loaded only into Dock during --apple-lsd dock-launch in prefix-apple-dock-launch
// so Big Sur CoreFoundation's direct-access CFPrefsDaemon can read
// /Users/alp/Library/Preferences/com.apple.dock.plist using Darling's
// unsandboxed self-check state (__darling_sandbox_is_applied) rather than
// failing on Apple's ENOSYS __mac_syscall. Does not enforce macOS sandbox
// policy and leaves mach-lookup untouched so CoreFoundation remains in direct
// access mode and Phase A RunningBoard behavior stays observable.
#include <bsm/libbsm.h>
#include <dlfcn.h>
#include <errno.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern int sandbox_check(pid_t pid, const char *operation, int type, ...);
extern int sandbox_check_by_audit_token(audit_token_t au, const char *operation, int type, ...);

typedef int (*darling_sandbox_is_applied_fn)(pid_t, bool *);

static darling_sandbox_is_applied_fn g_is_applied;
static int g_log_count;

__attribute__((constructor)) static void install(void) {
    g_is_applied = (darling_sandbox_is_applied_fn)dlsym(RTLD_DEFAULT, "__darling_sandbox_is_applied");
    fprintf(stderr, "[dock-prefs] installed for %s pid=%d\n",
            getprogname() ? getprogname() : "(null)", getpid());
}

static bool is_allowed_pref_op(const char *operation) {
    if (!operation) {
        return true;
    }
    return strcmp(operation, "user-preference-read") == 0
        || strcmp(operation, "user-preference-write") == 0
        || strcmp(operation, "file-read-data") == 0
        || strcmp(operation, "file-read-metadata") == 0;
}

static int darling_self_pref_check(const char *fn, pid_t pid, const char *operation) {
    const char *prog = getprogname();
    if (!prog || strcmp(prog, "Dock") != 0 || pid != getpid()) {
        errno = ENOSYS;
        return -1;
    }
    if (!is_allowed_pref_op(operation)) {
        if (__atomic_fetch_add(&g_log_count, 1, __ATOMIC_RELAXED) < 24) {
            fprintf(stderr, "[dock-prefs] %s pid=%d op=%s -> -1 (ENOSYS)\n",
                    fn, pid, operation ? operation : "(null)");
        }
        errno = ENOSYS;
        return -1;
    }
    bool applied = false;
    int rc = 0;
    if (g_is_applied && g_is_applied(pid, &applied) == ESRCH) {
        rc = 1;
    } else if (!operation) {
        rc = applied ? 1 : 0;
    }
    if (__atomic_fetch_add(&g_log_count, 1, __ATOMIC_RELAXED) < 24) {
        fprintf(stderr, "[dock-prefs] %s pid=%d op=%s -> %d\n",
                fn, pid, operation ? operation : "(null)", rc);
    }
    return rc;
}

static int sugarplum_sandbox_check(pid_t pid, const char *operation, int type, ...) {
    const char *prog = getprogname();
    if (operation && strcmp(operation, "mach-lookup") == 0 && (type & 0xff) == 2) {
        va_list ap;
        va_start(ap, type);
        const char *svc = va_arg(ap, const char *);
        va_end(ap);
        if (svc && strcmp(svc, "com.apple.runningboard") == 0
            && prog && strcmp(prog, "Dock") == 0 && pid == getpid()) {
            if (__atomic_fetch_add(&g_log_count, 1, __ATOMIC_RELAXED) < 24) {
                fprintf(stderr, "[dock-prefs] sandbox_check pid=%d op=mach-lookup(%s) -> 0\n",
                        pid, svc);
            }
            return 0;
        }
    }
    return darling_self_pref_check("sandbox_check", pid, operation);
}

static int sugarplum_sandbox_check_by_audit_token(audit_token_t au, const char *operation, int type, ...) {
    (void)type;
    return darling_self_pref_check("sandbox_check_by_audit_token", audit_token_to_pid(au), operation);
}

__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *replacement, *original; } interpose[] = {
    {(const void *)sugarplum_sandbox_check, (const void *)sandbox_check},
    {(const void *)sugarplum_sandbox_check_by_audit_token, (const void *)sandbox_check_by_audit_token},
};

// libsugarplum-preference-access.dylib, inserted with DYLD_INSERT_LIBRARIES into apps that run on Apple's SkyLight: lets
// HIToolbox read its own preferences, which hold the keyboard layout.
//
// Two checks have to pass, and Darling refuses both. HIToolbox asks sandbox_check first whether the process may read the
// com.apple.HIToolbox preferences; refused, it asks an XPC service that does not answer. Then CoreFoundation asks
// sandbox_check_by_audit_token the same for itself when it reads the file in the process. If either is refused, every app
// gets the US layout. This library answers both with yes, for that domain and the process itself, and passes everything
// else on.
//
// Do not make it a general yes: CoreFoundation reads preference files directly only because sandbox_check refuses it
// cfprefsd (docs/internals/app-startup.md).
#include <bsm/libbsm.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <sys/types.h>
#include <unistd.h>

// Private, in libsystem_sandbox: 0 if the process may do the operation. The low byte of the type says what the argument
// after it is, and the higher bits are options.
extern int sandbox_check(pid_t pid, const char *operation, int type, ...);
extern int sandbox_check_by_audit_token(audit_token_t token, const char *operation, int type, ...);

enum { FILTER_MASK = 0xff, FILTER_PREFERENCE_DOMAIN = 6 };

// Whether this is the process asking if it may read HIToolbox's preferences. `argument` is only a string, and only looked at,
// for the filter type that takes one.
static bool own_hitoolbox_read(pid_t pid, const char *operation, int type, const void *argument) {
    return pid == getpid() && operation != NULL && strcmp(operation, "user-preference-read") == 0 &&
           (type & FILTER_MASK) == FILTER_PREFERENCE_DOMAIN && argument != NULL &&
           strcmp(argument, "com.apple.HIToolbox") == 0;
}

// Both replacements forward as many variable arguments as the six argument registers of x86_64 have room for after the fixed
// ones. A caller may have passed fewer. The others are then whatever the registers held, which the original ignores as it
// would without us.

static int sugarplum_sandbox_check(pid_t pid, const char *operation, int type, ...) {
    va_list list;
    va_start(list, type);
    const void *first = va_arg(list, const void *);
    const void *second = va_arg(list, const void *);
    const void *third = va_arg(list, const void *);
    va_end(list);

    if (own_hitoolbox_read(pid, operation, type, first))
        return 0;
    return sandbox_check(pid, operation, type, first, second, third);
}

// The token is 32 bytes by value, so it goes on the stack and takes no register: four are left.
static int sugarplum_sandbox_check_by_audit_token(audit_token_t token, const char *operation, int type, ...) {
    va_list list;
    va_start(list, type);
    const void *first = va_arg(list, const void *);
    const void *second = va_arg(list, const void *);
    const void *third = va_arg(list, const void *);
    const void *fourth = va_arg(list, const void *);
    va_end(list);

    if (own_hitoolbox_read(audit_token_to_pid(token), operation, type, first))
        return 0;
    return sandbox_check_by_audit_token(token, operation, type, first, second, third, fourth);
}

// overlays/build-compat-overlays.sh checks that there are two.
__attribute__((used)) static const struct {
    const void *replacement;
    const void *replacee;
} interpose_sandbox_checks[] __attribute__((section("__DATA,__interpose"))) = {
    {(const void *)(uintptr_t)&sugarplum_sandbox_check, (const void *)(uintptr_t)&sandbox_check},
    {(const void *)(uintptr_t)&sugarplum_sandbox_check_by_audit_token,
     (const void *)(uintptr_t)&sandbox_check_by_audit_token},
};

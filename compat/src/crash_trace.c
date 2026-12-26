// Inserted into apps and launchservicesd (DYLD_INSERT_LIBRARIES): backtraces from SA_ONSTACK signal
// handlers (SIGTERM too), and the os_log interposers below.
//
// os_log: each _os_log_*_impl call runs with a per-thread re-entrancy guard, which drops a message
// logged while logging. Debug-level messages are dropped before they reach Darling's libsystem_trace,
// which would send every one to syslogd over ASL: os_log_type_enabled() and os_log_is_debug_enabled()
// answer false for debug, and _os_log_impl()/_os_log_debug_impl() return at once for it, as on macOS
// by default. OS_ACTIVITY_MODE=debug in the environment (read once) turns debug logging back on. Info,
// default, error and fault are never dropped.
#define _DARWIN_C_SOURCE
#include <dlfcn.h>
#include <stdbool.h>
#include <os/log.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ucontext.h>
#include <unistd.h>

static unsigned char g_altstack[65536];

#define DYLD_INTERPOSE(_replacement, _replacee) \
    __attribute__((used)) static struct { \
        const void *replacement; \
        const void *replacee; \
    } _interpose_##_replacee __attribute__((section("__DATA,__interpose"))) = { \
        (const void *)(unsigned long)&_replacement, \
        (const void *)(unsigned long)&_replacee \
    };

static void emit(const char *s) {
    if (s) {
        (void)write(2, s, strlen(s));
    }
}

static void print_sym(const char *prefix, uintptr_t addr) {
    char buf[512];
    Dl_info info;
    memset(&info, 0, sizeof(info));
    if (dladdr((const void *)addr, &info) && info.dli_fname) {
        uintptr_t base = (uintptr_t)info.dli_fbase;
        uintptr_t saddr = (uintptr_t)info.dli_saddr;
        const char *sname = info.dli_sname ? info.dli_sname : "?";
        snprintf(buf, sizeof(buf), "%s0x%016lx (%s +0x%lx, %s +0x%lx)\n",
                 prefix, (unsigned long)addr, info.dli_fname,
                 (unsigned long)(addr - base), sname,
                 info.dli_saddr ? (unsigned long)(addr - saddr) : 0UL);
    } else {
        snprintf(buf, sizeof(buf), "%s0x%016lx (<unmapped/unknown>)\n",
                 prefix, (unsigned long)addr);
    }
    emit(buf);
}

static void dump_backtrace_from_rbp(uint64_t rbp, int max_frames) {
    char buf[512];
    uint64_t frames[32];
    int limit = max_frames > 32 ? 32 : max_frames;
    int nframes = 0;
    uint64_t cur_rbp = rbp;

    for (int i = 0; i < limit; ++i) {
        if (cur_rbp < 0x10000ULL || (cur_rbp & 0x7ULL) != 0 || cur_rbp > 0x7ffffffff000ULL) {
            break;
        }
        uint64_t *fp = (uint64_t *)(uintptr_t)cur_rbp;
        uint64_t next_rbp = fp[0];
        uint64_t ret_addr = fp[1];
        frames[nframes++] = ret_addr;
        if (next_rbp <= cur_rbp) {
            break;
        }
        cur_rbp = next_rbp;
    }

    snprintf(buf, sizeof(buf), "[crash_trace] raw_frames=%d\n", nframes);
    emit(buf);
    for (int i = 0; i < nframes; ++i) {
        snprintf(buf, sizeof(buf), "[crash_trace]   raw[%d]=0x%016llx\n",
                 i, (unsigned long long)frames[i]);
        emit(buf);
    }

    for (int i = 0; i < nframes; ++i) {
        char pfx[32];
        snprintf(pfx, sizeof(pfx), "[crash_trace] #%02d: ", i);
        print_sym(pfx, (uintptr_t)frames[i]);
    }
}

#ifdef AQUA_FINDER_PAGE_CHECK
#include <fcntl.h>
#include <mach-o/dyld.h>

// The Finder runner checks the 20G1443 fat file SHA-256 before launch.
// Its x86_64 slice starts at 0x4000 and __TEXT has fileoff zero.
static unsigned char finder_disk_page[4096];
static uintptr_t finder_live_page;

static void prepare_finder_page(void) {
    const char *path = "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder";
    const char *image = _dyld_get_image_name(0);
    if (!image || strcmp(image, path) != 0) return;
    int fd = open(path, O_RDONLY);
    if (fd < 0) return;
    ssize_t n = pread(fd, finder_disk_page, sizeof(finder_disk_page), 0x4000 + 0x16e000);
    close(fd);
    if (n == sizeof(finder_disk_page))
        finder_live_page = (uintptr_t)_dyld_get_image_header(0) + 0x16e000;
    if (!finder_live_page) return;

    // Inserted-library constructors run after mldr mapped (and decrypted) the page and before Finder's initializers.
    const volatile unsigned char *live = (const volatile unsigned char *)finder_live_page;
    unsigned differences = 0;
    for (size_t i = 0; i < sizeof(finder_disk_page); ++i)
        differences += live[i] != finder_disk_page[i];
    char report[160];
    snprintf(report, sizeof(report), "[finder_page] init page=%p differences=%u bytes135=", (void *)finder_live_page, differences);
    size_t len = strlen(report);
    for (int i = 0; i < 8; ++i)
        len += (size_t)snprintf(report + len, sizeof(report) - len, "%02x", live[0x135 + i]);
    snprintf(report + len, sizeof(report) - len, "\n");
    emit(report);
}

static void check_finder_page(uintptr_t pc) {
    if (!finder_live_page || pc - finder_live_page >= sizeof(finder_disk_page)) {
        emit("[finder_page] fault page unavailable or outside first initializer page\n");
        return;
    }
    const volatile unsigned char *live = (const volatile unsigned char *)finder_live_page;
    unsigned differences = 0;
    for (size_t i = 0; i < sizeof(finder_disk_page); ++i)
        differences += live[i] != finder_disk_page[i];
    char report[160];
    snprintf(report, sizeof(report),
             "[finder_page] page=%p size=4096 differences=%u live=%02x%02x disk=%02x%02x\n",
             (void *)finder_live_page, differences, live[0x138], live[0x139],
             finder_disk_page[0x138], finder_disk_page[0x139]);
    emit(report);
}
#endif

static void crash_handler(int sig, siginfo_t *si, void *uctx) {
    char buf[512];
    ucontext_t *uc = (ucontext_t *)uctx;
    uint64_t rip = 0, rsp = 0, rbp = 0, rax = 0, rbx = 0, rcx = 0, rdx = 0, rdi = 0, rsi = 0;

    if (uc && uc->uc_mcontext) {
        rip = uc->uc_mcontext->__ss.__rip;
        rsp = uc->uc_mcontext->__ss.__rsp;
        rbp = uc->uc_mcontext->__ss.__rbp;
        rax = uc->uc_mcontext->__ss.__rax;
        rbx = uc->uc_mcontext->__ss.__rbx;
        rcx = uc->uc_mcontext->__ss.__rcx;
        rdx = uc->uc_mcontext->__ss.__rdx;
        rdi = uc->uc_mcontext->__ss.__rdi;
        rsi = uc->uc_mcontext->__ss.__rsi;
    }

    snprintf(buf, sizeof(buf),
             "\n[crash_trace] signal=%d code=%d si_addr=0x%016lx tid=0x%lx\n"
             "[crash_trace] rip=0x%016llx rsp=0x%016llx rbp=0x%016llx\n"
             "[crash_trace] rax=0x%016llx rbx=0x%016llx rcx=0x%016llx rdx=0x%016llx\n"
             "[crash_trace] rdi=0x%016llx rsi=0x%016llx\n",
             sig, si ? si->si_code : 0, si ? (unsigned long)(uintptr_t)si->si_addr : 0UL,
             (unsigned long)(uintptr_t)pthread_self(),
             (unsigned long long)rip, (unsigned long long)rsp, (unsigned long long)rbp,
             (unsigned long long)rax, (unsigned long long)rbx, (unsigned long long)rcx,
             (unsigned long long)rdx, (unsigned long long)rdi, (unsigned long long)rsi);
    emit(buf);

#ifdef AQUA_FINDER_PAGE_CHECK
    if (sig == SIGILL) check_finder_page(rip);
#endif
    print_sym("[crash_trace] pc : ", (uintptr_t)rip);
    dump_backtrace_from_rbp(rbp, 32);

    signal(sig, SIG_DFL);
    raise(sig);
}

static void ensure_thread_altstack(void) {
    static __thread int tl_alt_installed = 0;
    if (!tl_alt_installed) {
        tl_alt_installed = 1;
        void *stk = malloc(65536);
        if (stk) {
            stack_t ss;
            memset(&ss, 0, sizeof(ss));
            ss.ss_sp = stk;
            ss.ss_size = 65536;
            ss.ss_flags = 0;
            sigaltstack(&ss, NULL);
        }
    }
}

static __thread int tl_in_os_log = 0;

// Debug-level os_log is off unless OS_ACTIVITY_MODE=debug, as on macOS. Darling's libsystem_trace
// says every level is enabled and sends every message to syslogd over ASL. Read once; a race on the
// first call only computes the same answer twice.
static int os_log_debug_wanted(void) {
    static int wanted = -1;
    int value = __atomic_load_n(&wanted, __ATOMIC_RELAXED);
    if (value < 0) {
        const char *mode = getenv("OS_ACTIVITY_MODE");
        value = mode != NULL && strcmp(mode, "debug") == 0;
        __atomic_store_n(&wanted, value, __ATOMIC_RELAXED);
    }
    return value;
}

// Whether a message of this type is dropped before it reaches libsystem_trace.
static int os_log_dropped(os_log_type_t type) {
    return type == OS_LOG_TYPE_DEBUG && !os_log_debug_wanted();
}

static void os_log_guard_enter_notice(void) {
    static int hooked_once = 0;
    ensure_thread_altstack();
    if (!__atomic_exchange_n(&hooked_once, 1, __ATOMIC_ACQ_REL)) {
        emit("[crash_trace] os_log re-entrancy guard active\n");
    }
}

#define DEFINE_OS_LOG_GUARD(name)                                              \
    static void my_##name(void *dso, os_log_t log, os_log_type_t type,         \
                          const char *format, uint8_t *buf, uint32_t size) {   \
        if (os_log_dropped(type)) {                                            \
            return;                                                            \
        }                                                                      \
        os_log_guard_enter_notice();                                           \
        if (tl_in_os_log) {                                                    \
            return;                                                            \
        }                                                                      \
        tl_in_os_log = 1;                                                      \
        name(dso, log, type, format, buf, size);                               \
        tl_in_os_log = 0;                                                      \
    }                                                                          \
    DYLD_INTERPOSE(my_##name, name)

// os_log_type_enabled() is how Apple's code decides whether to build a message at all, so a false
// answer for debug saves the formatting too. os_log_is_debug_enabled() is Darling's legacy form.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
static bool my_os_log_type_enabled(os_log_t log, os_log_type_t type) {
    if (os_log_dropped(type)) {
        return false;
    }
    return os_log_type_enabled(log, type);
}
DYLD_INTERPOSE(my_os_log_type_enabled, os_log_type_enabled)

static bool my_os_log_is_debug_enabled(os_log_t log) {
    return os_log_debug_wanted() && os_log_is_debug_enabled(log);
}
DYLD_INTERPOSE(my_os_log_is_debug_enabled, os_log_is_debug_enabled)
#pragma clang diagnostic pop

DEFINE_OS_LOG_GUARD(_os_log_debug_impl)
DEFINE_OS_LOG_GUARD(_os_log_impl)
DEFINE_OS_LOG_GUARD(_os_log_error_impl)
DEFINE_OS_LOG_GUARD(_os_log_fault_impl)

__attribute__((constructor))
static void install_crash_trace(void) {
    stack_t ss;
    memset(&ss, 0, sizeof(ss));
    ss.ss_sp = g_altstack;
    ss.ss_size = sizeof(g_altstack);
    ss.ss_flags = 0;
    sigaltstack(&ss, NULL);

    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_sigaction = crash_handler;
    sigemptyset(&sa.sa_mask);
    sa.sa_flags = SA_SIGINFO | SA_RESETHAND | SA_ONSTACK;
    int sigs[] = {SIGSEGV, SIGBUS, SIGILL, SIGABRT, SIGFPE, SIGTRAP, SIGTERM};
    for (size_t i = 0; i < sizeof(sigs) / sizeof(sigs[0]); ++i) {
        sigaction(sigs[i], &sa, NULL);
    }
#ifdef AQUA_FINDER_PAGE_CHECK
    prepare_finder_page();
#endif
    emit("[crash_trace] installed\n");
}

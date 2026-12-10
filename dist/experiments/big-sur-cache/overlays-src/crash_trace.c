#define _DARWIN_C_SOURCE
#include <dlfcn.h>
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
        os_log_guard_enter_notice();                                           \
        if (tl_in_os_log) {                                                    \
            return;                                                            \
        }                                                                      \
        tl_in_os_log = 1;                                                      \
        name(dso, log, type, format, buf, size);                               \
        tl_in_os_log = 0;                                                      \
    }                                                                          \
    DYLD_INTERPOSE(my_##name, name)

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
    emit("[crash_trace] installed\n");
}

// sugarplum-trace: per-process JSONL writer, filter, backtrace, thread-local re-entrancy guard.
// Env (read once at load):
//   SUGARPLUM_HARNESS_TRACE_DIR        output directory (default /tmp/sugarplum-trace)
//   SUGARPLUM_HARNESS_TRACE_BACKTRACE  frames to record per call (default 0, max 32)
//   SUGARPLUM_HARNESS_TRACE_FILTER     comma-separated function names to log (default all)
//   SUGARPLUM_HARNESS_TRACE_SKIP       comma-separated function names never logged (default none)
//   SUGARPLUM_HARNESS_TRACE_MAX_CALLS  per-function cap on logged calls of generic wrappers
//                                      (default 10000, 0 = unlimited)
#define _DARWIN_C_SOURCE
#include "trace.h"

#include <libproc.h>
#include <dlfcn.h>
#include <execinfo.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

static int g_fd = -1;
static bool g_enabled = false;
static int g_bt_frames = 0;
static char *g_filter = NULL;     // ",name1,name2," or NULL
static char *g_skip = NULL;       // ",name1,name2," or NULL
static uint64_t g_max_calls = 10000;
static __thread int tl_guard = 0;

void trace_guard_enter(void) { tl_guard++; }
void trace_guard_leave(void) { tl_guard--; }

static bool filter_allows(const char *fn) {
    if (!g_filter && !g_skip) {
        return true;
    }
    char needle[160];
    snprintf(needle, sizeof(needle), ",%s,", fn);
    if (g_skip && strstr(g_skip, needle)) {
        return false;
    }
    return !g_filter || strstr(g_filter, needle) != NULL;
}

bool trace_active(void) { return g_enabled && !tl_guard; }
bool trace_fn_allowed(const char *fn) { return filter_allows(fn); }
uint64_t trace_max_calls(void) { return g_max_calls; }

// "a,b" -> ",a,b," (NULL for an unset or empty variable).
static char *list_from_env(const char *value) {
    if (!value || !*value) {
        return NULL;
    }
    size_t n = strlen(value);
    char *list = (char *)malloc(n + 3);
    if (list) {
        snprintf(list, n + 3, ",%s,", value);
    }
    return list;
}

static char g_dir[1024];  // the directory the trace file was actually opened in ("" when none)

// mkdir one level (0777), then open <dir>/<name>-<pid>.jsonl; returns the fd or -1.
static int try_open_in(const char *dir, const char *name) {
    mkdir(dir, 0777);
    chmod(dir, 0777);
    char path[1280];
    snprintf(path, sizeof(path), "%s/%s-%d.jsonl", dir, name, (int)getpid());
    int fd = open(path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0666);
    if (fd >= 0) {
        snprintf(g_dir, sizeof(g_dir), "%s", dir);
    }
    return fd;
}

static void open_file(void) {
    const char *dir = getenv("SUGARPLUM_HARNESS_TRACE_DIR");
    if (!dir || !*dir) {
        dir = "/tmp/sugarplum-trace";
    }
    // getprogname()/argv[0] can still show the pre-exec name this early (the launcher execs the
    // app from a shell); the kernel's view of the executable path is reliable.
    char exe[PROC_PIDPATHINFO_MAXSIZE];
    const char *name = "unknown";
    if (proc_pidpath(getpid(), exe, sizeof(exe)) > 0) {
        const char *slash = strrchr(exe, '/');
        name = slash ? slash + 1 : exe;
    } else if (getprogname() && *getprogname()) {
        name = getprogname();  // proc_pidpath can fail (under Darling, for one)
    }
    g_dir[0] = 0;
    g_fd = try_open_in(dir, name);
    if (g_fd >= 0) {
        return;
    }
    // A sandboxed app (Calculator, TextEdit) started by launchd cannot write to the requested
    // directory; fall back to a directory inside its container.
    const char *home = getenv("HOME");
    if (!home || !*home) {
        return;
    }
    char fb[1024];
    if (strstr(home, "/Library/Containers/")) {
        snprintf(fb, sizeof(fb), "%s/sugarplum-trace", home);
        g_fd = try_open_in(fb, name);
        return;
    }
    CFBundleRef bundle = CFBundleGetMainBundle();
    CFStringRef id = bundle ? CFBundleGetIdentifier(bundle) : NULL;
    char idbuf[256];
    if (id && CFStringGetCString(id, idbuf, sizeof(idbuf), kCFStringEncodingUTF8) && idbuf[0]) {
        snprintf(fb, sizeof(fb), "%s/Library/Containers/%s/Data/sugarplum-trace", home, idbuf);
        g_fd = try_open_in(fb, name);
    }
}

static void emit_line(jbuf *b) {
    if (g_fd < 0 || b->oom) {
        return;
    }
    jb_raw(b, "\n");
    if (!b->oom) {
        (void)!write(g_fd, b->buf, b->len);
    }
}

static void atfork_child(void) {
    if (g_fd >= 0) {
        close(g_fd);
    }
    g_fd = -1;
    if (g_enabled) {
        open_file();
        if (g_fd < 0) {
            g_enabled = false;
        }
    }
}

static uint64_t now_ns(void) { return clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW); }

static void record_header(jbuf *b, const char *fn, uint64_t ns) {
    struct timeval tv;
    gettimeofday(&tv, NULL);
    uint64_t tid = 0;
    pthread_threadid_np(NULL, &tid);
    jb_printf(b, "{\"ns\":%llu,\"ms\":%lld,\"pid\":%d,\"tid\":%llu,\"fn\":", (unsigned long long)ns,
              (long long)tv.tv_sec * 1000 + tv.tv_usec / 1000, (int)getpid(), (unsigned long long)tid);
    jb_str(b, fn);
}

__attribute__((constructor)) static void trace_init(void) {
    tl_guard++;
    const char *bt = getenv("SUGARPLUM_HARNESS_TRACE_BACKTRACE");
    if (bt) {
        g_bt_frames = atoi(bt);
        if (g_bt_frames < 0) {
            g_bt_frames = 0;
        }
        if (g_bt_frames > 32) {
            g_bt_frames = 32;
        }
    }
    const char *flt = getenv("SUGARPLUM_HARNESS_TRACE_FILTER");
    g_filter = list_from_env(flt);
    const char *skip = getenv("SUGARPLUM_HARNESS_TRACE_SKIP");
    g_skip = list_from_env(skip);
    const char *max = getenv("SUGARPLUM_HARNESS_TRACE_MAX_CALLS");
    if (max && *max) {
        g_max_calls = strtoull(max, NULL, 10);
    }
    open_file();
    g_enabled = g_fd >= 0;
    pthread_atfork(NULL, NULL, atfork_child);
    if (g_enabled) {
        sp_generic_init();
        jbuf b;
        jb_init(&b);
        record_header(&b, "_trace_loaded", now_ns());
        jb_raw(&b, ",\"dir\":");
        jb_str(&b, g_dir);
        jb_printf(&b, ",\"args\":{\"backtrace\":%d,\"filter\":", g_bt_frames);
        jb_str(&b, flt && *flt ? flt : NULL);
        jb_raw(&b, ",\"skip\":");
        jb_str(&b, skip && *skip ? skip : NULL);
        jb_printf(&b, ",\"max_calls\":%llu}}", (unsigned long long)g_max_calls);
        emit_line(&b);
        jb_free(&b);
    }
    tl_guard--;
}

void trace_begin_pre(trace_call *c, const char *fn) {
    tl_guard++;
    c->nargs = 0;
    c->on = true;
    c->ns = now_ns();
    jb_init(&c->b);
    record_header(&c->b, fn, c->ns);
    jb_raw(&c->b, ",\"args\":{");
    tl_guard--;
}

bool trace_begin(trace_call *c, const char *fn) {
    c->on = false;
    c->nargs = 0;
    if (!g_enabled || tl_guard || !filter_allows(fn)) {
        return false;
    }
    trace_begin_pre(c, fn);
    return true;
}

void trace_emit_record(const char *fn, const char *args_json) {
    if (!g_enabled) {
        return;
    }
    tl_guard++;
    jbuf b;
    jb_init(&b);
    record_header(&b, fn, now_ns());
    jb_raw(&b, ",\"args\":");
    jb_raw(&b, args_json);
    jb_raw(&b, "}");
    emit_line(&b);
    jb_free(&b);
    tl_guard--;
}

#define BEGIN_ARG(c, name) \
    do { \
        tl_guard++; \
        if ((c)->nargs++) { \
            jb_raw(&(c)->b, ","); \
        } \
        jb_str(&(c)->b, (name)); \
        jb_raw(&(c)->b, ":"); \
    } while (0)
#define END_ARG() tl_guard--

void trace_arg_int(trace_call *c, const char *name, int64_t v) {
    if (!c->on) return;
    BEGIN_ARG(c, name);
    jb_printf(&c->b, "%lld", (long long)v);
    END_ARG();
}

void trace_arg_hex(trace_call *c, const char *name, uint64_t v) {
    if (!c->on) return;
    BEGIN_ARG(c, name);
    jb_hex(&c->b, v);
    END_ARG();
}

void trace_arg_dbl(trace_call *c, const char *name, double v) {
    if (!c->on) return;
    BEGIN_ARG(c, name);
    jb_double(&c->b, v);
    END_ARG();
}

void trace_arg_ptr(trace_call *c, const char *name, const void *p) {
    trace_arg_hex(c, name, (uint64_t)(uintptr_t)p);
}

void trace_arg_raw(trace_call *c, const char *name, const char *json) {
    if (!c->on) return;
    BEGIN_ARG(c, name);
    jb_raw(&c->b, json);
    END_ARG();
}

void trace_arg_cf(trace_call *c, const char *name, CFTypeRef cf) {
    if (!c->on) return;
    BEGIN_ARG(c, name);
    jb_cf(&c->b, cf, name, 0);
    jb_raw(&c->b, ",");
    char dn[96];
    snprintf(dn, sizeof(dn), "%s_desc", name);
    jb_str(&c->b, dn);
    jb_raw(&c->b, ":");
    jb_cf_description(&c->b, cf);
    END_ARG();
}

static void close_args(trace_call *c) {
    jb_raw(&c->b, "},\"ret\":");
}

void trace_ret_int(trace_call *c, int64_t v) {
    if (!c->on) return;
    tl_guard++;
    close_args(c);
    jb_printf(&c->b, "%lld", (long long)v);
    tl_guard--;
}

void trace_ret_hex(trace_call *c, uint64_t v) {
    if (!c->on) return;
    tl_guard++;
    close_args(c);
    jb_hex(&c->b, v);
    tl_guard--;
}

void trace_ret_raw(trace_call *c, const char *json) {
    if (!c->on) return;
    tl_guard++;
    close_args(c);
    jb_raw(&c->b, json);
    tl_guard--;
}

void trace_ret_cf(trace_call *c, CFTypeRef cf) {
    if (!c->on) return;
    tl_guard++;
    close_args(c);
    jb_cf(&c->b, cf, "ret", 0);
    tl_guard--;
}

void trace_ret_void(trace_call *c) { trace_ret_raw(c, "null"); }

void trace_extra_raw(trace_call *c, const char *key, const char *json) {
    if (!c->on) return;
    tl_guard++;
    jb_raw(&c->b, ",");
    jb_str(&c->b, key);
    jb_raw(&c->b, ":");
    jb_raw(&c->b, json);
    tl_guard--;
}

// Appends the backtrace (frames[skip..n)) and the closing brace, writes the line.
static void finish_record(trace_call *c, void **frames, int n, int skip) {
    if (n > 0) {
        jb_raw(&c->b, ",\"bt\":[");
        int first = 1;
        for (int i = skip; i < n; ++i) {
            Dl_info info;
            char line[640];
            if (dladdr(frames[i], &info) && info.dli_fname) {
                const char *img = strrchr(info.dli_fname, '/');
                img = img ? img + 1 : info.dli_fname;
                if (info.dli_sname) {
                    snprintf(line, sizeof(line), "%s`%s+%lu", img, info.dli_sname,
                             (unsigned long)((uintptr_t)frames[i] - (uintptr_t)info.dli_saddr));
                } else {
                    snprintf(line, sizeof(line), "%s+0x%lx", img,
                             (unsigned long)((uintptr_t)frames[i] - (uintptr_t)info.dli_fbase));
                }
            } else {
                snprintf(line, sizeof(line), "0x%lx", (unsigned long)(uintptr_t)frames[i]);
            }
            if (!first) {
                jb_raw(&c->b, ",");
            }
            first = 0;
            jb_str(&c->b, line);
        }
        jb_raw(&c->b, "]");
    }
    jb_raw(&c->b, "}");
    emit_line(&c->b);
    jb_free(&c->b);
    c->on = false;
}

// backtrace() reports the function that calls it as frame 0, so each entry point below calls
// it itself: `skip` counts frames from that function (trace_end: itself and the wrapper).
void trace_end_skip(trace_call *c, int skip) {
    if (!c->on) return;
    tl_guard++;
    void *frames[48];
    int n = 0;
    if (g_bt_frames > 0) {
        int want = g_bt_frames + skip;
        n = backtrace(frames, want > 48 ? 48 : want);
    }
    finish_record(c, frames, n, skip);
    tl_guard--;
}

void trace_end(trace_call *c) {
    if (!c->on) return;
    tl_guard++;
    void *frames[48];
    int n = 0;
    if (g_bt_frames > 0) {
        n = backtrace(frames, g_bt_frames + 2);
    }
    finish_record(c, frames, n, 2);
    tl_guard--;
}

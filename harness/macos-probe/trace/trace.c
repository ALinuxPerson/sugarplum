// sugarplum-trace: per-process JSONL writer, filter, backtrace, thread-local re-entrancy guard.
// Env (read once at load):
//   SUGARPLUM_HARNESS_TRACE_DIR        output directory (default /tmp/sugarplum-trace)
//   SUGARPLUM_HARNESS_TRACE_BACKTRACE  frames to record per call (default 0, max 32)
//   SUGARPLUM_HARNESS_TRACE_FILTER     comma-separated function names to log (default all)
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
static __thread int tl_guard = 0;

void trace_guard_enter(void) { tl_guard++; }
void trace_guard_leave(void) { tl_guard--; }

static bool filter_allows(const char *fn) {
    if (!g_filter) {
        return true;
    }
    char needle[160];
    snprintf(needle, sizeof(needle), ",%s,", fn);
    return strstr(g_filter, needle) != NULL;
}

static void open_file(void) {
    const char *dir = getenv("SUGARPLUM_HARNESS_TRACE_DIR");
    if (!dir || !*dir) {
        dir = "/tmp/sugarplum-trace";
    }
    mkdir(dir, 0777);
    chmod(dir, 0777);
    // getprogname()/argv[0] can still show the pre-exec name this early (the launcher execs the
    // app from a shell); the kernel's view of the executable path is reliable.
    char exe[PROC_PIDPATHINFO_MAXSIZE];
    const char *name = "unknown";
    if (proc_pidpath(getpid(), exe, sizeof(exe)) > 0) {
        const char *slash = strrchr(exe, '/');
        name = slash ? slash + 1 : exe;
    }
    char path[1024];
    snprintf(path, sizeof(path), "%s/%s-%d.jsonl", dir, name, (int)getpid());
    g_fd = open(path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0666);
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
    if (flt && *flt) {
        size_t n = strlen(flt);
        g_filter = (char *)malloc(n + 3);
        if (g_filter) {
            snprintf(g_filter, n + 3, ",%s,", flt);
        }
    }
    open_file();
    g_enabled = g_fd >= 0;
    pthread_atfork(NULL, NULL, atfork_child);
    if (g_enabled) {
        jbuf b;
        jb_init(&b);
        record_header(&b, "_trace_loaded", now_ns());
        jb_printf(&b, ",\"args\":{\"backtrace\":%d,\"filter\":", g_bt_frames);
        jb_str(&b, flt && *flt ? flt : NULL);
        jb_raw(&b, "}}");
        emit_line(&b);
        jb_free(&b);
    }
    tl_guard--;
}

bool trace_begin(trace_call *c, const char *fn) {
    c->on = false;
    c->nargs = 0;
    if (!g_enabled || tl_guard || !filter_allows(fn)) {
        return false;
    }
    tl_guard++;
    c->on = true;
    c->ns = now_ns();
    jb_init(&c->b);
    record_header(&c->b, fn, c->ns);
    jb_raw(&c->b, ",\"args\":{");
    tl_guard--;
    return true;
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

void trace_end(trace_call *c) {
    if (!c->on) return;
    tl_guard++;
    if (g_bt_frames > 0) {
        void *frames[40];
        int n = backtrace(frames, g_bt_frames + 2);
        jb_raw(&c->b, ",\"bt\":[");
        // Skip trace_end and the wrapper itself.
        int first = 1;
        for (int i = 2; i < n; ++i) {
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
    tl_guard--;
}

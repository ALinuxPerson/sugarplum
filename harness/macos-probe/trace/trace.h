// sugarplum-trace: shared declarations for the SkyLight call tracer (libsugarplum-trace.dylib).
// A call record is built in three steps: trace_begin (filter + timestamp + backtrace), the
// trace_arg_* helpers, and trace_ret_* + trace_end (one JSON line written to the per-process file).
#ifndef SUGARPLUM_TRACE_H
#define SUGARPLUM_TRACE_H

#include <CoreFoundation/CoreFoundation.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// ---- growable JSON buffer (inline storage first, heap after) ----
typedef struct {
    char *buf;
    size_t len, cap;
    bool oom;
    char inl[2048];
} jbuf;

void jb_init(jbuf *b);
void jb_free(jbuf *b);
void jb_raw(jbuf *b, const char *s);
void jb_printf(jbuf *b, const char *fmt, ...) __attribute__((format(printf, 2, 3)));
void jb_str(jbuf *b, const char *s);               // quoted + escaped (NULL -> null)
void jb_double(jbuf *b, double v);                 // JSON number, or a string for nan/inf
void jb_hex(jbuf *b, uint64_t v);                  // "0x..." string
// Structural CF encoder. `key` is the dictionary key the object sits under (decoding hint).
void jb_cf(jbuf *b, CFTypeRef cf, const char *key, int depth);
void jb_cf_description(jbuf *b, CFTypeRef cf);     // quoted CFCopyDescription

// ---- one traced call ----
typedef struct {
    jbuf b;
    uint64_t ns;
    bool on;
    int nargs;
} trace_call;

// Returns true if this call must be logged (tracer enabled, not re-entrant, passes the filter).
bool trace_begin(trace_call *c, const char *fn);
void trace_arg_int(trace_call *c, const char *name, int64_t v);
void trace_arg_hex(trace_call *c, const char *name, uint64_t v);
void trace_arg_dbl(trace_call *c, const char *name, double v);
void trace_arg_ptr(trace_call *c, const char *name, const void *p);
void trace_arg_cf(trace_call *c, const char *name, CFTypeRef cf);   // structural JSON + "<name>_desc"
void trace_arg_raw(trace_call *c, const char *name, const char *json);
// Callable between trace_begin and trace_end to add extra fields next to "args" (e.g. "event").
void trace_ret_int(trace_call *c, int64_t v);
void trace_ret_hex(trace_call *c, uint64_t v);
void trace_ret_cf(trace_call *c, CFTypeRef cf);
void trace_ret_raw(trace_call *c, const char *json);
void trace_ret_void(trace_call *c);
// Extra top-level field written after "ret" (key must be a plain identifier).
void trace_extra_raw(trace_call *c, const char *key, const char *json);
void trace_end(trace_call *c);

// ---- generic (prototype-independent) wrappers, see trace_generic.c ----
// True when the tracer is enabled and this thread is not inside our own code.
bool trace_active(void);
// True when the filter (allow list) and the skip list let `fn` through.
bool trace_fn_allowed(const char *fn);
// Per-function cap on logged calls of generic wrappers (0 = unlimited).
uint64_t trace_max_calls(void);
// Like trace_begin without the gate checks (the caller already made them).
void trace_begin_pre(trace_call *c, const char *fn);
// Like trace_end; `skip` frames of the backtrace (counted from the function that called
// trace_end_skip, itself included) are dropped.
void trace_end_skip(trace_call *c, int skip);
// Writes one line with the standard header and `"args":<args_json>` (a JSON object).
void trace_emit_record(const char *fn, const char *args_json);
// Called once from the constructor, after the environment is read; implemented by trace_generic.c.
void sp_generic_init(void);

// Thread-local guard around our own code (so nothing we call is traced recursively).
void trace_guard_enter(void);
void trace_guard_leave(void);

// Interpose macro, same layout as overlays/src/crash_trace.c.
#define SP_INTERPOSE(_replacement, _replacee) \
    __attribute__((used)) static struct { \
        const void *replacement; \
        const void *replacee; \
    } _interpose_##_replacee __attribute__((section("__DATA,__interpose"))) = { \
        (const void *)(unsigned long)&_replacement, \
        (const void *)(unsigned long)&_replacee \
    };

#endif

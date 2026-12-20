// sugarplum-trace: C half of the generic trampoline (trace_generic.S). The assembly calls
// sp_generic_enter before the original function and sp_generic_leave after it. Nothing here
// depends on a verified prototype: a descriptor with an empty signature logs the six integer
// argument registers and rax ("raw"), a typed one decodes arguments, return and out pointers
// from the saved registers. Signature grammar (see README.md, "Signature kinds"):
//   RET:name=kind,name=kind,...      RET is a return kind, "RET:" alone means no arguments.
#include "trace_generic.h"

#include <CoreFoundation/CoreFoundation.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "trace.h"

_Static_assert(offsetof(struct sp_desc, orig) == SP_D_ORIG, "sp_desc.orig");
_Static_assert(offsetof(struct sp_desc, name) == SP_D_NAME, "sp_desc.name");
_Static_assert(offsetof(struct sp_desc, sig) == SP_D_SIG, "sp_desc.sig");
_Static_assert(offsetof(struct sp_desc, state) == SP_D_STATE, "sp_desc.state");
_Static_assert(offsetof(struct sp_desc, calls) == SP_D_CALLS, "sp_desc.calls");
_Static_assert(offsetof(struct sp_desc, logged) == SP_D_LOGGED, "sp_desc.logged");
_Static_assert(sizeof(struct sp_desc) == SP_D_SIZE, "sp_desc size");
_Static_assert(offsetof(struct sp_frame, gpr) == SP_F_GPR, "sp_frame.gpr");
_Static_assert(offsetof(struct sp_frame, rax) == SP_F_RAX, "sp_frame.rax");
_Static_assert(offsetof(struct sp_frame, r10) == SP_F_R10, "sp_frame.r10");
_Static_assert(offsetof(struct sp_frame, desc) == SP_F_DESC, "sp_frame.desc");
_Static_assert(offsetof(struct sp_frame, stack) == SP_F_STACK, "sp_frame.stack");
_Static_assert(offsetof(struct sp_frame, ns) == SP_F_NS, "sp_frame.ns");
_Static_assert(offsetof(struct sp_frame, ret_rax) == SP_F_RET_RAX, "sp_frame.ret_rax");
_Static_assert(offsetof(struct sp_frame, ret_rdx) == SP_F_RET_RDX, "sp_frame.ret_rdx");
_Static_assert(offsetof(struct sp_frame, xmm) == SP_F_XMM, "sp_frame.xmm");
_Static_assert(offsetof(struct sp_frame, ret_xmm0) == SP_F_RET_XMM0, "sp_frame.ret_xmm0");
_Static_assert(offsetof(struct sp_frame, ret_xmm1) == SP_F_RET_XMM1, "sp_frame.ret_xmm1");
_Static_assert(offsetof(struct sp_frame, call) == SP_F_CALL, "sp_frame.call");
_Static_assert(sizeof(struct sp_frame) == SP_FRAME_SIZE, "sp_frame size");
_Static_assert(SP_FRAME_SIZE % 16 == 0, "frame keeps the stack 16-byte aligned");
_Static_assert(sizeof(trace_call) <= SP_CALL_RESERVE, "SP_CALL_RESERVE too small for trace_call");
_Static_assert(_Alignof(trace_call) <= 16, "trace_call alignment");

extern struct sp_desc sp_desc_start __asm("section$start$__DATA$__sp_desc");
extern struct sp_desc sp_desc_end __asm("section$end$__DATA$__sp_desc");

// Records are written at exit, so the frames to drop are trace_end_skip, sp_generic_leave and
// _sp_generic_common; the next one is the caller of the traced function.
#define SP_BT_SKIP 3

// ---- signatures ----
enum kind {
    K_BAD, K_I, K_U, K_X, K_L, K_Q, K_B, K_H, K_P, K_CF, K_PSN, K_IPT,
    K_O1, K_O2, K_O4, K_O8, K_O4U, K_OF4, K_OF8, K_OP, K_ORECT, K_OPT, K_OPSN,
    K_F, K_D, K_PT, K_SZ, K_RECT, K_V,
};

static const struct {
    const char *text;
    enum kind kind;
} kinds[] = {
    {"i", K_I}, {"u", K_U}, {"x", K_X}, {"l", K_L}, {"q", K_Q}, {"b", K_B}, {"h", K_H},
    {"p", K_P}, {"cf", K_CF}, {"psn", K_PSN}, {"ipt", K_IPT}, {"o1", K_O1}, {"o2", K_O2},
    {"o4", K_O4}, {"o8", K_O8}, {"o4u", K_O4U}, {"of4", K_OF4}, {"of8", K_OF8}, {"op", K_OP},
    {"orect", K_ORECT}, {"opt", K_OPT}, {"opsn", K_OPSN}, {"f", K_F}, {"d", K_D},
    {"pt", K_PT}, {"sz", K_SZ}, {"rect", K_RECT}, {"v", K_V},
};

static enum kind kind_of(const char *s, size_t n) {
    for (size_t i = 0; i < sizeof(kinds) / sizeof(kinds[0]); ++i) {
        if (strlen(kinds[i].text) == n && memcmp(kinds[i].text, s, n) == 0) {
            return kinds[i].kind;
        }
    }
    return K_BAD;
}

#define SP_MAX_ARGS 24
struct sp_arg {
    char name[40];
    enum kind kind;
};
struct sp_sig {
    enum kind ret;
    int n;
    struct sp_arg args[SP_MAX_ARGS];
};

static bool parse_sig(const char *sig, struct sp_sig *out) {
    memset(out, 0, sizeof(*out));
    const char *colon = strchr(sig, ':');
    if (!colon) {
        return false;
    }
    out->ret = kind_of(sig, (size_t)(colon - sig));
    if (out->ret == K_BAD || (out->ret >= K_O1 && out->ret <= K_OPSN)) {
        return false;
    }
    const char *p = colon + 1;
    while (*p) {
        const char *eq = strchr(p, '=');
        if (!eq || out->n >= SP_MAX_ARGS || (size_t)(eq - p) >= sizeof(out->args[0].name)) {
            return false;
        }
        const char *end = strchr(eq, ',');
        size_t klen = end ? (size_t)(end - eq - 1) : strlen(eq + 1);
        struct sp_arg *a = &out->args[out->n++];
        memcpy(a->name, p, (size_t)(eq - p));
        a->kind = kind_of(eq + 1, klen);
        if (a->kind == K_BAD || a->kind == K_V) {
            return false;
        }
        p = end ? end + 1 : eq + 1 + klen;
    }
    return true;
}

// ---- reading the saved registers like the callee would ----
struct walk {
    const struct sp_frame *f;
    int ni, nx, ns;
};

static uint64_t next_stack(struct walk *w) {
    uint64_t v = w->ns < SP_STACK_WORDS ? w->f->stack[w->ns] : 0;
    w->ns++;
    return v;
}

static uint64_t next_int(struct walk *w) {
    return w->ni < 6 ? w->f->gpr[w->ni++] : next_stack(w);
}

// Low eight bytes of the next SSE argument (float in the low four).
static uint64_t next_sse(struct walk *w) {
    if (w->nx < 8) {
        uint64_t v;
        memcpy(&v, w->f->xmm[w->nx++], 8);
        return v;
    }
    return next_stack(w);
}

// A struct of two doubles: two SSE registers, or both words on the stack if fewer than two remain.
static void next_pair(struct walk *w, double v[2]) {
    uint64_t a, b;
    if (w->nx <= 6) {
        a = next_sse(w);
        b = next_sse(w);
    } else {
        a = next_stack(w);
        b = next_stack(w);
    }
    memcpy(&v[0], &a, 8);
    memcpy(&v[1], &b, 8);
}

static void next_quad(struct walk *w, double v[4]) {
    for (int i = 0; i < 4; ++i) {
        uint64_t a = next_stack(w);
        memcpy(&v[i], &a, 8);
    }
}

static void put_pair(jbuf *b, const char *k0, const char *k1, double x, double y) {
    jb_printf(b, "{\"%s\":", k0);
    jb_double(b, x);
    jb_printf(b, ",\"%s\":", k1);
    jb_double(b, y);
    jb_raw(b, "}");
}

static void put_quad(jbuf *b, const double v[4]) {
    jb_raw(b, "{\"x\":");
    jb_double(b, v[0]);
    jb_raw(b, ",\"y\":");
    jb_double(b, v[1]);
    jb_raw(b, ",\"w\":");
    jb_double(b, v[2]);
    jb_raw(b, ",\"h\":");
    jb_double(b, v[3]);
    jb_raw(b, "}");
}

static void arg_json(trace_call *c, const char *name, void (*fill)(jbuf *, const void *), const void *data) {
    jbuf j;
    jb_init(&j);
    fill(&j, data);
    trace_arg_raw(c, name, j.buf);
    jb_free(&j);
}

static void fill_pair(jbuf *j, const void *d) {
    const double *v = (const double *)d;
    put_pair(j, "x", "y", v[0], v[1]);
}
static void fill_size(jbuf *j, const void *d) {
    const double *v = (const double *)d;
    put_pair(j, "w", "h", v[0], v[1]);
}
static void fill_quad(jbuf *j, const void *d) { put_quad(j, (const double *)d); }
static void fill_psn(jbuf *j, const void *d) {
    const uint32_t *v = (const uint32_t *)d;
    jb_printf(j, "{\"hi\":%u,\"lo\":%u}", v[0], v[1]);
}

// Out values are read after the call, into the "out" object.
static void out_value(jbuf *ob, bool *first, const char *name, enum kind k, const void *p) {
    if (!*first) {
        jb_raw(ob, ",");
    }
    *first = false;
    jb_str(ob, name);
    jb_raw(ob, ":");
    switch (k) {
    case K_O1: jb_printf(ob, "%d", *(const int8_t *)p); break;
    case K_O2: jb_printf(ob, "%d", *(const int16_t *)p); break;
    case K_O4: jb_printf(ob, "%d", *(const int32_t *)p); break;
    case K_O8: jb_printf(ob, "%lld", (long long)*(const int64_t *)p); break;
    case K_O4U: jb_printf(ob, "%u", *(const uint32_t *)p); break;
    case K_OF4: jb_double(ob, (double)*(const float *)p); break;
    case K_OF8: jb_double(ob, *(const double *)p); break;
    case K_OP: jb_hex(ob, *(const uint64_t *)p); break;
    case K_ORECT: put_quad(ob, (const double *)p); break;
    case K_OPT: put_pair(ob, "x", "y", ((const double *)p)[0], ((const double *)p)[1]); break;
    case K_OPSN: {
        const uint32_t *v = (const uint32_t *)p;
        jb_printf(ob, "{\"hi\":%u,\"lo\":%u}", v[0], v[1]);
        break;
    }
    default: jb_raw(ob, "null"); break;
    }
}

// Walks the arguments in order, consuming registers and stack words exactly like the callee.
// At entry (ob == NULL) it logs them; after the call it appends the out pointers' values to ob.
static void walk_args(const struct sp_sig *sg, const struct sp_frame *f, trace_call *c, jbuf *ob,
                      bool *has_out) {
    struct walk w = {.f = f};
    bool first = true;
    if (sg->ret == K_RECT) {
        w.ni = 1;  // the hidden result pointer takes rdi
    }
    for (int i = 0; i < sg->n; ++i) {
        const struct sp_arg *a = &sg->args[i];
        const char *name = a->name;
        bool entry = ob == NULL;
        switch (a->kind) {
        case K_I: { uint64_t v = next_int(&w); if (entry) trace_arg_int(c, name, (int32_t)v); break; }
        case K_U: { uint64_t v = next_int(&w); if (entry) trace_arg_int(c, name, (uint32_t)v); break; }
        case K_X: { uint64_t v = next_int(&w); if (entry) trace_arg_hex(c, name, (uint32_t)v); break; }
        case K_L: { uint64_t v = next_int(&w); if (entry) trace_arg_int(c, name, (int64_t)v); break; }
        case K_Q: { uint64_t v = next_int(&w); if (entry) trace_arg_hex(c, name, v); break; }
        case K_B: { uint64_t v = next_int(&w); if (entry) trace_arg_int(c, name, (uint8_t)v); break; }
        case K_H: { uint64_t v = next_int(&w); if (entry) trace_arg_int(c, name, (uint16_t)v); break; }
        case K_P: { uint64_t v = next_int(&w); if (entry) trace_arg_hex(c, name, v); break; }
        case K_CF: { uint64_t v = next_int(&w); if (entry) trace_arg_cf(c, name, (CFTypeRef)(uintptr_t)v); break; }
        case K_PSN: {
            uint64_t v = next_int(&w);
            if (entry) {
                if (v) arg_json(c, name, fill_psn, (const void *)(uintptr_t)v);
                else trace_arg_raw(c, name, "null");
            }
            break;
        }
        case K_IPT: {
            uint64_t v = next_int(&w);
            if (entry) {
                if (v) arg_json(c, name, fill_pair, (const void *)(uintptr_t)v);
                else trace_arg_raw(c, name, "null");
            }
            break;
        }
        case K_O1: case K_O2: case K_O4: case K_O8: case K_O4U: case K_OF4: case K_OF8:
        case K_OP: case K_ORECT: case K_OPT: case K_OPSN: {
            uint64_t v = next_int(&w);
            if (entry) {
                trace_arg_hex(c, name, v);
            } else if (v) {
                out_value(ob, &first, name, a->kind, (const void *)(uintptr_t)v);
                *has_out = true;
            }
            break;
        }
        case K_F: {
            uint64_t v = next_sse(&w);
            float x;
            memcpy(&x, &v, 4);
            if (entry) trace_arg_dbl(c, name, (double)x);
            break;
        }
        case K_D: {
            uint64_t v = next_sse(&w);
            double x;
            memcpy(&x, &v, 8);
            if (entry) trace_arg_dbl(c, name, x);
            break;
        }
        case K_PT: { double v[2]; next_pair(&w, v); if (entry) arg_json(c, name, fill_pair, v); break; }
        case K_SZ: { double v[2]; next_pair(&w, v); if (entry) arg_json(c, name, fill_size, v); break; }
        case K_RECT: { double v[4]; next_quad(&w, v); if (entry) arg_json(c, name, fill_quad, v); break; }
        default: break;
        }
    }
}

static void write_ret(trace_call *c, enum kind k, const struct sp_frame *f) {
    uint64_t rax = f->ret_rax;
    switch (k) {
    case K_V: trace_ret_void(c); break;
    case K_I: trace_ret_int(c, (int32_t)rax); break;
    case K_U: trace_ret_int(c, (uint32_t)rax); break;
    case K_X: trace_ret_hex(c, (uint32_t)rax); break;
    case K_L: trace_ret_int(c, (int64_t)rax); break;
    case K_Q: case K_P: trace_ret_hex(c, rax); break;
    case K_B: trace_ret_int(c, (uint8_t)rax); break;
    case K_CF: trace_ret_cf(c, (CFTypeRef)(uintptr_t)rax); break;
    case K_F: {
        float x;
        memcpy(&x, f->ret_xmm0, 4);
        jbuf j;
        jb_init(&j);
        jb_double(&j, (double)x);
        trace_ret_raw(c, j.buf);
        jb_free(&j);
        break;
    }
    case K_D: case K_PT: case K_SZ: {
        double v[2];
        memcpy(&v[0], f->ret_xmm0, 8);
        memcpy(&v[1], f->ret_xmm1, 8);
        jbuf j;
        jb_init(&j);
        if (k == K_D) jb_double(&j, v[0]);
        else if (k == K_PT) put_pair(&j, "x", "y", v[0], v[1]);
        else put_pair(&j, "w", "h", v[0], v[1]);
        trace_ret_raw(c, j.buf);
        jb_free(&j);
        break;
    }
    case K_RECT: {
        const double *r = (const double *)(uintptr_t)f->gpr[0];
        if (!r) {
            trace_ret_raw(c, "null");
            break;
        }
        jbuf j;
        jb_init(&j);
        put_quad(&j, r);
        trace_ret_raw(c, j.buf);
        jb_free(&j);
        break;
    }
    default: trace_ret_hex(c, rax); break;
    }
}

static uint64_t now_ns(void) { return clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW); }

// Apple apps usually end through sudden termination (SIGKILL) or _exit, so atexit may never run.
// The counts are therefore also written from the call path, at most once per interval, with
// cumulative values: a reader takes the last _trace_counts record.
#define SP_COUNTS_INTERVAL_NS 2000000000ull
static _Atomic uint64_t g_last_counts_ns;

static void report_counts(void);

static void maybe_report_counts(void) {
    uint64_t now = now_ns();
    uint64_t last = atomic_load_explicit(&g_last_counts_ns, memory_order_relaxed);
    if (now - last < SP_COUNTS_INTERVAL_NS) {
        return;
    }
    // One compare-exchange: the thread that wins writes the record, the others carry on.
    if (atomic_compare_exchange_strong_explicit(&g_last_counts_ns, &last, now, memory_order_relaxed,
                                                memory_order_relaxed)) {
        report_counts();
    }
}

enum { ST_UNKNOWN = 0, ST_LOG = 1, ST_SKIP = 2, ST_CAPPED = 3 };

// Returns 1 when this call is logged (the trampoline then runs the original itself and calls
// sp_generic_leave), 0 when it must pass through untouched.
__attribute__((visibility("hidden"))) int sp_generic_enter(struct sp_desc *d, struct sp_frame *f) {
    if (!trace_active() || !d->orig) {
        return 0;
    }
    atomic_fetch_add_explicit(&d->calls, 1, memory_order_relaxed);
    maybe_report_counts();
    uint32_t st = atomic_load_explicit(&d->state, memory_order_relaxed);
    if (st == ST_UNKNOWN) {
        trace_guard_enter();
        st = trace_fn_allowed(d->name) ? ST_LOG : ST_SKIP;
        trace_guard_leave();
        atomic_store_explicit(&d->state, st, memory_order_relaxed);
    }
    if (st != ST_LOG) {
        return 0;
    }
    uint64_t max = trace_max_calls();
    uint64_t n = atomic_fetch_add_explicit(&d->logged, 1, memory_order_relaxed);
    if (max && n >= max) {
        atomic_store_explicit(&d->state, ST_CAPPED, memory_order_relaxed);
        if (n == max) {
            char args[256];
            trace_guard_enter();
            snprintf(args, sizeof(args), "{\"fn\":\"%s\",\"max\":%llu}", d->name, (unsigned long long)max);
            trace_emit_record("_trace_capped", args);
            trace_guard_leave();
        }
        return 0;
    }

    trace_guard_enter();
    trace_call *c = (trace_call *)f->call;
    trace_begin_pre(c, d->name);
    f->ns = c->ns;
    struct sp_sig sg;
    if (d->sig && *d->sig && parse_sig(d->sig, &sg)) {
        walk_args(&sg, f, c, NULL, NULL);
    } else {
        static const char *const names[6] = {"a0", "a1", "a2", "a3", "a4", "a5"};
        for (int i = 0; i < 6; ++i) {
            trace_arg_hex(c, names[i], f->gpr[i]);
        }
    }
    trace_guard_leave();
    return 1;
}

__attribute__((visibility("hidden"), disable_tail_calls)) void sp_generic_leave(struct sp_desc *d,
                                                                                struct sp_frame *f) {
    trace_guard_enter();
    trace_call *c = (trace_call *)f->call;
    struct sp_sig sg;
    if (d->sig && *d->sig && parse_sig(d->sig, &sg)) {
        write_ret(c, sg.ret, f);
        jbuf ob;
        jb_init(&ob);
        jb_raw(&ob, "{");
        bool has_out = false;
        walk_args(&sg, f, c, &ob, &has_out);
        jb_raw(&ob, "}");
        for (int i = 0; i < sg.n && !has_out; ++i) {
            if (sg.args[i].kind >= K_O1 && sg.args[i].kind <= K_OPSN) {
                has_out = true;  // out pointers were all NULL: still report an empty object
            }
        }
        if (has_out) {
            trace_extra_raw(c, "out", ob.buf);
        }
        jb_free(&ob);
    } else {
        trace_ret_hex(c, f->ret_rax);
        trace_extra_raw(c, "raw", "true");
    }
    char dur[32];
    snprintf(dur, sizeof(dur), "%llu", (unsigned long long)(now_ns() - c->ns));
    trace_extra_raw(c, "dur", dur);
    trace_end_skip(c, SP_BT_SKIP);
    trace_guard_leave();
}

// ---- exit report ----
static void report_counts(void) {
    trace_guard_enter();
    jbuf j;
    jb_init(&j);
    jb_raw(&j, "{\"counts\":{");
    int n = 0;
    for (struct sp_desc *d = &sp_desc_start; d < &sp_desc_end; ++d) {
        uint64_t calls = atomic_load_explicit(&d->calls, memory_order_relaxed);
        if (calls) {
            if (n++) {
                jb_raw(&j, ",");
            }
            jb_str(&j, d->name);
            jb_printf(&j, ":%llu", (unsigned long long)calls);
        }
    }
    jb_raw(&j, "}}");
    trace_emit_record("_trace_counts", j.buf);
    jb_free(&j);
    trace_guard_leave();
}

void sp_generic_init(void) {
    atomic_store_explicit(&g_last_counts_ns, now_ns(), memory_order_relaxed);
    atexit(report_counts);
}

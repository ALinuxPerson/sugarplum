// Test library for harness/macos-probe/test.sh: x86_64 functions with known signatures that the
// generic tracer wraps. Every function returns a value computed from all its arguments, so a
// tracer that corrupts one register or stack word changes the result.
#include <CoreFoundation/CoreFoundation.h>
#include <CoreGraphics/CGGeometry.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#define EXPORT __attribute__((visibility("default"), noinline))

typedef struct {
    uint32_t high, low;
} PSN;
typedef struct {
    int64_t w[16];
} Big;

EXPORT int fk_six(int a, int b, int c, int d, int e, int f) {
    return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f;
}

EXPORT long fk_ten(int a, int b, int c, int d, int e, long f, int g, long h, int i, long j) {
    return a + 2L * b + 3L * c + 4L * d + 5L * e + 6L * f + 7L * g + 8L * h + 9L * i + 10L * j;
}

EXPORT double fk_mixed(int a, float f, double d, int64_t l, uint8_t b, float f2, uint16_t h) {
    return a + 2.0 * f + 3.0 * d + 4.0 * (double)l + 5.0 * b + 6.0 * f2 + 7.0 * h;
}

EXPORT int fk_big(Big v) {
    long sum = 0;
    for (int i = 0; i < 16; ++i) {
        sum += v.w[i] * (i + 1);
    }
    return (int)sum;
}

EXPORT CGPoint fk_geom(CGPoint p, CGRect r) {
    return (CGPoint){p.x + 2 * r.origin.x + 3 * r.size.width, p.y + 2 * r.origin.y + 3 * r.size.height};
}

EXPORT CGRect fk_rect_ret(int a) { return (CGRect){{a, a + 1}, {a + 2, a + 3}}; }

EXPORT int fk_out_a(int *a, uint32_t *b, uint8_t *c, int64_t *d, float *e, double *f) {
    if (a) *a = -5;
    if (b) *b = 4000000000u;
    if (c) *c = 200;
    if (d) *d = -9000000000000LL;
    if (e) *e = 1.5f;
    if (f) *f = 2.25;
    return 7;
}

EXPORT int fk_out_b(CGRect *r, CGPoint *pt, PSN *psn, void **pp, int16_t *sh) {
    if (r) *r = (CGRect){{1, 2}, {3, 4}};
    if (pt) *pt = (CGPoint){5.5, 6.5};
    if (psn) *psn = (PSN){7, 8};
    if (pp) *pp = (void *)0x123456789abcUL;
    if (sh) *sh = -300;
    return 11;
}

// The first argument counts the integers; one double follows them.
EXPORT int fk_var(int n, ...) {
    va_list ap;
    va_start(ap, n);
    int sum = 0;
    for (int i = 0; i < n; ++i) {
        sum += va_arg(ap, int);
    }
    double d = va_arg(ap, double);
    va_end(ap);
    return sum + (int)(d * 10);
}

EXPORT CFStringRef fk_cf(CFStringRef s) { return CFStringCreateWithFormat(NULL, NULL, CFSTR("<%@>"), s); }

EXPORT int fk_psn(const PSN *p, const CGPoint *pt) {
    if (!p || !pt) {
        return -1;
    }
    return (int)(p->high * 10 + p->low + (uint32_t)pt->x);
}

EXPORT int fk_callback(int (*cb)(int), int v) { return cb(v) + 1; }

EXPORT long fk_raw(long a, long b, long c) { return (a << 32) + b * 10 + c; }

EXPORT double fk_dbl(double x) { return x * 2; }
EXPORT uint8_t fk_u8(int a) { return (uint8_t)(a + 1); }
EXPORT CGSize fk_sz(CGSize s) { return (CGSize){s.width + 1, s.height + 2}; }

EXPORT double fk_x9(double a, double b, double c, double d, double e, double f, double g, double h,
                    double i) {
    return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h + 9 * i;
}

// Seven doubles use seven xmm registers, so the CGPoint goes to the stack as a whole.
EXPORT double fk_ptstack(double a, double b, double c, double d, double e, double f, double g, CGPoint p) {
    return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * p.x + 9 * p.y;
}

EXPORT int fk_count(int a) { return a + 1; }
EXPORT int fk_thr(int a) { return a * 2; }
EXPORT int fk_deep(int a) { return a - 1; }  // called from the callback, nested inside fk_callback

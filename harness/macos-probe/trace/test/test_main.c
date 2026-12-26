// Test executable for harness/macos-probe/test.sh: calls every function of fake_lib.c, checks each
// result, and exits non-zero on the first mismatch. It runs once plain and once with the tracer
// inserted; the result must be the same.
#include <CoreFoundation/CoreFoundation.h>
#include <CoreGraphics/CGGeometry.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct {
    uint32_t high, low;
} PSN;
typedef struct {
    int64_t w[16];
} Big;

extern int fk_six(int, int, int, int, int, int);
extern long fk_ten(int, int, int, int, int, long, int, long, int, long);
extern double fk_mixed(int, float, double, int64_t, uint8_t, float, uint16_t);
extern int fk_big(Big);
extern CGPoint fk_geom(CGPoint, CGRect);
extern CGRect fk_rect_ret(int);
extern int fk_out_a(int *, uint32_t *, uint8_t *, int64_t *, float *, double *);
extern int fk_out_b(CGRect *, CGPoint *, PSN *, void **, int16_t *);
extern int fk_var(int, ...);
extern CFStringRef fk_cf(CFStringRef);
extern int fk_psn(const PSN *, const CGPoint *);
extern int fk_callback(int (*)(int), int);
extern long fk_raw(long, long, long);
extern double fk_dbl(double);
extern uint8_t fk_u8(int);
extern CGSize fk_sz(CGSize);
extern double fk_x9(double, double, double, double, double, double, double, double, double);
extern double fk_ptstack(double, double, double, double, double, double, double, CGPoint);
extern int fk_count(int);
extern int fk_thr(int);
extern int fk_deep(int);
// Missing from the library, and one more that no tracer table knows: both must stay NULL.
extern int fk_absent(int) __attribute__((weak_import));
extern int fk_absent_other(int) __attribute__((weak_import));

// Calls fn(1, 2, 3, 4, 5, 6) with magic values in the callee-saved registers and returns -1 if one
// of them changed.
long call_preserve(void *fn);
__asm__(".globl _call_preserve\n"
        "_call_preserve:\n"
        "  pushq %rbx\n  pushq %r12\n  pushq %r13\n  pushq %r14\n  pushq %r15\n"
        "  movq %rdi, %rax\n"
        "  movabsq $0x1111111111111111, %rbx\n"
        "  movabsq $0x2222222222222222, %r12\n"
        "  movabsq $0x3333333333333333, %r13\n"
        "  movabsq $0x4444444444444444, %r14\n"
        "  movabsq $0x5555555555555555, %r15\n"
        "  movl $1, %edi\n  movl $2, %esi\n  movl $3, %edx\n  movl $4, %ecx\n  movl $5, %r8d\n  movl $6, %r9d\n"
        "  call *%rax\n"
        "  movslq %eax, %rax\n"
        "  movabsq $0x1111111111111111, %rcx\n  cmpq %rcx, %rbx\n  jne 1f\n"
        "  movabsq $0x2222222222222222, %rcx\n  cmpq %rcx, %r12\n  jne 1f\n"
        "  movabsq $0x3333333333333333, %rcx\n  cmpq %rcx, %r13\n  jne 1f\n"
        "  movabsq $0x4444444444444444, %rcx\n  cmpq %rcx, %r14\n  jne 1f\n"
        "  movabsq $0x5555555555555555, %rcx\n  cmpq %rcx, %r15\n  jne 1f\n"
        "  jmp 2f\n"
        "1: movq $-1, %rax\n"
        "2: popq %r15\n  popq %r14\n  popq %r13\n  popq %r12\n  popq %rbx\n  ret\n");

static int failures;
#define CHECK(cond, ...) \
    do { \
        if (!(cond)) { \
            fprintf(stderr, "FAIL %s:%d: ", __FILE__, __LINE__); \
            fprintf(stderr, __VA_ARGS__); \
            fprintf(stderr, "\n"); \
            failures++; \
        } \
    } while (0)

static int callback(int v) { return fk_six(v, v, v, v, v, v) + fk_deep(v); }

static void *thread_main(void *arg) {
    (void)arg;
    for (int i = 0; i < 50; ++i) {
        if (fk_thr(i) != i * 2) {
            failures++;
        }
    }
    return NULL;
}

int main(int argc, char **argv) {
    CHECK(&fk_absent == NULL, "fk_absent must stay NULL");
    CHECK(&fk_absent_other == NULL, "fk_absent_other must stay NULL");

    CHECK(fk_six(1, 2, 3, 4, 5, 6) == 91, "fk_six");
    CHECK(call_preserve((void *)fk_six) == 91, "callee-saved registers or fk_six through call_preserve");

    long ten = fk_ten(1, -2, 3, 4, 5, 0x100000006L, 7, -8L, 9, 1234567890123L);
    long want = 1 + 2L * -2 + 3L * 3 + 4L * 4 + 5L * 5 + 6L * 0x100000006L + 7L * 7 + 8L * -8 + 9L * 9 +
                10L * 1234567890123L;
    CHECK(ten == want, "fk_ten %ld != %ld", ten, want);

    double mixed = fk_mixed(3, 1.5f, 2.25, -40, 200, 0.5f, 65535);
    double want_mixed = 3 + 2.0 * 1.5 + 3.0 * 2.25 + 4.0 * -40 + 5.0 * 200 + 6.0 * 0.5 + 7.0 * 65535;
    CHECK(mixed == want_mixed, "fk_mixed %f != %f", mixed, want_mixed);

    Big big;
    long want_big = 0;
    for (int i = 0; i < 16; ++i) {
        big.w[i] = 100 + i;
        want_big += (100 + i) * (i + 1);
    }
    CHECK(fk_big(big) == (int)want_big, "fk_big");

    CGPoint g = fk_geom((CGPoint){1.5, 2.5}, (CGRect){{10, 20}, {30, 40}});
    CHECK(g.x == 1.5 + 20 + 90 && g.y == 2.5 + 40 + 120, "fk_geom %f %f", g.x, g.y);

    CGRect r = fk_rect_ret(5);
    CHECK(r.origin.x == 5 && r.origin.y == 6 && r.size.width == 7 && r.size.height == 8, "fk_rect_ret");

    int a = 0;
    uint32_t b = 0;
    uint8_t c = 0;
    int64_t d = 0;
    float e = 0;
    double f = 0;
    CHECK(fk_out_a(&a, &b, &c, &d, &e, &f) == 7, "fk_out_a");
    CHECK(a == -5 && b == 4000000000u && c == 200 && d == -9000000000000LL && e == 1.5f && f == 2.25,
          "fk_out_a outputs");
    a = 0;
    CHECK(fk_out_a(&a, &b, &c, &d, NULL, NULL) == 7 && a == -5, "fk_out_a with NULL outputs");

    CGRect orect = {{0, 0}, {0, 0}};
    CGPoint opt = {0, 0};
    PSN opsn = {0, 0};
    void *opp = NULL;
    int16_t osh = 0;
    CHECK(fk_out_b(&orect, &opt, &opsn, &opp, &osh) == 11, "fk_out_b");
    CHECK(orect.origin.x == 1 && orect.size.height == 4 && opt.x == 5.5 && opt.y == 6.5 && opsn.high == 7 &&
              opsn.low == 8 && opp == (void *)0x123456789abcUL && osh == -300,
          "fk_out_b outputs");

    CHECK(fk_var(3, 10, 20, 30, 0.5) == 65, "fk_var");

    CFStringRef s = fk_cf(CFSTR("hello"));
    CHECK(s && CFStringCompare(s, CFSTR("<hello>"), 0) == kCFCompareEqualTo, "fk_cf");
    if (s) CFRelease(s);

    PSN psn = {3, 4};
    CGPoint ipt = {5, 6};
    CHECK(fk_psn(&psn, &ipt) == 39, "fk_psn");
    CHECK(fk_psn(NULL, &ipt) == -1, "fk_psn NULL");

    CHECK(fk_callback(callback, 2) == 2 * (1 + 2 + 3 + 4 + 5 + 6) + 1 + 1, "fk_callback");

    long raw = fk_raw(0x12345678L, 4, 5);
    CHECK(raw == ((0x12345678L << 32) + 45), "fk_raw %lx", raw);

    CHECK(fk_dbl(1.25) == 2.5, "fk_dbl");
    CHECK(fk_u8(255) == 0 && fk_u8(1) == 2, "fk_u8");
    CGSize sz = fk_sz((CGSize){10, 20});
    CHECK(sz.width == 11 && sz.height == 22, "fk_sz");
    CHECK(fk_x9(1, 2, 3, 4, 5, 6, 7, 8, 9) == 285, "fk_x9");
    CHECK(fk_ptstack(1, 2, 3, 4, 5, 6, 7, (CGPoint){8, 9}) == 1 + 4 + 9 + 16 + 25 + 36 + 49 + 64 + 81, "fk_ptstack");

    for (int i = 0; i < 25; ++i) {
        CHECK(fk_count(i) == i + 1, "fk_count");
    }
    pthread_t t[4];
    for (int i = 0; i < 4; ++i) {
        pthread_create(&t[i], NULL, thread_main, NULL);
    }
    for (int i = 0; i < 4; ++i) {
        pthread_join(t[i], NULL);
    }
    if (failures) {
        fprintf(stderr, "%d failure(s)\n", failures);
        return 1;
    }
    printf("test_main: ok\n");
    if (argc > 1 && strcmp(argv[1], "sudden") == 0) {
        // Like an Apple app ending by sudden termination: no atexit handlers run. The tracer must
        // already have written _trace_counts, from the first traced call after two seconds.
        fflush(stdout);
        sleep(2);
        usleep(200000);
        fk_deep(1);
        _exit(0);
    }
    return 0;
}

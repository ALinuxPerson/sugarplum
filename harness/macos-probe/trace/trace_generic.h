// sugarplum-trace: constants shared by trace_generic.S and trace_generic.c (x86_64 SysV only).
// The assembly cannot see C struct layouts, so every offset it uses is a macro here and
// trace_generic.c checks each one against the C structs with _Static_assert.
#ifndef SUGARPLUM_TRACE_GENERIC_H
#define SUGARPLUM_TRACE_GENERIC_H

// Caller stack words copied below the trampoline's frame for the original call.
#define SP_STACK_WORDS 48
#define SP_STACK_BYTES (SP_STACK_WORDS * 8)

// struct sp_desc (one per traced function, section __DATA,__sp_desc).
#define SP_D_ORIG 0
#define SP_D_NAME 8
#define SP_D_SIG 16
#define SP_D_STATE 24
#define SP_D_CALLS 32
#define SP_D_LOGGED 40
#define SP_D_SIZE 64

// struct sp_frame (the trampoline's frame, addressed from its base).
#define SP_F_GPR 0         /* rdi rsi rdx rcx r8 r9 */
#define SP_F_RAX 48
#define SP_F_R10 56
#define SP_F_DESC 64
#define SP_F_STACK 72      /* caller's stack arguments (rbp + 16) */
#define SP_F_NS 80
#define SP_F_RET_RAX 88
#define SP_F_RET_RDX 96
#define SP_F_XMM 112       /* xmm0..xmm7, 16 bytes each */
#define SP_F_RET_XMM0 240
#define SP_F_RET_XMM1 256
#define SP_F_CALL 272      /* room for one trace_call */
#define SP_CALL_RESERVE 2176
#define SP_FRAME_SIZE (SP_F_CALL + SP_CALL_RESERVE)

#ifndef __ASSEMBLER__
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>

struct sp_desc {
    void *orig;               // the real function (0 when the symbol is missing at run time)
    const char *name;
    const char *sig;          // NULL or "" = unverified
    _Atomic uint32_t state;   // 0 unknown, 1 log, 2 skip (filter or skip list), 3 capped
    uint32_t pad;
    _Atomic uint64_t calls;
    _Atomic uint64_t logged;
    uint64_t reserved[2];
};

struct sp_frame {
    uint64_t gpr[6];
    uint64_t rax;
    uint64_t r10;
    struct sp_desc *desc;
    const uint64_t *stack;
    uint64_t ns;
    uint64_t ret_rax;
    uint64_t ret_rdx;
    uint64_t pad;
    uint8_t xmm[8][16];
    uint8_t ret_xmm0[16];
    uint8_t ret_xmm1[16];
    _Alignas(16) uint8_t call[SP_CALL_RESERVE];
};
#endif

#endif

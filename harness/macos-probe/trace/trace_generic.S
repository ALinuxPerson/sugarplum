/*
 * sugarplum-trace: generic trampoline (x86_64 SysV, Mach-O). It does not depend on any
 * prototype, so it can trace a function whose signature nobody has verified.
 *
 * SP_TRACE_TABLE (a quoted path given with -D) is an X-macro file of SP_FN(NAME, "sig") lines.
 * Each line emits, for the Mach-O symbol _NAME:
 *   - a weak reference (a symbol missing at run time binds to 0 instead of aborting the load),
 *   - a stub that loads the descriptor and jumps to sp_generic_common,
 *   - a struct sp_desc in __DATA,__sp_desc (trace_generic.c walks the section),
 *   - an __DATA,__interpose tuple { stub, _NAME } (same layout as SP_INTERPOSE in trace.h).
 *
 * sp_generic_common keeps rdi rsi rdx rcx r8 r9 rax r10 and xmm0-xmm7 in its frame and asks
 * sp_generic_enter whether to log. If not, it restores everything and tail-jumps to the original,
 * so the call is untouched. If so, it copies SP_STACK_WORDS stack words of the caller, calls the
 * original with the same registers, and gives rax rdx xmm0 xmm1 to sp_generic_leave, which writes
 * the record. Callee-saved registers are never touched here. tl_guard is not held while the
 * original runs.
 *
 * Offsets come from trace_generic.h; trace_generic.c asserts them against the C structs.
 */
#include "trace_generic.h"

    .section __TEXT,__text,regular,pure_instructions
    .private_extern _sp_generic_common
    .p2align 4
_sp_generic_common:
    .cfi_startproc
    pushq %rbp
    .cfi_def_cfa_offset 16
    .cfi_offset %rbp, -16
    movq %rsp, %rbp
    .cfi_def_cfa_register %rbp
    subq $SP_FRAME_SIZE, %rsp

    /* r11 = descriptor (from the stub). */
    movq %rdi, SP_F_GPR+0(%rsp)
    movq %rsi, SP_F_GPR+8(%rsp)
    movq %rdx, SP_F_GPR+16(%rsp)
    movq %rcx, SP_F_GPR+24(%rsp)
    movq %r8, SP_F_GPR+32(%rsp)
    movq %r9, SP_F_GPR+40(%rsp)
    movq %rax, SP_F_RAX(%rsp)
    movq %r10, SP_F_R10(%rsp)
    movq %r11, SP_F_DESC(%rsp)
    leaq 16(%rbp), %rax
    movq %rax, SP_F_STACK(%rsp)
    movups %xmm0, SP_F_XMM+0(%rsp)
    movups %xmm1, SP_F_XMM+16(%rsp)
    movups %xmm2, SP_F_XMM+32(%rsp)
    movups %xmm3, SP_F_XMM+48(%rsp)
    movups %xmm4, SP_F_XMM+64(%rsp)
    movups %xmm5, SP_F_XMM+80(%rsp)
    movups %xmm6, SP_F_XMM+96(%rsp)
    movups %xmm7, SP_F_XMM+112(%rsp)

    movq %r11, %rdi
    movq %rsp, %rsi
    call _sp_generic_enter
    testl %eax, %eax
    jz Lsp_untouched

    /* Logged call: copy the caller's stack arguments, restore the registers, call the original. */
    subq $SP_STACK_BYTES, %rsp
    leaq 16(%rbp), %rsi
    movq %rsp, %rdi
    movl $SP_STACK_WORDS, %ecx
    cld
    rep movsq
    leaq -SP_FRAME_SIZE(%rbp), %r10          /* frame base */
    movq SP_F_DESC(%r10), %r11
    movq SP_D_ORIG(%r11), %r11
    movups SP_F_XMM+0(%r10), %xmm0
    movups SP_F_XMM+16(%r10), %xmm1
    movups SP_F_XMM+32(%r10), %xmm2
    movups SP_F_XMM+48(%r10), %xmm3
    movups SP_F_XMM+64(%r10), %xmm4
    movups SP_F_XMM+80(%r10), %xmm5
    movups SP_F_XMM+96(%r10), %xmm6
    movups SP_F_XMM+112(%r10), %xmm7
    movq SP_F_GPR+0(%r10), %rdi
    movq SP_F_GPR+8(%r10), %rsi
    movq SP_F_GPR+16(%r10), %rdx
    movq SP_F_GPR+24(%r10), %rcx
    movq SP_F_GPR+32(%r10), %r8
    movq SP_F_GPR+40(%r10), %r9
    movq SP_F_RAX(%r10), %rax
    movq SP_F_R10(%r10), %r10
    call *%r11

    leaq -SP_FRAME_SIZE(%rbp), %rsp
    movq %rax, SP_F_RET_RAX(%rsp)
    movq %rdx, SP_F_RET_RDX(%rsp)
    movups %xmm0, SP_F_RET_XMM0(%rsp)
    movups %xmm1, SP_F_RET_XMM1(%rsp)
    movq SP_F_DESC(%rsp), %rdi
    movq %rsp, %rsi
    call _sp_generic_leave
    movq SP_F_RET_RAX(%rsp), %rax
    movq SP_F_RET_RDX(%rsp), %rdx
    movups SP_F_RET_XMM0(%rsp), %xmm0
    movups SP_F_RET_XMM1(%rsp), %xmm1
    leave
    .cfi_remember_state
    .cfi_def_cfa %rsp, 8
    ret
    .cfi_restore_state

Lsp_untouched:
    /* Not logged: put every register back and jump to the original with the caller's stack. */
    movq SP_F_DESC(%rsp), %r11
    movq SP_D_ORIG(%r11), %r11
    movups SP_F_XMM+0(%rsp), %xmm0
    movups SP_F_XMM+16(%rsp), %xmm1
    movups SP_F_XMM+32(%rsp), %xmm2
    movups SP_F_XMM+48(%rsp), %xmm3
    movups SP_F_XMM+64(%rsp), %xmm4
    movups SP_F_XMM+80(%rsp), %xmm5
    movups SP_F_XMM+96(%rsp), %xmm6
    movups SP_F_XMM+112(%rsp), %xmm7
    movq SP_F_GPR+0(%rsp), %rdi
    movq SP_F_GPR+8(%rsp), %rsi
    movq SP_F_GPR+16(%rsp), %rdx
    movq SP_F_GPR+24(%rsp), %rcx
    movq SP_F_GPR+32(%rsp), %r8
    movq SP_F_GPR+40(%rsp), %r9
    movq SP_F_RAX(%rsp), %rax
    movq SP_F_R10(%rsp), %r10
    leave
    .cfi_def_cfa %rsp, 8
    jmp *%r11
    .cfi_endproc

/* One traced function: stub, name and signature strings, descriptor, interpose tuple. */
.macro sp_fn name, sig
    .weak_reference _\name
    .section __TEXT,__text,regular,pure_instructions
    .p2align 4
Lsp_stub_\name:
    leaq Lsp_desc_\name(%rip), %r11
    jmp _sp_generic_common
    .section __TEXT,__cstring,cstring_literals
Lsp_name_\name:
    .asciz "\name"
Lsp_sig_\name:
    .asciz "\sig"
    .section __DATA,__sp_desc
    .p2align 6
Lsp_desc_\name:
    .quad _\name
    .quad Lsp_name_\name
    .quad Lsp_sig_\name
    .long 0
    .long 0
    .quad 0
    .quad 0
    .quad 0
    .quad 0
    .section __DATA,__interpose
    .p2align 3
    .quad Lsp_stub_\name
    .quad _\name
.endmacro

#define SP_FN(NAME, SIG) sp_fn NAME, SIG
#include SP_TRACE_TABLE

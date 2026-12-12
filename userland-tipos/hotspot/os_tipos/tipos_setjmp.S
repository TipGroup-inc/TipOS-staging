# TipOS :: tipos_setjmp.S - setjmp/longjmp próprios (sem libc do host).
#
# jmp_buf (nosso layout, 8 qwords): rbx, rbp, r12, r13, r14, r15, rsp, rip.
# Sem mangle de ponteiro (o do glibc esconde o rip com PTR_MANGLE) porque
# setjmp e longjmp são os nossos.
#
# **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_setjmp.S`

    .text
    .globl setjmp
    .globl _setjmp
    .globl __sigsetjmp
    .type setjmp, @function
setjmp:
_setjmp:
__sigsetjmp:
    movq %rbx, 0(%rdi)
    movq %rbp, 8(%rdi)
    movq %r12, 16(%rdi)
    movq %r13, 24(%rdi)
    movq %r14, 32(%rdi)
    movq %r15, 40(%rdi)
    leaq 8(%rsp), %rax          # rsp depois do ret
    movq %rax, 48(%rdi)
    movq (%rsp), %rax           # rip de retorno
    movq %rax, 56(%rdi)
    xorl %eax, %eax
    ret

    .globl longjmp
    .globl _longjmp
    .type longjmp, @function
longjmp:
_longjmp:
    movq 0(%rdi), %rbx
    movq 8(%rdi), %rbp
    movq 16(%rdi), %r12
    movq 24(%rdi), %r13
    movq 32(%rdi), %r14
    movq 40(%rdi), %r15
    movq 48(%rdi), %rsp
    movq 56(%rdi), %rcx
    movq %rsi, %rax
    testq %rax, %rax
    jnz 1f
    incq %rax                  # longjmp(0) vira 1
1:
    jmp *%rcx

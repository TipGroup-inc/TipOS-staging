# TipOS :: tipos_start_asm.S - ponto de entrada do libjvm no TipOS.
#
# O kernel entrega a stack inicial (argc/argv/envp/auxv). Antes de qualquer
# código do HotSpot a gente captura o RSP e inicializa o TLS (Thread::
# _thr_current é __thread). Depois chama tipos_start_c, que nunca retorna.
#
# **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_start_asm.S`

    .text
    .globl _start
    .type _start, @function
_start:
    movq %rsp, %rdi     # &argc (stack inicial do processo)
    andq $-16, %rsp    # ABI: 16-byte antes do call
    call tipos_start_c
1:  hlt
    jmp 1b

    .section .note.GNU-stack,"",@progbits

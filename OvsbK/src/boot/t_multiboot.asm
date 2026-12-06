
BITS 64
global _start
_start:
    ; multiboot v1 header
    dd 0x1BADB002
    dd -0x1BADB002
    dd 0x00000000   ; summ
    ; end tag
    dw 0
    dw 0
    dd 8
    jmp $
times 1024 db 0
section .text
align 4
    nop
    jmp $$

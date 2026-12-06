; OvsbOS Redondo - Fase 1: Boot (Assembly) + Long Mode + kmain em Zig
; Assembly-only boot (C/ASM apenas para boot, por politica do reboot).

bits 32

section .multiboot progbits align=8

; ===== Multiboot2 header (GRUB2) =====
; Spec: magic, architecture, header_length, checksum, tags...
; checksum = -(magic + arch + header_length) mod 2^32, calculado pelo NASM.
mb2_start:
    dd 0xE85250D6                      ; magic Multiboot2
    dd 0                               ; architecture = 0 (i386 protected mode)
    dd mb2_end - mb2_start             ; header_length (inclui a end tag)
    dd 0x100000000 - (0xE85250D6 + (mb2_end - mb2_start)) ; checksum
    ; tag framebuffer preference (type 6): pede 1024x768x32 ao GRUB.
    ; 1280x800 NAO e modo VBE padrao do QEMU (Bochs): o GRUB nao
    ; consegue seta-lo e entrega a tag fb de texto (0xb8000, 80x25).
    ; 1024x768x32 e VBE padrao e funciona. O virtio-gpu (preferido)
    ; ignora esta tag e usa o display do host (1280x800).
    dw 6                               ; type = 6 (framebuffer preference)
    dw 1                               ; flags = bit0=1 (modo obrigatório)
    dd 20                              ; size = 20 bytes (sem padding)
    dd 1024                            ; width
    dd 768                             ; height
    dd 32                              ; depth (bpp)
    dd 0                               ; padding p/ alinhar em 8 bytes
    ; end tag (type 0, flags 0, size 8)
    dw 0                               ; type = 0 (end tag)
    dw 0                               ; flags = 0
    dd 8                               ; size = 8
mb2_end:

section .text

global _start
extern kmain
extern serial_putchar

_start:
    mov esp, stack_top

    ; ── Fase 2: debug markers no kernel bootstrap ──
    ; ATENCAO: em NASM o ';' inicia comentario ate o fim da linha — NAO
    ; da para separar duas instrucoes com ';' (o `call` depois do ';'
    ; era descartado em silencio e os markers 'B'/'K' nunca saiam).
    mov edi, 'B'
    call serial_putchar
    mov edi, 'K'
    call serial_putchar

    ; salva magic + ponteiro Multiboot2 info (antes do long mode)
    mov [saved_magic], eax
    mov [saved_mbinfo], ebx

    ; cr4: PAE + OSFXSR + OSXMMEXCPT (obrigatorio Long Mode)
    mov eax, cr4
    or eax, (1 << 5) | (1 << 9) | (1 << 10)
    mov cr4, eax

    ; PML4 <- tabela de paginação (identity 1GB)
    mov eax, pml4_table
    mov cr3, eax

    ; EFER.LME = 1 (Long Mode Enable)
    mov ecx, 0xC0000080
    rdmsr
    or eax, 1 << 8
    wrmsr

    ; CR0: PG + PE
    mov eax, cr0
    or eax, 0x80000001
    mov cr0, eax

    lgdt [gdt64_ptr]

    jmp 0x08:_start64

bits 64
global _start64
_start64:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    mov rsp, stack_top

    extern __bss_start
    extern __bss_end
    lea rdi, [rel __bss_start]
    lea rcx, [rel __bss_end]
    sub rcx, rdi
    xor eax, eax
    cld
    rep stosb

    ; kmain (Rust): rdi = magic, rsi = mb_info
    mov edi, [saved_magic]
    mov esi, [saved_mbinfo]
    call kmain

    cli
    hlt

section .data
global saved_magic
global saved_mbinfo
saved_magic:  dd 0
saved_mbinfo: dd 0

section .text
global gdt64
global gdt_tss_slot
; GDT 64-bit
gdt64:
    dq 0                         ; 0x00: null
    dq 0x0020980000000000        ; 0x08: code64 ring0
    dq 0x00CF92000000FFFF        ; 0x10: data64 ring0 (limite 0xFFFFF, G=1)
    dq 0x0020FA0000000000        ; 0x18: code64 ring3
    dq 0x00CFF2000000FFFF        ; 0x20: data64 ring3 (limite 0xFFFFF, G=1)
    dq 0x0020FA0000000000        ; 0x28: code64 ring3 (duplicado p/ SYSRET — ver star.rs)
gdt_tss_slot:
    dq 0, 0                      ; 0x30: TSS (preenchido em Rust, Fase 3)
gdt64_end:
gdt64_ptr:
    dw gdt64_end - gdt64 - 1
    dq gdt64

section .paging
align 4096
global pml4_table
global pdp_table
global pd_table
pml4_table:
    dq pdp_table + 7
    times 511 dq 0
pdp_table:
    dq pd_table + 7
    times 511 dq 0
pd_table:
    %assign i 0
    %rep 512
        dq (i * 0x200000) + 0x87   ; 0x87 = Present | R/W | User | PS (2MB) — User p/ Ring 3 (Fase 3)
        %assign i i+1
    %endrep

section .bss
align 16
stack_bottom: resb 16384
global stack_top
stack_top:

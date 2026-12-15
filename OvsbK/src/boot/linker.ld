/* OvsbOS Redondo - linker.ld - Kernel (Multiboot2 + Long Mode)
 * ENTRY(_start) -> bootstrap em boot.asm -> kmain (Rust).
 * End. 0x20000000, mapa identity 1GB (2MB pages) em boot.asm.
 * (2026-12-15: era 0x16000000; subiu p/ a arena anonima ir de 256 MB
 * para 416 MB - o javac nao cabia com o metaspace.)
 *
 * Multiboot2: o cabecalho deve estar nos primeiros 32 KiB do arquivo.
 * .multiboot e a PRIMEIRA secao do ELF (offset 0x1000 apos os headers).
 *
 * TODAS as secoes devem ser declaradas aqui: secoes orfas (.rodata.*,
 * .eh_frame*) sao inseridas pelo ld entre .paging e .bss e fariam
 * __bss_start apontar para elas — o rep stosb do boot.asm entao zeraria
 * as strings do kernel (sintoma: write() imprime \0 com n correto,
 * pois o GCC faz fold de strlen("literal")).
 */
ENTRY(_start)

SECTIONS
{
    . = 0x20000000;

    .multiboot ALIGN(8) : {
        KEEP(*(.multiboot))
    }

    . = ALIGN(4096);
    .text : {
        *(.text)
        *(.text.*)
    }

    .rodata : {
        *(.rodata)
        *(.rodata.*)
    }

    .data.rel.ro : {
        *(.data.rel.ro)
        *(.data.rel.ro.*)
    }

    .got : {
        *(.got)
        *(.got.*)
    }

    .data : {
        *(.data)
        *(.data.*)
    }

    .paging ALIGN(4096) : {
        *(.paging)
    }

    .eh_frame_hdr : { *(.eh_frame_hdr) }
    .eh_frame : { *(.eh_frame) }

    /* .bss comeca aqui: o wipe do boot.asm usa __bss_start..__bss_end. */
    . = ALIGN(4096);
    __bss_start = .;
    .bss (NOLOAD) : {
        *(.bss)
        *(.bss.*)
        *(COMMON)
    }
    . = ALIGN(4096);
    __bss_end = .;

    /* Heap global do kernel: região para o alocador free-list.
     * Fica acima do `.bss` (pilha do bootstrap) e dentro do mapeamento
     * identidade de 1GB feito pelo boot.asm.
     */
    . = ALIGN(4096);
    __heap_start = .;
    . = __heap_start + 0x100000;   /* 1 MB */
    __heap_end = .;


    /DISCARD/ : {
        *(.comment)
        *(.note.*)
    }
}

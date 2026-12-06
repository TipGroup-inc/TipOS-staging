/* OvsbOS ORRA - Link script dos ELFs de userland (Fase 5).
 * Cada programa e um ELF64 estatico, -nostdlib, -no-pie, entry _start.
 * A base e passada por -Ttext= (cada programa tem a sua, ver Makefile):
 *   shell 0x02000000, hello 0x02100000, x11 0x02200000,
 *   wm 0x02300000, term 0x02400000, linux-hello 0x02500000.
 * O carregador ELF do kernel (src/compat/linux/elf.rs) carrega os
 * segmentos PT_LOAD no p_vaddr (identidade, RAM livre abaixo de 1 GB).
 */
ENTRY(_start)
PHDRS
{
    text PT_LOAD FLAGS(5);  /* R+X: codigo e rodata */
    data PT_LOAD FLAGS(6);  /* RW: dados e bss */
}
SECTIONS
{
    .text : { *(.text) *(.text.*) } :text
    .rodata : { *(.rodata) *(.rodata.*) } :text
    .data : { *(.data) *(.data.*) } :data
    .bss : { *(.bss) *(.bss.*) *(COMMON) } :data
    /DISCARD/ : { *(.comment) *(.note.*) *(.eh_frame*) }
}

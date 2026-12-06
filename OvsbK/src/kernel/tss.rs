// OvsbOS ORRA - TSS (Task State Segment) - Fase 3.
// Porte de tss.zig do Redondo para Rust puro.
//
// Sem TSS carregada, uma interrupcao vindo do Ring 3 (int 0x80) nao tem
// para onde trocar a stack: a CPU usa TSS.rsp0 (+ ss0) ao entrar em Ring 0.
// Este modulo:
//   - define a TSS de 104 bytes (0x68) no layout x86-64,
//   - preenche o descritor de 16 bytes no slot gdt_tss_slot (0x30) da GDT
//     de boot.asm,
//   - carrega via `ltr 0x30`,
//   - serve de stack de IRQ (irq_stack) para syscalls vindas do Ring 3.
//
// Layout (packed, igual ao tss.c do Redondo):
//   reserved0(0) rsp0(4) rsp1(12) rsp2(20) reserved1(28) ist1..7(36..92)
//   reserved2(92) reserved3(100) iomap_base(102)
// O QEMU le rsp0 em tr.base+4 (get_rsp_from_tss: index = 8*level+4).
//
// NOTA: o rsp0 fica no offset 4 (nao 0). Com rsp0 no offset 0, o QEMU lia
// a metade alta (zero) e o push da syscall caia em CR2=-8 (bug do Redondo).

use core::arch::asm;

/// Slot do TSS na GDT (boot.asm): 0x30, 16 bytes.
/// A GDT tem um segmento de codigo Ring 3 duplicado em 0x28 (para o SYSRET
/// do modo Linux — ver star.rs); por isso o slot do TSS e 0x30, nao 0x28.
pub const TSS_SELECTOR: u16 = 0x30;

// Slot do descritor na GDT, definido em boot.asm (16 bytes, zeroed).
extern "C" {
    static mut gdt_tss_slot: u8;
}

/// TSS de 104 bytes, layout do hardware x86-64.
#[repr(C, packed)]
struct Tss {
    reserved0: u32, // 0x00 (cabecalho de 4 bytes — ver nota no topo)
    rsp0: u64,      // 0x04
    rsp1: u64,      // 0x0C
    rsp2: u64,      // 0x14
    reserved1: u64, // 0x1C
    ist1: u64,      // 0x24
    ist2: u64,      // 0x2C
    ist3: u64,      // 0x34
    ist4: u64,      // 0x3C
    ist5: u64,      // 0x44
    ist6: u64,      // 0x4C
    ist7: u64,      // 0x54
    reserved2: u64, // 0x5C
    reserved3: u16, // 0x64
    iomap_base: u16, // 0x66
}

/// Stack dedicada as interrupcoes vindas do Ring 3 (TSS.rsp0).
static mut IRQ_STACK: [u8; 8192] = [0; 8192];

static mut TSS: Tss = Tss {
    reserved0: 0,
    rsp0: 0,
    rsp1: 0,
    rsp2: 0,
    reserved1: 0,
    ist1: 0,
    ist2: 0,
    ist3: 0,
    ist4: 0,
    ist5: 0,
    ist6: 0,
    ist7: 0,
    reserved2: 0,
    reserved3: 0,
    iomap_base: 0,
};

/// Topo da stack de IRQ (endereco para onde a CPU troca em interrupcoes
/// vindas do Ring 3). Tambem usado pelo stub `syscall` do modo Linux.
pub fn irq_stack_top() -> usize {
    core::ptr::addr_of!(IRQ_STACK) as usize + 8192
}

fn put16(desc: *mut u8, off: usize, v: u16) {
    unsafe {
        core::ptr::write_volatile(desc.add(off), (v & 0xFF) as u8);
        core::ptr::write_volatile(desc.add(off + 1), ((v >> 8) & 0xFF) as u8);
    }
}

fn put32(desc: *mut u8, off: usize, v: u32) {
    unsafe {
        core::ptr::write_volatile(desc.add(off), (v & 0xFF) as u8);
        core::ptr::write_volatile(desc.add(off + 1), ((v >> 8) & 0xFF) as u8);
        core::ptr::write_volatile(desc.add(off + 2), ((v >> 16) & 0xFF) as u8);
        core::ptr::write_volatile(desc.add(off + 3), ((v >> 24) & 0xFF) as u8);
    }
}

/// Preenche o descritor do TSS na GDT e carrega com `ltr`.
///
/// # Safety
/// Escreve no descritor da GDT (hardware le) e executa `ltr`. Chamar uma
/// vez, em Ring 0, antes de entrar no userland (kmain, Fase 3).
/// As escritas usam `write_volatile`: o hardware le o descritor e o
/// compilador nao pode elimina-las como dead-store.
pub unsafe fn init() {
    TSS.rsp0 = irq_stack_top() as u64;
    TSS.iomap_base = core::mem::size_of::<Tss>() as u16; // sem bitmap de I/O

    // Descritor de TSS 64-bit no slot 0x30 da GDT:
    //   limit_low u16 | base_low u16 | base_mid u8 | access(0x89) u8 |
    //   gran/limit_high u8 | base_high u8 | base_high2 u32
    let base = core::ptr::addr_of!(TSS) as usize;
    let limit: u32 = (core::mem::size_of::<Tss>() - 1) as u32;
    let desc = core::ptr::addr_of_mut!(gdt_tss_slot);
    put16(desc, 0, (limit & 0xFFFF) as u16);
    put16(desc, 2, (base & 0xFFFF) as u16);
    core::ptr::write_volatile(desc.add(4), ((base >> 16) & 0xFF) as u8);
    core::ptr::write_volatile(desc.add(5), 0x89); // present, TSS 64-bit, nao-busy
    core::ptr::write_volatile(desc.add(6), ((limit >> 16) & 0x0F) as u8); // G=0: limite em bytes
    core::ptr::write_volatile(desc.add(7), ((base >> 24) & 0xFF) as u8);
    put32(desc, 8, (base >> 32) as u32);

    asm!("ltr {0:x}", in(reg) TSS_SELECTOR, options(nostack, preserves_flags));
}

/// Atualiza o rsp0 (ex.: se um dia cada processo user tiver stack propria).
pub fn set_kernel_stack(top: usize) {
    unsafe {
        TSS.rsp0 = top as u64;
    }
}

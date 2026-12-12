// OvsbOS ORRA - IDT (Interrupt Descriptor Table) - Fase 3.
// Porte de idt.zig do Redondo para Rust puro.
//
// Mapeia os vetores 0..31 (excecoes da CPU) para os stubs default gerados
// em syscall_entry.asm e o vetor 0x80 (int 0x80) para o stub da syscall
// com DPL=3 (o userland pode disparar).
//
// Entrada de 16 bytes (gate 64-bit):
//   offset_low u16 | selector u16 | ist u8 | flags u8 |
//   offset_mid u16 | offset_high u32 | reserved u32
// flags = present(0x80) | DPL<<5 | type(0x0F = trap gate 64-bit)

use core::arch::asm;

/// Vetor da syscall nativa (`int 0x80`).
pub const SYSCALL_VECTOR: usize = 0x80;

/// Uma entrada da IDT (16 bytes, layout do hardware).
#[repr(C)]
#[derive(Clone, Copy)]
struct IdtEntry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    flags: u8,
    offset_mid: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtEntry {
    const fn zero() -> Self {
        IdtEntry {
            offset_low: 0,
            selector: 0,
            ist: 0,
            flags: 0,
            offset_mid: 0,
            offset_high: 0,
            reserved: 0,
        }
    }
}

/// Ponteiro da IDT para o `lidt` (limit 16 bits + base 64 bits).
#[repr(C, packed)]
struct Idtr {
    limit: u16,
    base: u64,
}

static mut IDT: [IdtEntry; 256] = [IdtEntry::zero(); 256];
static mut IDTR: Idtr = Idtr { limit: 0, base: 0 };

fn make_entry(handler: usize, dpl: u8) -> IdtEntry {
    make_entry_gate(handler, dpl, 0x0F)
}

/// Gate com tipo explicito: 0x0F = trap gate (nao limpa IF, como o
/// Redondo), 0x0E = interrupt gate (limpa IF na entrada — usado para
/// IRQs, para o handler nao ser interrompido por outra IRQ).
fn make_entry_gate(handler: usize, dpl: u8, gate: u8) -> IdtEntry {
    let flags: u8 = 0x80 | (dpl << 5) | gate;
    IdtEntry {
        offset_low: (handler & 0xFFFF) as u16,
        selector: 0x08, // code64 ring0 (GDT em boot.asm)
        ist: 0,
        flags,
        offset_mid: ((handler >> 16) & 0xFFFF) as u16,
        offset_high: (handler >> 32) as u32,
        reserved: 0,
    }
}

// Stubs em syscall_entry.asm (um por vetor 0..31 + syscall 0x80).
extern "C" {
    fn isr_stub_0();
    fn isr_stub_1();
    fn isr_stub_2();
    fn isr_stub_3();
    fn isr_stub_4();
    fn isr_stub_5();
    fn isr_stub_6();
    fn isr_stub_7();
    fn isr_stub_8();
    fn isr_stub_9();
    fn isr_stub_10();
    fn isr_stub_11();
    fn isr_stub_12();
    fn isr_stub_13();
    fn isr_stub_14();
    fn isr_stub_15();
    fn isr_stub_16();
    fn isr_stub_17();
    fn isr_stub_18();
    fn isr_stub_19();
    fn isr_stub_20();
    fn isr_stub_21();
    fn isr_stub_22();
    fn isr_stub_23();
    fn isr_stub_24();
    fn isr_stub_25();
    fn isr_stub_26();
    fn isr_stub_27();
    fn isr_stub_28();
    fn isr_stub_29();
    fn isr_stub_30();
    fn isr_stub_31();
    fn isr_syscall_stub();
    fn isr_irq_32();
    fn isr_irq_33();
    fn isr_irq_44();
}

/// Preenche a IDT e a carrega com `lidt`.
///
/// # Safety
/// Escreve nas estaticas `IDT`/`IDTR` e executa `lidt`. Chamar uma vez,
/// em Ring 0, antes de entrar no userland (kmain, Fase 3).
pub unsafe fn init() {
    let stubs: [usize; 32] = [
        isr_stub_0 as *const () as usize,
        isr_stub_1 as *const () as usize,
        isr_stub_2 as *const () as usize,
        isr_stub_3 as *const () as usize,
        isr_stub_4 as *const () as usize,
        isr_stub_5 as *const () as usize,
        isr_stub_6 as *const () as usize,
        isr_stub_7 as *const () as usize,
        isr_stub_8 as *const () as usize,
        isr_stub_9 as *const () as usize,
        isr_stub_10 as *const () as usize,
        isr_stub_11 as *const () as usize,
        isr_stub_12 as *const () as usize,
        isr_stub_13 as *const () as usize,
        isr_stub_14 as *const () as usize,
        isr_stub_15 as *const () as usize,
        isr_stub_16 as *const () as usize,
        isr_stub_17 as *const () as usize,
        isr_stub_18 as *const () as usize,
        isr_stub_19 as *const () as usize,
        isr_stub_20 as *const () as usize,
        isr_stub_21 as *const () as usize,
        isr_stub_22 as *const () as usize,
        isr_stub_23 as *const () as usize,
        isr_stub_24 as *const () as usize,
        isr_stub_25 as *const () as usize,
        isr_stub_26 as *const () as usize,
        isr_stub_27 as *const () as usize,
        isr_stub_28 as *const () as usize,
        isr_stub_29 as *const () as usize,
        isr_stub_30 as *const () as usize,
        isr_stub_31 as *const () as usize,
    ];
    for (i, addr) in stubs.iter().enumerate() {
        // #BP(3)/#OF(4)/#BR(5) com DPL=3: o userland dispara int3/int0/int5
        // (igual ao Linux). Sem isso o int3 do sigtest virava #GP.
        let dpl = if i == 3 || i == 4 || i == 5 { 3 } else { 0 };
        IDT[i] = make_entry(*addr, dpl);
    }

    // Vetor 0x80: syscall via int 0x80, DPL=3 p/ Ring 3 disparar.
    IDT[SYSCALL_VECTOR] = make_entry(isr_syscall_stub as *const () as usize, 3);

    // Fase 4: IRQs do PIC (interrupt gates, DPL=0 — so o kernel recebe).
    // IRQ0 timer (0x20, mascarado por ora), IRQ1 teclado (0x21),
    // IRQ12 mouse (0x2C). Os stubs vivem em syscall_entry.asm.
    IDT[0x20] = make_entry_gate(isr_irq_32 as *const () as usize, 0, 0x0E);
    IDT[0x21] = make_entry_gate(isr_irq_33 as *const () as usize, 0, 0x0E);
    IDT[0x2C] = make_entry_gate(isr_irq_44 as *const () as usize, 0, 0x0E);

    IDTR = Idtr {
        limit: (core::mem::size_of::<[IdtEntry; 256]>() - 1) as u16,
        base: core::ptr::addr_of!(IDT) as u64,
    };
    asm!("lidt [{}]", in(reg) core::ptr::addr_of!(IDTR), options(nostack, preserves_flags));
}

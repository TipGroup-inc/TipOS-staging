// OvsbOS ORRA - PIC 8259 (Fase 4).
//
// Porte do protocolo 8259 (o Redondo nao o usava: tudo era polling).
// O PIC e remapeado para os vetores 0x20 (master, IRQ0-7) e 0x28 (slave,
// IRQ8-15), porque os vetores 0..31 sao excecoes da CPU. Sem o remap,
// IRQ1 (teclado) chegaria como vetor 9 (#MF) e IRQ12 (mouse) como 12 (#SS).
//
// Mascaras iniciais: timer (IRQ0) mascarado ate `pit::init()` +
// `unmask_timer()` (o PIT vira o relogio: 1000 Hz em IRQ_TICKS);
// teclado (IRQ1) e mouse (IRQ12) abertos. O bit de cascata (IRQ2,
// master) fica sempre aberto. Sem preempcao: o handler do timer so
// conta ticks (o escalonador continua cooperativo).
//
// O handler de IRQ (src/kernel/syscall_entry.asm, `irq_common`) chama
// `irq_dispatch` (em syscall.rs) e ele chama `pic::eoi` ao final.
// O handler NAO toca em buffers nem locks: so marca flags atomicas e
// contadores. Quem drena o hardware sao as funcoes de polling
// (`keyboard_poll`, `mouse_poll_hw`), chamadas em contexto de thread —
// assim um IRQ nunca tenta adquirir um `spin::Mutex` ja segurado pela
// thread interrompida (deadlock).

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const PIC1_CMD: u16 = 0x20;
const PIC1_DATA: u16 = 0x21;
const PIC2_CMD: u16 = 0xA0;
const PIC2_DATA: u16 = 0xA1;

/// Vetor base do master (IRQ0 -> 0x20) e do slave (IRQ8 -> 0x28).
pub const IRQ0_VECTOR: usize = 0x20;
pub const IRQ1_VECTOR: usize = 0x21;
pub const IRQ12_VECTOR: usize = 0x2C;

/// Contadores de IRQ (diagnostico, lidos pelas threads do kernel).
pub static IRQ_TICKS: AtomicU64 = AtomicU64::new(0);
pub static IRQ_KBD_COUNT: AtomicU64 = AtomicU64::new(0);
pub static IRQ_MOUSE_COUNT: AtomicU64 = AtomicU64::new(0);
pub static IRQ_SPURIOUS_COUNT: AtomicU64 = AtomicU64::new(0);

/// Ha byte de teclado pendente no i8042 (posto pelo IRQ1).
pub static KBD_IRQ_PENDING: AtomicBool = AtomicBool::new(false);
/// Ha byte AUX (mouse) pendente no i8042 (posto pelo IRQ12).
pub static MOUSE_IRQ_PENDING: AtomicBool = AtomicBool::new(false);

fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}

/// End-of-Interrupt: IRQ>=8 precisa de EOI no slave E no master.
pub fn eoi(irq: u8) {
    if irq >= 8 {
        outb(PIC2_CMD, 0x20);
    }
    outb(PIC1_CMD, 0x20);
}

/// Abre o IRQ0 (timer do PIT): a partir daqui IRQ_TICKS avanca a
/// 1000 Hz e o relogio (clock_gettime/nanosleep) passa a existir.
/// Chamar DEPOIS de `pit::init()` programar o divisor. Sem preempcao:
/// o handler so conta ticks e manda EOI.
pub fn unmask_timer() {
    // Master 0xF8 = tudo mascarado exceto IRQ0 (timer), IRQ1 (kbd)
    // e IRQ2 (cascata); slave mantem so IRQ12 (mouse).
    outb(PIC1_DATA, 0xF8);
}

/// Remapa e desmascara so IRQ1 (teclado) e IRQ12 (mouse).
/// Chamar uma vez, em Ring 0, depois de `idt::init()` ter registrado os
/// vetores 0x20..0x2F (gates de interrupcao, DPL=0).
pub fn init() {
    // ICW1: init + ICW4 necessario.
    outb(PIC1_CMD, 0x11);
    outb(PIC2_CMD, 0x11);
    // ICW2: vetores base.
    outb(PIC1_DATA, 0x20);
    outb(PIC2_DATA, 0x28);
    // ICW3: master tem slave no IRQ2 (0x04); slave e o filho 2.
    outb(PIC1_DATA, 0x04);
    outb(PIC2_DATA, 0x02);
    // ICW4: modo 8086.
    outb(PIC1_DATA, 0x01);
    outb(PIC2_DATA, 0x01);
    // Mascaras: master 0xF9 = tudo mascarado exceto IRQ1 (kbd) e IRQ2
    // (cascata); slave 0xEF = tudo mascarado exceto IRQ12 (mouse).
    // IRQ0 (timer) fica mascarado ate `pit::init()` + `unmask_timer()`.
    outb(PIC1_DATA, 0xF9);
    outb(PIC2_DATA, 0xEF);
}

/// Despacho de IRQ, chamado pelo stub `irq_common` (syscall_entry.asm).
/// `vector` e o numero do vetor (0x20..0x2F). Nao usa serial nem locks.
pub fn irq_dispatch(vector: usize) {
    match vector {
        IRQ0_VECTOR => {
            IRQ_TICKS.fetch_add(1, Ordering::Relaxed);
            // Acorda futexes com deadline vencido (try_lock: se a IRQ
            // interrompeu alguém com o lock, tenta no próximo tick).
            crate::futex::timer_tick();
            eoi(0);
        }
        IRQ1_VECTOR => {
            IRQ_KBD_COUNT.fetch_add(1, Ordering::Relaxed);
            KBD_IRQ_PENDING.store(true, Ordering::Relaxed);
            eoi(1);
        }
        IRQ12_VECTOR => {
            IRQ_MOUSE_COUNT.fetch_add(1, Ordering::Relaxed);
            MOUSE_IRQ_PENDING.store(true, Ordering::Relaxed);
            eoi(12);
        }
        0x20..=0x2F => {
            IRQ_SPURIOUS_COUNT.fetch_add(1, Ordering::Relaxed);
            let irq = (vector - 0x20) as u8;
            eoi(irq);
        }
        _ => {}
    }
}

// OvsbOS ORRA - PIT 8254 (relogio real).
//
// Ate 2026-12-04 o kernel nao tinha relogio: clock_gettime devolvia
// {0,0} e nanosleep retornava na hora. Isso travou o Openbox: o
// servidor X carimba os eventos com o tempo do sistema (tudo 0), e o
// `next_time()` do Openbox espera um PropertyNotify com timestamp != 0
// — o evento chegava com time=0, o `find_timestamp` rejeitava e ele
// ficava bloqueado em XNextEvent p/ sempre, sem nunca virar WM (sem
// SubstructureRedirect, sem _NET_SUPPORTING_WM_CHECK, janela sem
// decoracao). A causa raiz era a falta do relogio, nao o X nem o WM.
//
// O PIT (canal 0, modo 3) gera IRQ0 a 1000 Hz; o handler (pic.rs) ja
// contava os ticks em IRQ_TICKS — so estava mascarado. `pit_init`
// programa o divisor e `pic::unmask_timer` abre o IRQ0. Nao ha
// preempcao: o handler so incrementa um contador atomico e manda EOI
// (o escalonador continua cooperativo).
//
// Sem RTC, CLOCK_REALTIME == CLOCK_MONOTONIC (segundos desde o boot).

use core::arch::asm;
use core::sync::atomic::Ordering;

/// Frequencia de entrada do PIT (Hz).
pub const PIT_FREQ: u64 = 1_193_182;
/// Ticks por segundo (frequencia do IRQ0).
pub const PIT_HZ: u64 = 1000;
/// Divisor do canal 0 p/ 1000 Hz (1193182/1193 = 1000,15 Hz).
pub const PIT_DIVISOR: u64 = 1193;

const PIT_CH0_DATA: u16 = 0x40;
const PIT_CMD: u16 = 0x43;

fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}

/// Programa o canal 0 (modo 3, onda quadrada) p/ PIT_HZ.
/// Chamar com o IRQ0 ainda mascarado; depois, `pic::unmask_timer()`.
pub fn init() {
    // 0x36 = canal 0, lobyte/hibyte, modo 3.
    outb(PIT_CMD, 0x36);
    outb(PIT_CH0_DATA, (PIT_DIVISOR & 0xFF) as u8);
    outb(PIT_CH0_DATA, ((PIT_DIVISOR >> 8) & 0xFF) as u8);
}

/// Ticks de IRQ0 desde o boot.
pub fn ticks() -> u64 {
    crate::drivers::pic::IRQ_TICKS.load(Ordering::Relaxed)
}

/// Nanosegundos desde o boot (u128 p/ nao estourar: ticks * 1193 * 1e9
/// passa de u64 em ~4,6 h de uptime).
pub fn now_ns() -> u64 {
    let ns = (ticks() as u128) * (PIT_DIVISOR as u128) * 1_000_000_000u128 / (PIT_FREQ as u128);
    ns as u64
}

/// Milissegundos desde o boot (o que o Xorg usa p/ os timestamps).
pub fn now_ms() -> u64 {
    now_ns() / 1_000_000
}

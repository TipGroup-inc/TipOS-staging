//! Disciplina de linha TTY (Fase 6) — modo raw/canônico, eco e DSR.
//!
//! O `busybox sh` interativo precisa de um TTY de verdade:
//! - TCSETS para por o stdin em modo raw (ICANON limpo) e ler byte a
//!   byte (o ash faz o próprio line editing; o modo canônico do
//!   kernel — linha até `\n` — não serve para ele).
//! - Resposta ao DSR `ESC[6n` (Device Status Report): o ash envia
//!   `ESC[6n` para saber a posição do cursor e trava esperando a
//!   resposta `ESC[{linha};{coluna}R`. O serial do QEMU não tem um
//!   emulador de terminal para responder, então o kernel intercepta
//!   o `ESC[6n` na SAÍDA e injeta a resposta no buffer de entrada.
//!
//! O termios é global (um só console: serial + teclado PS/2).
//! Cursor (linha/coluna) é rastreado a partir da saída serial
//! (caracteres imprimíveis avançam a coluna, `\n` avança a linha).

// Bits do lflag (termios, Linux).
pub const ICANON: u32 = 0x0002;
pub const ECHO: u32 = 0x0008;
pub const ISIG: u32 = 0x0001;

// lflag padrão (o mesmo do termios falso de syscalls.rs):
// ISIG|ICANON|ECHO|ECHOE|ECHOK|ECHONL|NOFLSH|TOSTOP|IEXTEN.
const DEFAULT_LFLAG: u32 = 0x8A3B;

static mut LFLAG: u32 = DEFAULT_LFLAG;
static mut CURSOR_ROW: u32 = 0;
static mut CURSOR_COL: u32 = 0;

// Buffer de entrada injetada (respostas ao DSR). O `do_read` o
// consulta antes do teclado.
const INJ_SIZE: usize = 64;
static mut INJECTED: [u8; INJ_SIZE] = [0; INJ_SIZE];
static mut INJ_HEAD: usize = 0;
static mut INJ_TAIL: usize = 0;

// Máquina de estado p/ detectar `ESC[6n` na saída.
static mut DSR_STATE: u8 = 0; // 0=idle, 1=viu ESC, 2=viu ESC[, 3=viu ESC[6

pub fn lflag() -> u32 {
    unsafe { LFLAG }
}

pub fn set_lflag(v: u32) {
    unsafe {
        LFLAG = v;
    }
}

pub fn is_canonical() -> bool {
    unsafe { (LFLAG & ICANON) != 0 }
}

pub fn is_echo() -> bool {
    unsafe { (LFLAG & ECHO) != 0 }
}

fn inj_push(b: u8) {
    unsafe {
        let next = (INJ_HEAD + 1) % INJ_SIZE;
        if next == INJ_TAIL {
            return;
        }
        INJECTED[INJ_HEAD] = b;
        INJ_HEAD = next;
    }
}

pub fn pop_injected() -> Option<u8> {
    unsafe {
        if INJ_HEAD == INJ_TAIL {
            return None;
        }
        let b = INJECTED[INJ_TAIL];
        INJ_TAIL = (INJ_TAIL + 1) % INJ_SIZE;
        Some(b)
    }
}

pub fn injected_available() -> bool {
    unsafe { INJ_HEAD != INJ_TAIL }
}

/// Injeta a resposta ao DSR: `ESC[{linha};{coluna}R` (1-based).
fn inject_dsr_response() {
    let (row, col) = unsafe { (CURSOR_ROW, CURSOR_COL) };
    // Monta "ESC[{row+1};{col+1}R" sem formatação (no_std).
    let mut num = [0u8; 8];
    inj_push(0x1B);
    inj_push(b'[');
    let mut n = row + 1;
    let mut digits = 0;
    if n == 0 {
        num[0] = b'0';
        digits = 1;
    } else {
        let mut tmp = [0u8; 8];
        let mut t = 0;
        while n > 0 {
            tmp[t] = b'0' + (n % 10) as u8;
            n /= 10;
            t += 1;
        }
        while t > 0 {
            t -= 1;
            num[digits] = tmp[t];
            digits += 1;
        }
    }
    for i in 0..digits {
        inj_push(num[i]);
    }
    inj_push(b';');
    let mut n = col + 1;
    let mut digits = 0;
    if n == 0 {
        num[0] = b'0';
        digits = 1;
    } else {
        let mut tmp = [0u8; 8];
        let mut t = 0;
        while n > 0 {
            tmp[t] = b'0' + (n % 10) as u8;
            n /= 10;
            t += 1;
        }
        while t > 0 {
            t -= 1;
            num[digits] = tmp[t];
            digits += 1;
        }
    }
    for i in 0..digits {
        inj_push(num[i]);
    }
    inj_push(b'R');
}

/// Chamado para cada byte escrito no serial (fd 1/2).
/// Rastreia o cursor e detecta o DSR `ESC[6n` na saída.
pub fn on_output_byte(b: u8) {
    // Máquina de estado do DSR.
    unsafe {
        match DSR_STATE {
            0 => {
                if b == 0x1B {
                    DSR_STATE = 1;
                }
            }
            1 => {
                if b == b'[' {
                    DSR_STATE = 2;
                } else if b == 0x1B {
                    DSR_STATE = 1;
                } else {
                    DSR_STATE = 0;
                }
            }
            2 => {
                if b == b'6' {
                    DSR_STATE = 3;
                } else if b == 0x1B {
                    DSR_STATE = 1;
                } else {
                    DSR_STATE = 0;
                }
            }
            3 => {
                if b == b'n' {
                    inject_dsr_response();
                }
                DSR_STATE = 0;
            }
            _ => DSR_STATE = 0,
        }
    }
    // Rastreio do cursor (ignora sequências de escape).
    unsafe {
        match b {
            b'\n' => {
                CURSOR_ROW += 1;
                CURSOR_COL = 0;
            }
            b'\r' => {
                CURSOR_COL = 0;
            }
            0x08 => {
                CURSOR_COL = CURSOR_COL.saturating_sub(1);
            }
            0x20..=0x7E => {
                CURSOR_COL += 1;
                if CURSOR_COL >= 80 {
                    CURSOR_COL = 0;
                    CURSOR_ROW += 1;
                }
            }
            _ => {}
        }
    }
}

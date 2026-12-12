// OvsbOS ORRA - Driver de mouse PS/2, I/O do i8042 (Fase 4).
//
// Porte de `mouse.zig` do Redondo (parte de I/O) para Rust puro. A
// logica pura (decodificador de pacotes de 3 bytes, clamp, buffer cru)
// ja existe em `src/kernel/mouse.rs` (`MOUSE.process_byte`); este
// modulo e so o hardware: controlador i8042, porta AUX, reset e polling.
//
// Protocolo (igual ao Redondo):
//   - habilita a 2a porta do i8042 (0xA8) e o bit de IRQ do mouse no
//     config byte (0x02), preservando os outros bits (o teclado usa 0x01);
//   - reset AUX (0xFF): espera ACK (0xFA), self-test (0xAA) e ID;
//   - valores de fabrica (0xF6) e inicio do stream (0xF4);
//   - `poll_hw()` drena os bytes AUX ja disponiveis e alimenta o
//     decodificador. So consome bytes com bit AUX (0x20) ligado: nunca
//     rouba bytes do teclado (o teclado faz o inverso em keyboard_poll).
//   - O IRQ12 nao drena nada (ver pic.rs): ele so marca MOUSE_IRQ_PENDING
//     e o polling e feito em contexto de thread, sem deadlock de lock.
//
// **Caminho do Codigo:** `src/drivers/ps2_mouse.rs`
// **Depende de:** [../kernel/mouse.rs](../kernel/mouse.rs) (decodificador),
//   [pic.rs](pic.rs) (flag de IRQ12)
// **E dependencia de:** [../kernel/main.rs](../kernel/main.rs) (init),
//   [../kernel/syscall.rs](../kernel/syscall.rs) (read de /dev/input/mice)

use crate::drivers::pic;
use crate::mouse::MOUSE;
use core::arch::asm;

const CMD_PORT: u16 = 0x64;
const DATA_PORT: u16 = 0x60;

const STATUS_OUTPUT: u8 = 0x01;
const STATUS_INPUT_BUSY: u8 = 0x02;
const STATUS_AUX: u8 = 0x20;

fn inb(port: u16) -> u8 {
    let value: u8;
    unsafe {
        asm!("in al, dx", out("al") value, in("dx") port, options(nomem, nostack, preserves_flags));
    }
    value
}

fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}

fn wait_input_empty() -> bool {
    // Teto em tentativas (antes 100 mil): sob KVM o guest roda a
    // velocidade real e 100 mil inb (~1 ms) podem expirar antes de
    // o QEMU responder ao comando — o init do mouse falhava e o
    // mouse nunca funcionava no PC, enquanto sob TCG (lento) o mesmo
    // teto durava milissegundos a mais e passava. 1 milhao da ~10 ms
    // de margem sob KVM sem custar nada no caminho feliz (o loop sai
    // assim que o status muda).
    let mut attempts: u32 = 1_000_000;
    while attempts > 0 {
        attempts -= 1;
        if inb(CMD_PORT) & STATUS_INPUT_BUSY == 0 {
            return true;
        }
    }
    false
}

fn wait_output() -> Option<u8> {
    let mut attempts: u32 = 1_000_000;
    while attempts > 0 {
        attempts -= 1;
        let status = inb(CMD_PORT);
        if status & STATUS_OUTPUT != 0 {
            return Some(status);
        }
    }
    None
}

fn controller_write(command: u8) -> bool {
    if !wait_input_empty() {
        return false;
    }
    outb(CMD_PORT, command);
    true
}

/// Le um byte do controlador que NAO seja AUX (resposta de comando).
fn controller_read() -> Option<u8> {
    while let Some(status) = wait_output() {
        let value = inb(DATA_PORT);
        if status & STATUS_AUX == 0 {
            return Some(value);
        }
    }
    None
}

/// Envia um comando para o dispositivo AUX (via 0xD4).
fn aux_write(command: u8) -> bool {
    if !controller_write(0xD4) {
        return false;
    }
    if !wait_input_empty() {
        return false;
    }
    outb(DATA_PORT, command);
    true
}

/// Le um byte AUX (bit 0x20 ligado).
fn aux_read() -> Option<u8> {
    while let Some(status) = wait_output() {
        let value = inb(DATA_PORT);
        if status & STATUS_AUX != 0 {
            return Some(value);
        }
    }
    None
}

fn aux_expect_ack() -> bool {
    aux_read() == Some(0xFA)
}

fn aux_expect_value(expected: u8) -> bool {
    aux_read() == Some(expected)
}

fn drain_aux() {
    for _ in 0..16 {
        let status = inb(CMD_PORT);
        if status & (STATUS_OUTPUT | STATUS_AUX) != (STATUS_OUTPUT | STATUS_AUX) {
            break;
        }
        let _ = inb(DATA_PORT);
    }
}

/// Inicializa o mouse PS/2. Retorna true se o dispositivo respondeu ao
/// reset (ACK + self-test 0xAA) e entrou em streaming. No QEMU sem mouse
/// PS/2 (ex.: `-display none` sem dispositivo) retorna false e o kernel
/// segue so com a logica pura ja validada.
/// Tenta a sequencia ate 3 vezes: sob KVM um passo pode falhar por
/// timing (o QEMU responde depois do teto de espera) e a proxima
/// tentativa passa — sem o retry, uma falha transitória deixava o
/// mouse morto p/ sempre.
pub fn mouse_init() -> bool {
    for _ in 0..3 {
        if mouse_init_once() {
            return true;
        }
    }
    false
}

fn mouse_init_once() -> bool {
    MOUSE.reset();
    // Liga a 2a porta do i8042 e habilita a IRQ do mouse no config byte.
    if !controller_write(0xA8) {
        return false;
    }
    if !controller_write(0x20) {
        return false;
    }
    let config = match controller_read() {
        Some(c) => c,
        None => return false,
    };
    if !controller_write(0x60) {
        return false;
    }
    if !wait_input_empty() {
        return false;
    }
    outb(DATA_PORT, config | 0x02);

    drain_aux();

    // Reset do mouse: ACK (0xFA), self-test (0xAA) e ID do dispositivo.
    if !aux_write(0xFF) {
        return false;
    }
    if !aux_expect_ack() {
        return false;
    }
    if !aux_expect_value(0xAA) {
        return false;
    }
    let _ = aux_read(); // ID do dispositivo (0x00 = mouse padrao)

    // Valores de fabrica e inicio do stream de pacotes.
    if !aux_write(0xF6) {
        return false;
    }
    if !aux_expect_ack() {
        return false;
    }
    if !aux_write(0xF4) {
        return false;
    }
    if !aux_expect_ack() {
        return false;
    }

    drain_aux();
    MOUSE.set_present(true);
    true
}

/// Drena os bytes AUX ja disponiveis no controlador e alimenta o
/// decodificador (`MOUSE.process_byte`). Chamar periodicamente em
/// contexto de thread (nunca dentro do handler de IRQ12).
/// Cada pacote completo vira eventos evdev no event1 (EV_REL/EV_KEY
/// + EV_SYN — ver kernel::input). Retorna o numero de bytes consumidos.
pub fn poll_hw() -> usize {
    if !MOUSE.get_state().present {
        return 0;
    }
    let mut n = 0;
    loop {
        let status = inb(CMD_PORT);
        if status & STATUS_OUTPUT == 0 {
            break;
        }
        if status & STATUS_AUX == 0 {
            break;
        }
        if let Some(pkt) = MOUSE.process_byte(inb(DATA_PORT)) {
            crate::input::push_mouse_packet(pkt.dx, pkt.dy, pkt.old, pkt.new);
        }
        n += 1;
    }
    if n > 0 {
        pic::MOUSE_IRQ_PENDING.store(false, core::sync::atomic::Ordering::Relaxed);
    }
    n
}

/// Status cru do controlador (debug, igual a mouse.zig).
pub fn status() -> u8 {
    inb(CMD_PORT)
}

// OvsbOS ORRA - Dispositivos de entrada evdev (struct input_event).
//
// O KDrive do Xfbdev (hw/kdrive/linux/evdev.c) le eventos do Linux
// (`struct input_event`, 24 bytes: timeval + type/code/value) de
// /dev/input/event0 (teclado) e /dev/input/event1 (mouse), e exige os
// ioctls EVIOCGRAB e EVIOCGBIT na habilitacao. Antes desta mudanca o
// event0 devolvia scancodes crus de 1 byte e o event1 nem existia:
// o X nao tinha entrada nenhuma (e o que se digitava caia no shell,
// via fd 0) — 2026-12-04.
//
// Traducao:
//   - teclado: scancode PS/2 set 1 -> keycode Linux (EV_KEY press/
//     release + EV_SYN), com timestamp do PIT. Os codigos base sao
//     identidade na maioria (KEY_A = 0x1E etc.); os estendidos
//     (0xE0 xx) vao por tabela (ver keyboard.rs).
//   - mouse: pacote PS/2 de 3 bytes -> EV_REL (REL_X/REL_Y) + EV_KEY
//     (BTN_LEFT/RIGHT/MIDDLE) + EV_SYN (ver ps2_mouse.rs).
//
// EVIOCGRAB: enquanto o X agarra o event0, o teclado cozido (fd 0, o
// shell) nao recebe nada — igual ao Linux (acesso exclusivo). O grab
// e limpo no fd_close (o X crashando libera o teclado de volta).
//
// **Caminho do Codigo:** `src/kernel/input.rs`
// **Depende de:** `drivers::pit` (timestamp), `spin` (filas)
// **E dependencia de:** `kernel::syscall` (do_read/do_poll),
//   `kernel::epoll` (fd_ready), `compat::linux::syscalls`
//   (do_ioctl_linux), `kernel::keyboard`, `drivers::ps2_mouse`

use spin::Mutex;

/// Tipos de evento (linux/input-event-codes.h).
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;

/// Codigos REL.
pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;

/// Codigos de botao do mouse.
pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;

/// Dispositivos: 0 = teclado (event0), 1 = mouse (event1).
pub const DEV_KBD: usize = 0;
pub const DEV_MOUSE: usize = 1;

/// struct input_event do Linux (x86-64): timeval (16 bytes) +
/// type/code (4 bytes) + value (4 bytes) = 24 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputEvent {
    pub sec: i64,
    pub usec: i64,
    pub type_: u16,
    pub code: u16,
    pub value: i32,
}

const _: () = assert!(core::mem::size_of::<InputEvent>() == 24);

const QUEUE_LEN: usize = 256;

struct EvQueue {
    buf: [InputEvent; QUEUE_LEN],
    head: usize,
    tail: usize,
}

impl EvQueue {
    const fn new() -> Self {
        EvQueue {
            buf: [InputEvent {
                sec: 0,
                usec: 0,
                type_: 0,
                code: 0,
                value: 0,
            }; QUEUE_LEN],
            head: 0,
            tail: 0,
        }
    }

    fn push(&mut self, ev: InputEvent) {
        let next = (self.head + 1) % QUEUE_LEN;
        if next == self.tail {
            return; // fila cheia: descarta (o X le rapido; nao trava)
        }
        self.buf[self.head] = ev;
        self.head = next;
    }

    fn pop(&mut self) -> Option<InputEvent> {
        if self.head == self.tail {
            return None;
        }
        let ev = self.buf[self.tail];
        self.tail = (self.tail + 1) % QUEUE_LEN;
        Some(ev)
    }

    fn available(&self) -> bool {
        self.head != self.tail
    }
}

static KBD_Q: Mutex<EvQueue> = Mutex::new(EvQueue::new());
static MOUSE_Q: Mutex<EvQueue> = Mutex::new(EvQueue::new());

/// Grab (EVIOCGRAB) por dispositivo. AtomicBool: o ioctl (contexto
/// de syscall) e o fd_close podem intercalar com o scheduler.
static GRAB_KBD: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static GRAB_MOUSE: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Timestamp do evento (segundos + microssegundos desde o boot).
fn stamp() -> (i64, i64) {
    let ms = crate::drivers::pit::now_ms();
    ((ms / 1000) as i64, ((ms % 1000) * 1000) as i64)
}

fn push_raw(q: &Mutex<EvQueue>, type_: u16, code: u16, value: i32) {
    let (sec, usec) = stamp();
    q.lock().push(InputEvent {
        sec,
        usec,
        type_,
        code,
        value,
    });
}

fn push_syn(q: &Mutex<EvQueue>) {
    push_raw(q, EV_SYN, 0, 0);
}

/// Empurra um evento de tecla (EV_KEY + EV_SYN) na fila do teclado.
pub fn push_key(code: u16, pressed: bool) {
    push_raw(&KBD_Q, EV_KEY, code, if pressed { 1 } else { 0 });
    push_syn(&KBD_Q);
}

/// Empurra um pacote de mouse (botoes + movimento + um EV_SYN).
/// `old`/`new` sao os botoes antes/depois do pacote; `dx`/`dy` sao
/// deltas de tela (dy positivo = para baixo, como o REL_Y).
pub fn push_mouse_packet(
    dx: i32,
    dy: i32,
    old: crate::mouse::MouseButtons,
    new: crate::mouse::MouseButtons,
) {
    let mut any = false;
    if old.left != new.left {
        push_raw(&MOUSE_Q, EV_KEY, BTN_LEFT, if new.left { 1 } else { 0 });
        any = true;
    }
    if old.right != new.right {
        push_raw(&MOUSE_Q, EV_KEY, BTN_RIGHT, if new.right { 1 } else { 0 });
        any = true;
    }
    if old.middle != new.middle {
        push_raw(
            &MOUSE_Q,
            EV_KEY,
            BTN_MIDDLE,
            if new.middle { 1 } else { 0 },
        );
        any = true;
    }
    if dx != 0 {
        push_raw(&MOUSE_Q, EV_REL, REL_X, dx);
        any = true;
    }
    if dy != 0 {
        push_raw(&MOUSE_Q, EV_REL, REL_Y, dy);
        any = true;
    }
    if any {
        push_syn(&MOUSE_Q);
    }
}

/// Retira um evento da fila do teclado (ou None se vazia).
pub fn pop_kbd() -> Option<InputEvent> {
    KBD_Q.lock().pop()
}

/// Retira um evento da fila do mouse (ou None se vazia).
pub fn pop_mouse() -> Option<InputEvent> {
    MOUSE_Q.lock().pop()
}

/// Ha evento na fila do teclado?
pub fn kbd_available() -> bool {
    KBD_Q.lock().available()
}

/// Ha evento na fila do mouse?
pub fn mouse_available() -> bool {
    MOUSE_Q.lock().available()
}

/// O teclado esta agarrado pelo X (EVIOCGRAB)?
pub fn kbd_grabbed() -> bool {
    GRAB_KBD.load(core::sync::atomic::Ordering::Relaxed)
}

/// O mouse esta agarrado pelo X (EVIOCGRAB)?
pub fn mouse_grabbed() -> bool {
    GRAB_MOUSE.load(core::sync::atomic::Ordering::Relaxed)
}

/// Poe/tira o grab de um dispositivo (EVIOCGRAB).
pub fn set_grab(dev: usize, on: bool) {
    let flag = if dev == DEV_MOUSE {
        &GRAB_MOUSE
    } else {
        &GRAB_KBD
    };
    flag.store(on, core::sync::atomic::Ordering::Relaxed);
}

/// Limpa o grab quando um fd do dispositivo e fechado (ex.: o X
/// crashou): o teclado volta para o shell. Chamado de fd_close.
pub fn on_fd_close(kind: usize) {
    if kind == crate::process::FD_INPUT_EVENT0 {
        set_grab(DEV_KBD, false);
    } else if kind == crate::process::FD_INPUT_EVENT2 {
        set_grab(DEV_MOUSE, false);
    }
}

/// Bitmask de tipos de evento (EVIOCGBIT(0)): 8 bytes, bit N = tipo N.
fn ev_bits(dev: usize) -> [u8; 8] {
    let mut b = [0u8; 8];
    b[0] = (1 << EV_SYN) | (1 << EV_KEY);
    if dev == DEV_MOUSE {
        b[0] |= 1 << EV_REL;
    }
    b
}

/// Bitmask de teclas do teclado (EVIOCGBIT(EV_KEY)): 64 bytes.
/// Liga os bits de todos os keycodes que o mapeamento produz.
fn key_bits_kbd() -> [u8; 64] {
    let mut b = [0u8; 64];
    for code in 1..=0x58u16 {
        if crate::keyboard::scancode_to_keycode(code as u8, false) != 0 {
            b[(code / 8) as usize] |= 1 << (code % 8);
        }
    }
    for code in 0..=0x7Fu16 {
        let k = crate::keyboard::scancode_to_keycode(code as u8, true);
        if k != 0 && (k as usize) < 512 {
            b[(k / 8) as usize] |= 1 << (k % 8);
        }
    }
    b
}

/// Bitmask de teclas do mouse (EVIOCGBIT(EV_KEY)): so os botoes.
fn key_bits_mouse() -> [u8; 64] {
    let mut b = [0u8; 64];
    for code in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
        b[(code / 8) as usize] |= 1 << (code % 8);
    }
    b
}

/// Bitmask de eixos REL do mouse (EVIOCGBIT(EV_REL)): REL_X e REL_Y.
fn rel_bits() -> [u8; 8] {
    let mut b = [0u8; 8];
    b[0] = (1 << REL_X) | (1 << REL_Y);
    b
}

fn err(code: i64) -> u64 {
    code as u64
}

/// Escreve `n` bytes de `src` no endereco de usuario `dst`.
/// Retorna false se o endereco nao for valido (EFAULT).
unsafe fn copy_to_user(dst: usize, src: &[u8]) -> bool {
    if dst == 0 || !crate::syscall::user_range_ok(dst, src.len()) {
        return false;
    }
    core::ptr::copy_nonoverlapping(src.as_ptr(), dst as *mut u8, src.len());
    true
}

/// ioctls evdev (EVIOCGRAB / EVIOCGBIT / EVIOCGABS) num fd de
/// /dev/input/event0 (teclado) ou /dev/input/event1 (mouse).
/// `cmd` ja vem mascarado p/ 32 bits (ver do_ioctl_linux).
/// O numero do ioctl carrega o tamanho: EVIOCGBIT(ev, len) =
/// _IOR('E', 0x20 + ev, len); EVIOCGRAB = _IOW('E', 0x90, int).
/// O arg do EVIOCGRAB e o valor direto (0/1), como o evdev.c do
/// KDrive passa — nao um ponteiro.
pub fn ioctl(dev: usize, cmd: usize, arg: usize) -> u64 {
    let typ = (cmd >> 8) & 0xff;
    let nr = cmd & 0xff;
    let size = (cmd >> 16) & 0x3fff;
    if typ != 0x45 {
        // 'E'
        return err(-25); // ENOTTY
    }
    // EVIOCGRAB (0x40044590): arg = 1 (agarra) / 0 (solta).
    if nr == 0x90 {
        set_grab(dev, arg != 0);
        return 0;
    }
    // EVIOCGBIT(ev): nr = 0x20 + ev.
    if (0x20..=0x2f).contains(&nr) {
        let ev = nr - 0x20;
        match ev {
            0 => {
                let b = ev_bits(dev);
                return write_bits(arg, size, &b);
            }
            1 => {
                let b = if dev == DEV_MOUSE {
                    key_bits_mouse()
                } else {
                    key_bits_kbd()
                };
                return write_bits(arg, size, &b);
            }
            2 => {
                let b = rel_bits();
                return write_bits(arg, size, &b);
            }
            // EV_ABS/MSC/SW/LED/SND/REP/FF: nao anunciamos; zeros.
            _ => {
                let b = [0u8; 64];
                return write_bits(arg, size, &b);
            }
        }
    }
    // EVIOCGABS(i): nr = 0x40 + i. So e chamado se EV_ABS estiver
    // no EVIOCGBIT(0) — nao esta. Devolve absinfo zerado mesmo assim.
    if (0x40..=0x7f).contains(&nr) {
        let b = [0u8; 24];
        return write_bits(arg, size, &b);
    }
    err(-25) // ENOTTY
}

/// Escreve ate `size` bytes do bitmask no buffer do usuario.
fn write_bits(arg: usize, size: usize, bits: &[u8]) -> u64 {
    if arg == 0 {
        return err(-14); // EFAULT
    }
    let n = core::cmp::min(size, bits.len());
    if n == 0 {
        return 0;
    }
    if unsafe { !copy_to_user(arg, &bits[..n]) } {
        return err(-14);
    }
    0
}

// OvsbOS ORRA - Kernel Rust - Mouse PS/2 (lógica pura do decodificador).
//
// Port do `mouse.zig` do OvsbOS Redondo, **apenas a parte pura**: máquina de
// estados do pacote de 3 bytes, interpretação de flags/botões, clamp de
// coordenadas e o buffer circular de bytes crus. O I/O do controlador i8042
// (`inb`/`outb`, comandos AUX) fica fora deste módulo e entra na Fase 4.
//
// **Caminho do Código:** `src/kernel/mouse.rs`
// **Depende de:** nada (sem I/O, sem alocação)
// **É dependência de:** [main.rs](main.rs) (selftest), futuro driver i8042
//
// ### Contrato com o driver (Fase 4)
//   - `Mouse::process_byte(b)` é chamado para cada byte AUX lido do i8042;
//   - `Mouse::poll_hw()` (a ser escrito na Fase 4) faz o `inb`/`outb` e
//     chama `process_byte`;
//   - `Mouse::get_state()` expõe o estado ao compositor/userland.

use spin::Mutex;

/// Resolução do desktop esperada para o cursor. A posição é absoluta e
/// limitada para o compositor nunca receber coordenadas negativas.
pub const SCREEN_WIDTH: i32 = 1280;
pub const SCREEN_HEIGHT: i32 = 800;

/// Tamanho do buffer circular de bytes crus (para `/dev/input/mice`).
pub const RAW_BUFFER_SIZE: usize = 256;

/// Bit de sincronização do pacote PS/2 de 3 bytes: só um byte com este bit
/// pode iniciar um pacote; os dois seguintes são lidos incondicionalmente.
const SYNC_BIT: u8 = 0x08;

/// Máscara de overflow: bits 6/7 do primeiro byte. Com overflow o pacote não
/// é confiável e o estado não muda.
const OVERFLOW_MASK: u8 = 0xC0;

/// Estado dos botões de um pacote PS/2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseButtons {
    pub left: bool,
    pub middle: bool,
    pub right: bool,
}

impl Default for MouseButtons {
    fn default() -> Self {
        MouseButtons {
            left: false,
            middle: false,
            right: false,
        }
    }
}

/// Estado público do mouse (espelha `MouseState` do Zig).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseState {
    pub x: i32,
    pub y: i32,
    pub buttons: MouseButtons,
    pub overflow: bool,
    pub present: bool,
    pub overflow_count: u64,
}

/// Pacote PS/2 completo, ja traduzido p/ deltas de tela.
/// Devolvido por `process_byte` quando o 3o byte fecha o pacote;
/// o driver (ps2_mouse.rs) empurra os eventos evdev a partir dele.
/// `dx`/`dy` sao deltas de tela (dy positivo = para baixo, como o
/// REL_Y do evdev) ja com o clamp aplicado; `old`/`new` sao os
/// botoes antes/depois do pacote.
#[derive(Clone, Copy, Debug)]
pub struct MousePacket {
    pub dx: i32,
    pub dy: i32,
    pub old: MouseButtons,
    pub new: MouseButtons,
}
/// Decodificador de pacotes PS/2 + estado do mouse.
///
/// É `Mutex` porque o estado é global e o kernel é single-thread; a lógica
/// (`process_byte`) não faz I/O e é determinística — é a parte validável em
/// host com o harness.
pub struct Mouse {
    inner: Mutex<Inner>,
}

struct Inner {
    x: i32,
    y: i32,
    buttons: MouseButtons,
    present: bool,
    overflow: bool,
    overflow_count: u64,
    packet: [u8; 3],
    packet_cycle: u8,
    raw: [u8; RAW_BUFFER_SIZE],
    raw_head: usize,
    raw_tail: usize,
}

/// Estado global do mouse (única instância, como os `pub var` do Zig).
pub static MOUSE: Mouse = Mouse::new();

impl Mouse {
    pub const fn new() -> Self {
        Mouse {
            inner: Mutex::new(Inner {
                x: SCREEN_WIDTH / 2,
                y: SCREEN_HEIGHT / 2,
                buttons: MouseButtons {
                    left: false,
                    middle: false,
                    right: false,
                },
                present: false,
                overflow: false,
                overflow_count: 0,
                packet: [0; 3],
                packet_cycle: 0,
                raw: [0; RAW_BUFFER_SIZE],
                raw_head: 0,
                raw_tail: 0,
            }),
        }
    }

    /// Reinicia o estado (equivalente ao começo de `mouse_init` do Zig, sem o
    /// I/O do controlador).
    pub fn reset(&self) {
        let mut m = self.inner.lock();
        m.x = SCREEN_WIDTH / 2;
        m.y = SCREEN_HEIGHT / 2;
        m.buttons = MouseButtons::default();
        m.present = false;
        m.overflow = false;
        m.overflow_count = 0;
        m.packet_cycle = 0;
        m.raw_head = 0;
        m.raw_tail = 0;
    }

    /// Marca o mouse como presente (o driver i8042 chama após o init).
    pub fn set_present(&self, present: bool) {
        self.inner.lock().present = present;
    }

    /// Empurra um byte cru para o buffer (circular, descarta se cheio).
    fn push_raw(m: &mut Inner, byte: u8) {
        let next = (m.raw_head + 1) % RAW_BUFFER_SIZE;
        if next == m.raw_tail {
            return;
        }
        m.raw[m.raw_head] = byte;
        m.raw_head = next;
    }

    /// Limita `v` ao intervalo `[min, max]`.
    fn clamp(v: i32, min: i32, max: i32) -> i32 {
        if v < min {
            min
        } else if v > max {
            max
        } else {
            v
        }
    }

    /// Aplica um pacote completo de 3 bytes ao estado (como `apply_packet`).
    /// Devolve o pacote traduzido p/ deltas de tela (ou None se houve
    /// overflow — o estado nao muda e nao ha evento evdev).
    fn apply_packet(m: &mut Inner) -> Option<MousePacket> {
        let flags = m.packet[0];

        if flags & OVERFLOW_MASK != 0 {
            m.overflow = true;
            m.overflow_count += 1;
            return None;
        }

        let x_byte = m.packet[1] as i32;
        let y_byte = m.packet[2] as i32;
        // Bit 4/5 = sinal de X/Y em complemento de dois de 9 bits (8 bits no
        // pacote). O Zig faz `byte - 256` quando o bit de sinal está ligado.
        let dx = if flags & 0x10 != 0 { x_byte - 256 } else { x_byte };
        let dy = if flags & 0x20 != 0 { y_byte - 256 } else { y_byte };

        let old = m.buttons;
        let old_x = m.x;
        let old_y = m.y;
        m.x = Self::clamp(m.x + dx, 0, SCREEN_WIDTH - 1);
        m.y = Self::clamp(m.y - dy, 0, SCREEN_HEIGHT - 1);
        m.buttons = MouseButtons {
            left: flags & 0x01 != 0,
            middle: flags & 0x04 != 0,
            right: flags & 0x02 != 0,
        };
        m.overflow = false;
        Some(MousePacket {
            dx: m.x - old_x,
            dy: m.y - old_y,
            old,
            new: m.buttons,
        })
    }

    /// Alimenta um byte do stream PS/2. Máquina de 3 estágios com o bit de
    /// sincronização no primeiro byte. Devolve o pacote completo (deltas
    /// de tela + botoes) quando o 3o byte fecha o pacote, ou None.
    pub fn process_byte(&self, byte: u8) -> Option<MousePacket> {
        let mut m = self.inner.lock();
        Self::push_raw(&mut m, byte);
        match m.packet_cycle {
            0 => {
                if byte & SYNC_BIT != 0 {
                    m.packet[0] = byte;
                    m.packet_cycle = 1;
                }
                None
            }
            1 => {
                m.packet[1] = byte;
                m.packet_cycle = 2;
                None
            }
            2 => {
                m.packet[2] = byte;
                m.packet_cycle = 0;
                Self::apply_packet(&mut m)
            }
            _ => {
                m.packet_cycle = 0;
                None
            }
        }
    }

    /// Devolve uma cópia do estado atual.
    pub fn get_state(&self) -> MouseState {
        let m = self.inner.lock();
        MouseState {
            x: m.x,
            y: m.y,
            buttons: m.buttons,
            overflow: m.overflow,
            present: m.present,
            overflow_count: m.overflow_count,
        }
    }

    /// Ha byte cru no buffer?
    pub fn raw_available(&self) -> bool {
        let m = self.inner.lock();
        m.raw_head != m.raw_tail
    }

    /// Remove um byte cru do buffer; `None` quando vazio.
    pub fn read_raw(&self) -> Option<u8> {
        let mut m = self.inner.lock();
        if m.raw_head == m.raw_tail {
            return None;
        }
        let byte = m.raw[m.raw_tail];
        m.raw_tail = (m.raw_tail + 1) % RAW_BUFFER_SIZE;
        Some(byte)
    }

    /// Autoteste no boot: roda uma sequência conhecida de pacotes e imprime o
    /// estado no serial. É a prova de que o decodificador está linkado e se
    /// comporta como o `mouse.zig` (ground truth gravado no harness de host).
    pub fn selftest(&self) {
        self.reset();
        // Pacote 1: botão esquerdo + dx=+10, dy=+5 (y cresce para cima).
        self.process_byte(0x09);
        self.process_byte(0x0A);
        self.process_byte(0x05);
        let s1 = self.get_state();
        crate::serial_write_str("Mouse: pacote1 x=");
        crate::serial_write_i32(s1.x);
        crate::serial_write_str(" y=");
        crate::serial_write_i32(s1.y);
        crate::serial_write_str(" esq=");
        crate::serial_write_str(if s1.buttons.left { "1" } else { "0" });
        crate::serial_write_str("\n");

        // Pacote 2: overflow. O byte de flags precisa do bit de sync (0x08)
        // para iniciar o pacote e dos bits 6/7 para sinalizar overflow: 0xC8.
        // Com overflow o estado não pode mudar.
        self.process_byte(0xC8);
        self.process_byte(0xFF);
        self.process_byte(0xFF);
        let s2 = self.get_state();
        crate::serial_write_str("Mouse: overflow=");
        crate::serial_write_str(if s2.overflow { "1" } else { "0" });
        crate::serial_write_str(" count=");
        crate::serial_write_num(s2.overflow_count as usize);
        crate::serial_write_str(" x=");
        crate::serial_write_i32(s2.x);
        crate::serial_write_str("\n");

        // Bytes soltos sem bit de sync não podem iniciar pacote.
        self.reset();
        self.process_byte(0x01);
        self.process_byte(0x02);
        let s3 = self.get_state();
        crate::serial_write_str("Mouse: sem-sync x=");
        crate::serial_write_i32(s3.x);
        crate::serial_write_str(" y=");
        crate::serial_write_i32(s3.y);
        crate::serial_write_str("\n");

        // O buffer de bytes crus acumula o stream na ordem de chegada.
        self.reset();
        self.set_present(true);
        self.process_byte(0x09);
        self.process_byte(0x0A);
        let raw = self.read_raw();
        let s4 = self.get_state();
        crate::serial_write_str("Mouse: raw=");
        crate::serial_write_str(if raw == Some(0x09) { "09" } else { "??" });
        crate::serial_write_str(" present=");
        crate::serial_write_str(if s4.present { "1" } else { "0" });
        crate::serial_write_str("\n");
    }
}

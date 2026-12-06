//! pty minimo (/dev/ptmx + /dev/pts/N) para o terminal st (Fase 6).
//!
//! Um pty e um par de endpoints de socket cruzados (como o pipe):
//! o que o master escreve aparece no read do slave e vice-versa.
//! Reutiliza `socket::create` / `finish_connect` / `read_from` /
//! `write_to` / `peer_alive` — nao ha ring buffer proprio aqui.
//!
//! Fluxo do musl `openpty()` (usado pelo st):
//! 1. `posix_openpt` -> open("/dev/ptmx") -> fd master (pty_create).
//! 2. `unlockpt` -> ioctl TIOCSPTLCK(0) -> 0 (no-op).
//! 3. `ptsname` -> ioctl TIOCGPTN -> numero N -> "/dev/pts/N".
//! 4. open("/dev/pts/N") -> fd slave.
//! O filho (shell) faz setsid + TIOCSCTTY no slave + dup p/ 0/1/2.
//! TCGETS/TCSETS no slave devolvem um termios padrao (o ash so
//! precisa que nao falhem; a disciplina de linha real e do TTY).
//!
//! **Caminho do Codigo:** `src/kernel/pty.rs`
//! **Depende de:** [socket.rs](socket.rs) (endpoints)
//! **E dependencia de:** [syscalls.rs](../compat/linux/syscalls.rs)
//!   (open /dev/ptmx, /dev/pts/N, ioctls) e
//!   [syscall.rs](syscall.rs) (read/write bloqueante).

use spin::Mutex;

pub const MAX_PTYS: usize = 8;

#[derive(Clone, Copy)]
struct Pty {
    used: bool,
    master_ep: usize,
    slave_ep: usize,
    // Tamanho da janela (linhas, colunas): o st poe via TIOCSWINSZ
    // no master (ttyresize) e o shell le via TIOCGWINSZ no slave.
    // Padrao 24x80 (o que o ioctl do slave devolvia fixo antes).
    rows: u16,
    cols: u16,
    // c_oflag do termios do slave (output processing). Padrao
    // OPOST|ONLCR (0x3): o `\n` que o ash escreve vira `\r\n` no
    // master, e o st (emulador de terminal) volta a coluna 0 — sem
    // isso o cursor desce mas nao volta, e a saida sai deslocada
    // p/ a direita (bug 2026-12-04, print desktop-input-3).
    // O TCSETS do slave atualiza; o TCGETS devolve.
    oflag: u32,
}

impl Pty {
    const fn empty() -> Self {
        Pty {
            used: false,
            master_ep: usize::MAX,
            slave_ep: usize::MAX,
            rows: 24,
            cols: 80,
            oflag: 0x3, // OPOST|ONLCR
        }
    }
}

static PTYS: Mutex<[Pty; MAX_PTYS]> = Mutex::new([Pty::empty(); MAX_PTYS]);
static NEXT_NUM: Mutex<u8> = Mutex::new(0);

/// Cria um par pty (master + slave). Retorna (master_ep, slave_ep, num).
/// O numero e sequencial (0..); reusa o menor livre quando acaba.
pub fn pty_create() -> Option<(usize, usize, u8)> {
    let master = crate::socket::create()?;
    let slave = match crate::socket::create() {
        Some(e) => e,
        None => {
            crate::socket::destroy(master);
            return None;
        }
    };
    crate::socket::finish_connect(master, slave);
    let mut ptys = PTYS.lock();
    // Aloca o primeiro slot livre; o numero e o indice do slot.
    for (i, p) in ptys.iter_mut().enumerate() {
        if !p.used {
            *p = Pty {
                used: true,
                master_ep: master,
                slave_ep: slave,
                rows: 24,
                cols: 80,
                oflag: 0x3, // OPOST|ONLCR
            };
            let num = i as u8;
            *NEXT_NUM.lock() = (i as u8 + 1) % MAX_PTYS as u8;
            return Some((master, slave, num));
        }
    }
    crate::socket::destroy(master);
    crate::socket::destroy(slave);
    None
}

/// Endpoint slave de um pty pelo numero (p/ open("/dev/pts/N")).
pub fn pty_slave_ep(num: u8) -> Option<usize> {
    let ptys = PTYS.lock();
    if (num as usize) < MAX_PTYS && ptys[num as usize].used {
        return Some(ptys[num as usize].slave_ep);
    }
    None
}

/// Numero do pty dado o endpoint master (p/ TIOCGPTN).
pub fn pty_num_for_master(master_ep: usize) -> Option<u8> {
    let ptys = PTYS.lock();
    for (i, p) in ptys.iter().enumerate() {
        if p.used && p.master_ep == master_ep {
            return Some(i as u8);
        }
    }
    None
}

/// Tamanho da janela (linhas, colunas) de um pty, dado qualquer um
/// dos endpoints. Default 24x80 se o pty nao existir.
pub fn pty_winsize(ep: usize) -> (u16, u16) {
    let ptys = PTYS.lock();
    for p in ptys.iter() {
        if p.used && (p.master_ep == ep || p.slave_ep == ep) {
            return (p.rows, p.cols);
        }
    }
    (24, 80)
}

/// Poe o tamanho da janela (linhas, colunas) de um pty, dado qualquer
/// um dos endpoints. O st poe via TIOCSWINSZ no master.
pub fn pty_set_winsize(ep: usize, rows: u16, cols: u16) {
    let mut ptys = PTYS.lock();
    for p in ptys.iter_mut() {
        if p.used && (p.master_ep == ep || p.slave_ep == ep) {
            p.rows = rows;
            p.cols = cols;
            return;
        }
    }
}

/// c_oflag do termios do slave de um pty, dado qualquer um dos
/// endpoints. Default OPOST|ONLCR (0x3) se o pty nao existir.
pub fn pty_oflag(ep: usize) -> u32 {
    let ptys = PTYS.lock();
    for p in ptys.iter() {
        if p.used && (p.master_ep == ep || p.slave_ep == ep) {
            return p.oflag;
        }
    }
    0x3
}

/// Poe o c_oflag do termios do slave (via TCSETS no slave).
pub fn pty_set_oflag(ep: usize, oflag: u32) {
    let mut ptys = PTYS.lock();
    for p in ptys.iter_mut() {
        if p.used && (p.master_ep == ep || p.slave_ep == ep) {
            p.oflag = oflag;
            return;
        }
    }
}

/// true se a saida do slave deve traduzir `\n` -> `\r\n` (ONLCR):
/// OPOST (0x1) e ONLCR (0x2) ligados no c_oflag.
pub fn pty_onlcr(ep: usize) -> bool {
    pty_oflag(ep) & 0x3 == 0x3
}

/// Libera um pty (quando o master fecha). Destroi o endpoint master
/// e remove o pty da tabela (novos open de /dev/pts/N falham). O
/// endpoint slave NAO e destruido aqui: um slave ja aberto (no shell)
/// continua valido e ve EOF (peer morto) no read / EPIPE no write —
/// e o proprio close do slave que o destroi (ver fd_close).
pub fn pty_destroy_by_master(master_ep: usize) {
    let mut ptys = PTYS.lock();
    for p in ptys.iter_mut() {
        if p.used && p.master_ep == master_ep {
            crate::socket::destroy(p.master_ep);
            *p = Pty::empty();
            return;
        }
    }
}

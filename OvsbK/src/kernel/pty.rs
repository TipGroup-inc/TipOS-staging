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
//!
//! **Disciplina de linha** (2026-12-14): o termios por pty guarda
//! iflag/lflag/cc; a entrada do master passa por modo canonico (buffer de
//! linha, entrega no `\n`, `VEOF` de linha nao vazia), echo (inclusive
//! apagar), `VERASE`/`VKILL` e `ICRNL`. `ISIG` ainda nao gera sinal (o
//! kernel nao tem fila de sinais assincronos): Ctrl-C chega como byte.
//!
//! **Caminho do Codigo:** `src/kernel/pty.rs`
//! **Depende de:** [socket.rs](socket.rs) (endpoints)
//! **E dependencia de:** [syscalls.rs](../compat/linux/syscalls.rs)
//!   (open /dev/ptmx, /dev/pts/N, ioctls) e
//!   [syscall.rs](syscall.rs) (read/write bloqueante).

use spin::Mutex;

pub const MAX_PTYS: usize = 8;

// Flags do termios usados pela disciplina de linha.
const ICRNL: u32 = 0x100;
const ICANON: u32 = 0x2;
const ECHO: u32 = 0x8;
// Indices de c_cc (Linux x86-64).
const VINTR: usize = 0;
const VERASE: usize = 2;
const VKILL: usize = 3;
const VEOF: usize = 4;

/// c_cc padrao do Linux (VINTR=^C, VQUIT=^\, VERASE=^?, VKILL=^U,
/// VEOF=^D, VTIME=0, VMIN=1, VSTART=^Q, VSTOP=^S, ...).
const CC_DEFAULT: [u8; 32] = [
    3, 28, 127, 21, 4, 0, 1, 0, 17, 19, 26, 0, 18, 15, 23, 22, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0,
];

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
    // c_oflag do termios (output processing). Padrao OPOST|ONLCR
    // (0x3): o `\n` que o ash escreve vira `\r\n` no master, e o st
    // (emulador de terminal) volta a coluna 0 — sem isso o cursor
    // desce mas nao volta (bug 2026-12-04).
    oflag: u32,
    // Entrada/canonico/echo (disciplina de linha, 2026-12-14).
    iflag: u32,
    lflag: u32,
    cc: [u8; 32],
    // Buffer da linha canonica (entrega no `\n` / `VEOF`).
    line: [u8; 256],
    line_len: usize,
    // Grupo (pid) em primeiro plano, via TIOCSPGRP (job control).
    fg_pid: usize,
}

impl Pty {
    const fn empty() -> Self {
        Pty {
            used: false,
            master_ep: usize::MAX,
            slave_ep: usize::MAX,
            rows: 24,
            cols: 80,
            oflag: 0x3,  // OPOST|ONLCR
            iflag: 0x500, // BRKINT|ICRNL|IXON
            lflag: 0xA3B, // ISIG|ICANON|ECHO|ECHOE|... (Linux)
            cc: CC_DEFAULT,
            line: [0; 256],
            line_len: 0,
            fg_pid: 0,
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
    // As duas pontas nascem com 1 referencia cada: o pin do pty. O par
    // so morre quando o pty e destruido (pty_destroy_by_master); cada
    // fd aberto segura a referencia dele por cima (DevPtmx/DevPts,
    // dup e fork). Sem o pin, o close do slave no openpty matava o
    // endpoint e o master ficava sem peer (xterm sem entrada).
    let mut ptys = PTYS.lock();
    // Aloca o primeiro slot livre; o numero e o indice do slot.
    for (i, p) in ptys.iter_mut().enumerate() {
        if !p.used {
            *p = Pty::empty();
            p.used = true;
            p.master_ep = master;
            p.slave_ep = slave;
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

/// termios guardado: (iflag, oflag, lflag, cc).
pub fn pty_termios(ep: usize) -> (u32, u32, u32, [u8; 32]) {
    let ptys = PTYS.lock();
    for p in ptys.iter() {
        if p.used && (p.master_ep == ep || p.slave_ep == ep) {
            return (p.iflag, p.oflag, p.lflag, p.cc);
        }
    }
    (0x500, 0x3, 0xA3B, CC_DEFAULT)
}

/// Aplica um TCSETS vindo do user (iflag/oflag/lflag/cc).
pub fn pty_set_termios(ep: usize, iflag: u32, oflag: u32, lflag: u32, cc: &[u8]) {
    let mut ptys = PTYS.lock();
    for p in ptys.iter_mut() {
        if p.used && (p.master_ep == ep || p.slave_ep == ep) {
            p.iflag = iflag;
            p.oflag = oflag;
            p.lflag = lflag;
            let n = core::cmp::min(cc.len(), p.cc.len());
            p.cc[..n].copy_from_slice(&cc[..n]);
            return;
        }
    }
}

/// pid do grupo em primeiro plano (TIOCGPGRP).
pub fn pty_fg_pid(ep: usize) -> usize {
    let ptys = PTYS.lock();
    for p in ptys.iter() {
        if p.used && (p.master_ep == ep || p.slave_ep == ep) {
            return p.fg_pid;
        }
    }
    0
}

/// Define o grupo em primeiro plano (TIOCSPGRP).
pub fn pty_set_fg_pid(ep: usize, pid: usize) {
    let mut ptys = PTYS.lock();
    for p in ptys.iter_mut() {
        if p.used && (p.master_ep == ep || p.slave_ep == ep) {
            p.fg_pid = pid;
            return;
        }
    }
}

/// Escreve tudo no endpoint, cedendo a CPU quando o ring buffer enche
/// (mesmo padrao do do_write).
fn write_all_blocking(ep: usize, data: &[u8]) {
    let mut off = 0usize;
    while off < data.len() {
        let n = crate::socket::write_to(ep, &data[off..]);
        if n > 0 {
            off += n;
            continue;
        }
        if !crate::socket::peer_alive(ep) {
            return;
        }
        unsafe {
            crate::process::scheduler();
        }
    }
}

/// Disciplina de linha na entrada do master (o que o st escreve quando o
/// usuario digita). Devolve os bytes do user consumidos.
pub fn pty_input(master_ep: usize, data: &[u8]) -> usize {
    // CUIDADO: stack de kernel = 8 KB por processo. Nada de buffers de
    // 4 KB aqui (a versao anterior usava 2x4096 e estourava por cima da
    // stack de kernel do vizinho: FRAME-CORRUPT-ALL pid=3 apos cur=4).
    // Processa em blocos de 128 bytes com buffers de 512.
    let mut off = 0usize;
    while off < data.len() {
        let chunk = core::cmp::min(128, data.len() - off);
        let mut to_slave = [0u8; 512];
        let mut tlen = 0usize;
        let mut echo = [0u8; 512];
        let mut elen = 0usize;
        let slave_ep;
        {
            let mut ptys = PTYS.lock();
            let mut idx = None;
            for (i, p) in ptys.iter().enumerate() {
                if p.used && p.master_ep == master_ep {
                    idx = Some(i);
                    break;
                }
            }
            let i = match idx {
                Some(i) => i,
                None => return off,
            };
            slave_ep = ptys[i].slave_ep;
            let canon = ptys[i].lflag & ICANON != 0;
            let echo_on = ptys[i].lflag & ECHO != 0;
            let icrnl = ptys[i].iflag & ICRNL != 0;
            for &b0 in &data[off..off + chunk] {
            let mut b = b0;
            if icrnl && b == b'\r' {
                b = b'\n';
            }
            let p = &mut ptys[i];
            if canon {
                if b == p.cc[VERASE] {
                    if p.line_len > 0 {
                        p.line_len -= 1;
                        if echo_on && elen + 3 <= echo.len() {
                            echo[elen] = 8;
                            echo[elen + 1] = b' ';
                            echo[elen + 2] = 8;
                            elen += 3;
                        }
                    }
                    continue;
                }
                if b == p.cc[VKILL] {
                    while p.line_len > 0 {
                        p.line_len -= 1;
                        if echo_on && elen + 3 <= echo.len() {
                            echo[elen] = 8;
                            echo[elen + 1] = b' ';
                            echo[elen + 2] = 8;
                            elen += 3;
                        }
                    }
                    continue;
                }
                if b == p.cc[VEOF] {
                    // ^D com linha pendente: entrega sem o newline. Com a
                    // linha vazia o Linux devolve EOF (read=0); nao ha
                    // como marcar isso no stream do socket (fica TODO).
                    if p.line_len > 0 {
                        let n = core::cmp::min(p.line_len, to_slave.len() - tlen);
                        to_slave[tlen..tlen + n].copy_from_slice(&p.line[..n]);
                        tlen += n;
                        p.line_len = 0;
                    }
                    continue;
                }
                if b == b'\n' {
                    if p.line_len < p.line.len() {
                        p.line[p.line_len] = b'\n';
                        p.line_len += 1;
                    }
                    let n = core::cmp::min(p.line_len, to_slave.len() - tlen);
                    to_slave[tlen..tlen + n].copy_from_slice(&p.line[..n]);
                    tlen += n;
                    p.line_len = 0;
                    if echo_on && elen + 2 <= echo.len() {
                        echo[elen] = b'\r';
                        echo[elen + 1] = b'\n';
                        elen += 2;
                    }
                    continue;
                }
                if p.line_len < p.line.len() {
                    p.line[p.line_len] = b;
                    p.line_len += 1;
                }
                if echo_on && elen < echo.len() {
                    echo[elen] = b;
                    elen += 1;
                }
            } else {
                // Modo raw: passa direto.
                if tlen < to_slave.len() {
                    to_slave[tlen] = b;
                    tlen += 1;
                }
                if echo_on && elen < echo.len() {
                    echo[elen] = b;
                    elen += 1;
                }
            }
            }
        }
        // Fora do lock: entrega a linha ao shell (master -> slave) e o eco
        // de volta ao st (slave -> master). O eco e best-effort: se o st
        // nao estiver lendo, descarta em vez de travar.
        if tlen > 0 {
            write_all_blocking(master_ep, &to_slave[..tlen]);
        }
        if elen > 0 {
            let _ = crate::socket::write_to(slave_ep, &echo[..elen]);
        }
        off += chunk;
    }
    data.len()
}

/// Libera um pty (quando o master fecha): solta o pin das duas pontas
/// e remove o pty da tabela (novos open de /dev/pts/N falham). Um slave
/// ja aberto (no shell) continua valido pela referencia do fd e ve EOF
/// (peer morto) no read / EPIPE no write.
pub fn pty_destroy_by_master(master_ep: usize) {
    let mut ptys = PTYS.lock();
    for p in ptys.iter_mut() {
        if p.used && p.master_ep == master_ep {
            // O pty segura um pin em cada ponta (ver pty_create); os
            // fds que ainda existirem continuam com a referencia deles.
            crate::socket::destroy(p.master_ep);
            crate::socket::destroy(p.slave_ep);
            *p = Pty::empty();
            return;
        }
    }
}

//! epoll (Linux 213/232/233/291) — Fase 6, servidor X.
//!
//! Subconjunto: level-triggered, só EPOLLIN (leitura) e EPOLLOUT
//! (escrita, sempre pronto p/ sockets). Sem edge-triggered, sem
//! EPOLLONESHOT. Max 8 instâncias, max 16 fds por instância.
//! O `epoll_event` do Linux é PACKED (12 bytes): events u32 @+0,
//! data u64 @+4 (não alinhado — usar read/write_unaligned).
//!
//! Prontidão: mesma lógica do `do_poll` (syscall.rs) — socket
//! (readable/has_pending), /dev/input/event0 (teclado evdev),
//! /dev/input/event1 (mouse evdev), /dev/input/mice (mouse raw),
//! fd 0 (teclado canônico).

use crate::input;
use crate::keyboard;
use crate::mouse;
use crate::process;
use crate::socket;
use crate::syscall::user_range_ok;

fn errno(e: i64) -> usize {
    e as usize
}

pub const EPOLLIN: u32 = 0x001;
pub const EPOLLOUT: u32 = 0x004;
pub const EPOLLERR: u32 = 0x008;
pub const EPOLLHUP: u32 = 0x010;

pub const EPOLL_CTL_ADD: usize = 1;
pub const EPOLL_CTL_DEL: usize = 2;
pub const EPOLL_CTL_MOD: usize = 3;

const MAX_INST: usize = 8;
const MAX_ENTRIES: usize = 16;

#[derive(Clone, Copy)]
struct EpollEntry {
    fd: usize,
    events: u32,
    data: u64,
    used: bool,
}

impl EpollEntry {
    const fn empty() -> Self {
        EpollEntry {
            fd: 0,
            events: 0,
            data: 0,
            used: false,
        }
    }
}

#[derive(Clone, Copy)]
struct EpollInst {
    entries: [EpollEntry; MAX_ENTRIES],
    used: bool,
}

impl EpollInst {
    const fn empty() -> Self {
        EpollInst {
            entries: [EpollEntry::empty(); MAX_ENTRIES],
            used: false,
        }
    }
}

static mut EPOLLS: [EpollInst; MAX_INST] = [EpollInst::empty(); MAX_INST];

/// Prontidão de um fd (mesma lógica do `do_poll`).
fn fd_ready(fd: usize) -> (bool, bool) {
    // (readable, writable)
    let (mut r, mut w) = (false, false);
    match unsafe { process::fd_get(fd) } {
        Some(e) if e.kind as usize == process::FD_SOCKET => {
            r = socket::readable(e.sock as usize) || socket::has_pending(e.sock as usize);
            w = true; // socket sempre aceita escrita (ring com espaço)
        }
        Some(e) if e.kind as usize == process::FD_INPUT_EVENT1 => {
            r = mouse::MOUSE.raw_available();
        }
        Some(e) if e.kind as usize == process::FD_INPUT_EVENT2 => {
            r = input::mouse_available();
        }
        Some(e) if e.kind as usize == process::FD_INPUT_EVENT0 => {
            r = input::kbd_available();
        }
        Some(e) if e.kind as usize == process::FD_NULL => {
            r = true;
            w = true;
        }
        Some(e) if e.kind as usize == process::FD_DIR => {
            r = true;
        }
        Some(_) => {
            // Arquivo initramfs / fb0: leitura sempre pronta.
            r = true;
            w = true;
        }
        None => {
            if fd == 0 {
                r = keyboard::keyboard_available() || crate::tty::injected_available();
            }
        }
    }
    (r, w)
}

/// epoll_create / epoll_create1: aloca uma instância e um fd.
/// Retorna o fd ou -errno.
pub(crate) fn epoll_create() -> usize {
    unsafe {
        for i in 0..MAX_INST {
            if !EPOLLS[i].used {
                EPOLLS[i].used = true;
                EPOLLS[i].entries = [EpollEntry::empty(); MAX_ENTRIES];
                return match process::fd_alloc(process::FD_EPOLL as u8, i as u16) {
                    Some(fd) => fd,
                    None => {
                        EPOLLS[i].used = false;
                        errno(-24) // EMFILE
                    }
                };
            }
        }
    }
    errno(-24) // EMFILE
}

/// Lê um epoll_event do userland (packed, 12 bytes).
fn read_event(ptr: usize) -> Option<(u32, u64)> {
    if !user_range_ok(ptr, 12) {
        return None;
    }
    unsafe {
        let events = (ptr as *const u32).read_unaligned();
        // data está em +4 (packed): o u64 começa no byte 4, não no 8.
        let data = ((ptr + 4) as *const u64).read_unaligned();
        Some((events, data))
    }
}

/// Escreve um epoll_event no userland (packed, 12 bytes).
fn write_event(ptr: usize, events: u32, data: u64) {
    unsafe {
        (ptr as *mut u32).write_unaligned(events);
        ((ptr + 4) as *mut u64).write_unaligned(data);
    }
}

/// epoll_ctl(epfd, op, fd, event): ADD/DEL/MOD.
/// Retorna 0 ou -errno.
pub(crate) fn epoll_ctl(epfd: usize, op: usize, fd: usize, event_ptr: usize) -> usize {
    let inst_idx = match unsafe { process::fd_get(epfd) } {
        Some(e) if e.kind as usize == process::FD_EPOLL => e.sock as usize,
        _ => return errno(-9), // EBADF
    };
    if inst_idx >= MAX_INST {
        return errno(-9);
    }
    unsafe {
        if !EPOLLS[inst_idx].used {
            return errno(-9);
        }
        match op {
            EPOLL_CTL_ADD => {
                let (events, data) = match read_event(event_ptr) {
                    Some(t) => t,
                    None => return errno(-14),
                };
                // Já existe? → EEXIST.
                for e in EPOLLS[inst_idx].entries.iter() {
                    if e.used && e.fd == fd {
                        return errno(-17);
                    }
                }
                for e in EPOLLS[inst_idx].entries.iter_mut() {
                    if !e.used {
                        *e = EpollEntry {
                            fd,
                            events,
                            data,
                            used: true,
                        };
                        return 0;
                    }
                }
                errno(-28) // ENOSPC
            }
            EPOLL_CTL_DEL => {
                for e in EPOLLS[inst_idx].entries.iter_mut() {
                    if e.used && e.fd == fd {
                        *e = EpollEntry::empty();
                        return 0;
                    }
                }
                errno(-2) // ENOENT
            }
            EPOLL_CTL_MOD => {
                let (events, data) = match read_event(event_ptr) {
                    Some(t) => t,
                    None => return errno(-14),
                };
                for e in EPOLLS[inst_idx].entries.iter_mut() {
                    if e.used && e.fd == fd {
                        e.events = events;
                        e.data = data;
                        return 0;
                    }
                }
                errno(-2) // ENOENT
            }
            _ => errno(-22), // EINVAL
        }
    }
}

/// epoll_wait(epfd, events, maxevents, timeout_ms): espera eventos.
/// Retorna o número de eventos preenchidos, ou -errno.
/// timeout_ms: -1 (usize::MAX) = infinito (cap 60000 ms), 0 = não bloqueia.
pub(crate) fn epoll_wait(
    epfd: usize,
    events_ptr: usize,
    maxevents: usize,
    timeout_ms: usize,
) -> usize {
    // maxevents: o teto e o buffer do chamador, nao a tabela de fds
    // registrados (max 16 entradas por instancia — o loop abaixo nunca
    // retorna mais do que isso). O Xfbdev passa MAX_EVENTS=256
    // (os/ospoll.c); o teto antigo de 64 devolvia EINVAL e o
    // WaitForSomething() do X girava em loop imprimindo
    // "poll: Invalid argument" e matando o scheduler de fome
    // (2026-12-04, regressao do desktop). O Linux so rejeita
    // maxevents <= 0; aqui o teto de 1024 mantem `maxevents * 12`
    // longe de overflow e o user_range_ok valida o buffer.
    if maxevents == 0 || maxevents > 1024 {
        return errno(-22);
    }
    if !user_range_ok(events_ptr, maxevents * 12) {
        return errno(-14);
    }
    let inst_idx = match unsafe { process::fd_get(epfd) } {
        Some(e) if e.kind as usize == process::FD_EPOLL => e.sock as usize,
        _ => return errno(-9),
    };
    if inst_idx >= MAX_INST {
        return errno(-9);
    }
    // timeout: int (32-bit) — -1 = infinito. O musl passa -1 como
    // 0xFFFFFFFFFFFFFFFF (sign-extended) ou 0xFFFFFFFF.
    let timeout = if (timeout_ms as u32) == 0xFFFF_FFFF {
        60000
    } else {
        timeout_ms
    };
    let max_iter = if timeout == 0 { 1 } else { timeout / 10 + 1 };
    for _ in 0..max_iter {
        let mut n = 0;
        unsafe {
            if !EPOLLS[inst_idx].used {
                return errno(-9);
            }
            for e in EPOLLS[inst_idx].entries.iter() {
                if !e.used || n >= maxevents {
                    continue;
                }
                let (r, w) = fd_ready(e.fd);
                let mut rev: u32 = 0;
                if r && (e.events & EPOLLIN) != 0 {
                    rev |= EPOLLIN;
                }
                if w && (e.events & EPOLLOUT) != 0 {
                    rev |= EPOLLOUT;
                }
                if rev != 0 {
                    write_event(events_ptr + n * 12, rev, e.data);
                    n += 1;
                }
            }
        }
        if n > 0 {
            return n;
        }
        if timeout == 0 {
            break;
        }
        // Cede a CPU (cooperativo) e tenta de novo.
        unsafe {
            crate::process::scheduler();
        }
    }
    0
}

/// Libera a instância quando o fd epoll é fechado.
pub(crate) fn epoll_destroy(epfd: usize) {
    let inst_idx = match unsafe { process::fd_get(epfd) } {
        Some(e) if e.kind as usize == process::FD_EPOLL => e.sock as usize,
        _ => return,
    };
    if inst_idx < MAX_INST {
        unsafe {
            EPOLLS[inst_idx].used = false;
        }
    }
}

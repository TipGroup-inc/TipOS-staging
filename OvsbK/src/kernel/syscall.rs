// OvsbOS ORRA - Syscalls nativas (Fase 3).
// Porte de syscall.zig do Redondo para Rust puro.
//
// ABI (via int 0x80):
//   rax = numero, rdi/rsi/rdx/r10/r8/r9 = args 1..6
//   retorno em rax (negativo = -errno: -1 generico, -9 EBADF, -14 EFAULT,
//   -38 ENOSYS)
//
// Numeros (binder nativo do Redondo — compat Linux vive em
// src/compat/linux/, ver Reboot.md §8):
//   1 = exit(code)             5 = mmap(...)      9  = bind(fd, path, len)
//   2 = write(fd, buf, count)  6 = ioctl(...)     10 = listen(fd, backlog)
//   3 = read(fd, buf, count)   7 = close(fd)      11 = accept(fd)
//   4 = open(path, flags)      8 = socket(...)    15 = unlink(path)
//                                             17 = yield()
//
// O frame e montado por syscall_entry.asm; ver o layout la (espelhado em Frame).

use crate::keyboard;
use crate::process;
use crate::{serial_write_num, serial_write_str};

pub const SYS_CONNECT: usize = 12;
pub const SYS_POLL: usize = 13;
pub const SYS_MEMFD_CREATE: usize = 14;
pub const SYS_MUNMAP: usize = 16;
pub const SYS_FCNTL: usize = 18;
pub const SYS_BRK: usize = 19;
pub const SYS_WAITPID: usize = 20;
pub const SYS_FORK: usize = 21;
pub const SYS_EXECVE: usize = 22;
pub const SYS_GETPID: usize = 23;
pub const SYS_SOCKETPAIR: usize = 25;
pub const SYS_FTRUNCATE: usize = 26;
pub const SYS_DUP: usize = 27;
pub const SYS_DUP2: usize = 28;
pub const SYS_PIPE: usize = 29;
pub const SYS_LSEEK: usize = 30;
/// meminfo(out [usize; 3]): estado da arena anônima em out =
/// [bump usado, bytes em blocos usados, entradas usadas]. O tipsh
/// mostra com o comando `mem` (gerenciamento de memória, kyun~).
pub const SYS_MEMINFO: usize = 31;
/// sigaction(signum, act, oldact): instala/consulta handler. O struct
/// segue o layout Linux x86-64 (32 bytes): handler@0, flags@8,
/// restorer@16, mascara@24.
pub const SYS_SIGACTION: usize = 32;
/// sigreturn: chamada pelo restorer do handler para voltar ao contexto
/// interrompido (o contexto está na stack do usuário, em RSP).
pub const SYS_SIGRETURN: usize = 33;
/// futex(addr, op, val, timeout_ptr): op 0 = WAIT, 1 = WAKE (a mesma
/// semântica do futex(2) do Linux, mas pela ABI nativa do TipOS).
pub const SYS_FUTEX: usize = 34;
/// set_tls(addr): define a base do segmento FS (TLS) do processo.
pub const SYS_SET_TLS: usize = 35;
/// clockgettime(clockid, timespec*): [seg, nseg] desde o boot.
pub const SYS_CLOCKGETTIME: usize = 36;
/// nanosleep(timespec*): dorme cedendo a CPU até o deadline.
pub const SYS_NANOSLEEP: usize = 37;
/// stat(path, buf): stat mínimo (struct stat do Linux x86-64, 144 B).
pub const SYS_STAT: usize = 38;
pub const SYS_FSTAT: usize = 39;
/// clone(flags, stack, ptid, tls, ctid): cria thread de verdade
/// (espaco de endereco compartilhado) quando CLONE_VM sem CLONE_VFORK.
pub const SYS_CLONE: usize = 40;
/// gettid(): pid da thread chamadora (o getpid devolve o tgid).
pub const SYS_GETTID: usize = 41;

pub const SYS_EXIT: usize = 1;
pub const SYS_WRITE: usize = 2;
pub const SYS_READ: usize = 3;
pub const SYS_OPEN: usize = 4;
pub const SYS_MMAP: usize = 5;
pub const SYS_IOCTL: usize = 6;
pub const SYS_CLOSE: usize = 7;
pub const SYS_SOCKET: usize = 8;
pub const SYS_BIND: usize = 9;
pub const SYS_LISTEN: usize = 10;
pub const SYS_ACCEPT: usize = 11;
pub const SYS_UNLINK: usize = 15;
pub const SYS_YIELD: usize = 17;

// ioctl em /dev/fb0: publica o scanout no host (TRANSFER + FLUSH).
pub const FB_FLUSH: usize = 0x4601;

/// Tamanho do mapa identidade do bootstrap (1 GB, paginas de 2 MB).
pub const IDENTITY_SIZE: usize = 1 << 30;

/// Frame montado por syscall_entry.asm.
// Ordem crescente a partir de rsp, igual aos pushes do stub.
#[repr(C)]
pub struct Frame {
    pub r15: usize,
    pub r14: usize,
    pub r13: usize,
    pub r12: usize,
    pub r11: usize,
    pub r10: usize,
    pub r9: usize,
    pub r8: usize,
    pub rdi: usize,
    pub rsi: usize,
    pub rbp: usize,
    pub rbx: usize,
    pub rdx: usize,
    pub rcx: usize,
    pub rax: usize,
    pub vector: usize,
}

/// set_tls(addr): define a base do FS (TLS) do processo. Antes só dava
/// pela camada Linux (arch_prctl); o HotSpot precisa pela ABI nativa.
fn do_set_tls(addr: usize) -> usize {
    let pcb = unsafe { process::current_pcb_pub() };
    if pcb.is_null() {
        return errno(-9);
    }
    unsafe { (*pcb).fs_base = addr };
    crate::compat::linux::star::set_fs_base(addr);
    0
}

/// clockgettime(clockid, ts): escreve timespec [seg, nseg]. Sem RTC,
/// todos os clocks devolvem o tempo desde o boot (o mesmo do PIT).
fn do_clockgettime(_clockid: usize, ts: usize) -> usize {
    if ts == 0 || !user_range_ok(ts, 16) {
        return errno(-14);
    }
    let ns = crate::drivers::pit::now_ns();
    unsafe {
        let p = ts as *mut usize;
        p.write((ns / 1_000_000_000) as usize);
        p.add(1).write((ns % 1_000_000_000) as usize);
    }
    0
}

/// nanosleep(req): dorme tv_sec/tv_nsec cedendo a CPU até o deadline do
/// PIT. Sem preempção por timer: o scheduler roda a cada yield e os outros
/// processos progridem.
fn do_nanosleep(req: usize) -> usize {
    if req == 0 || !user_range_ok(req, 16) {
        return errno(-14);
    }
    let (sec, nsec) = unsafe { (*(req as *const usize), *(req as *const usize).add(1)) };
    if nsec >= 1_000_000_000 {
        return errno(-22);
    }
    let deadline = crate::drivers::pit::now_ns()
        .saturating_add(sec as u64 * 1_000_000_000 + nsec as u64);
    while crate::drivers::pit::now_ns() < deadline {
        unsafe {
            process::scheduler();
        }
    }
    0
}

/// futex(addr, op, val, timeout): WAIT (op 0) bloqueia enquanto
/// `*addr == val`; WAKE (op 1) acorda até `val` waiters. Igual ao
/// futex(2) do Linux, compartilhado com a camada de compatibilidade.
pub(crate) fn do_futex(addr: usize, op: usize, val: usize, timeout: usize) -> usize {
    match op & 0x7f {
        0 => crate::futex::wait(addr, val as u32, timeout) as usize,
        1 => crate::futex::wake(addr, val),
        _ => errno(-38), // ENOSYS (WAKE_OP/REQUEUE/etc ainda não)
    }
}

/// sigaction(signum, act, oldact): instala ou consulta o handler de um
/// sinal. Struct de 32 bytes no layout Linux x86-64: handler@0,
/// flags@8, restorer@16, mascara@24. Vale para a ABI nativa e para a
/// camada Linux (mesma tabela no PCB).
pub(crate) fn do_sigaction(signum: usize, act: usize, oldact: usize) -> usize {
    if signum == 0 || signum >= 32 {
        return errno(-22); // EINVAL
    }
    if signum == 9 || signum == 19 {
        return errno(-22); // SIGKILL/SIGSTOP nao tem handler
    }
    let pcb = unsafe { process::current_pcb_pub() };
    if pcb.is_null() {
        return errno(-9);
    }
    unsafe {
        if oldact != 0 {
            if !user_range_ok(oldact, 32) {
                return errno(-14);
            }
            let o = oldact as *mut usize;
            o.write((*pcb).sig_handler[signum]);
            o.add(1).write((*pcb).sig_flags[signum] as usize);
            o.add(2).write((*pcb).sig_restorer[signum]);
            o.add(3).write((*pcb).sig_blocked);
        }
        if act != 0 {
            if !user_range_ok(act, 32) {
                return errno(-14);
            }
            let a = act as *const usize;
            (*pcb).sig_handler[signum] = a.read();
            (*pcb).sig_flags[signum] = a.add(1).read() as u32;
            (*pcb).sig_restorer[signum] = a.add(2).read();
        }
    }
    0
}

/// sigreturn (ABI nativa): o restorer do handler chamou int 0x80 com
/// rax=33; o contexto interrompido está na stack do usuário (RSP do
/// frame da syscall). Devolve os GPRs pro frame e o RIP/RSP/RFLAGS pro
/// iretq. Retorna o RAX salvo (o dispatcher grava em f.rax).
pub(crate) fn do_sigreturn(frame: *mut Frame) -> usize {
    let base = frame as *mut usize;
    let rsp = unsafe { *base.add(19) };
    if !user_range_ok(rsp, process::SIG_CTX_WORDS * 8) {
        return errno(-14);
    }
    unsafe {
        let ctx = rsp as *const usize;
        (*frame).r15 = ctx.read();
        (*frame).r14 = ctx.add(1).read();
        (*frame).r13 = ctx.add(2).read();
        (*frame).r12 = ctx.add(3).read();
        (*frame).r11 = ctx.add(4).read();
        (*frame).r10 = ctx.add(5).read();
        (*frame).r9 = ctx.add(6).read();
        (*frame).r8 = ctx.add(7).read();
        (*frame).rdi = ctx.add(8).read();
        (*frame).rsi = ctx.add(9).read();
        (*frame).rbp = ctx.add(10).read();
        (*frame).rbx = ctx.add(11).read();
        (*frame).rdx = ctx.add(12).read();
        (*frame).rcx = ctx.add(13).read();
        (*frame).rax = ctx.add(14).read();
        set_ret_ctx(
            frame,
            [
                ctx.add(15).read(),
                ctx.add(16).read(),
                ctx.add(17).read(),
                ctx.add(18).read(),
                ctx.add(19).read(),
            ],
        );
        let pcb = process::current_pcb_pub();
        if !pcb.is_null() {
            (*pcb).sig_blocked = ctx.add(20).read();
        }
        ctx.add(14).read()
    }
}

/// stat(path, buf): stat mínimo no layout do Linux x86-64. Preenche
/// st_mode (offset 24), st_nlink (20) e st_size (48). Usado pelo
/// osSupport da jimage (tamanho do /lib/modules) e pelo dll_locate_lib.
fn do_stat(path_addr: usize, buf_addr: usize) -> usize {
    if buf_addr == 0 || !user_range_ok(buf_addr, 144) {
        return errno(-14);
    }
    let path = match user_path_str(path_addr) {
        Some(p) => p,
        None => return errno(-14),
    };
    let mut nb = [0u8; 256];
    let n = norm_path(path, &mut nb);
    let norm = match core::str::from_utf8(&nb[..n]) {
        Ok(s) => s,
        Err(_) => return errno(-2),
    };
    let mut size = 0usize;
    let mut found = false;
    for f in crate::initramfs::FILES.iter() {
        if f.path == norm {
            size = f.data.len();
            found = true;
            break;
        }
    }
    // Também aceita diretório conhecido (modo dir, tamanho 0).
    if !found && norm.starts_with('/') && !norm.contains('.') {
        found = true;
    }
    if !found {
        // caminho pode existir só como dispositivo (/dev/...) - tenta abrir.
        let fd = do_open(path_addr, 0);
        if (fd as isize) < 0 {
            return errno(-2);
        }
        unsafe { crate::process::fd_close(fd) };
        found = true;
    }
    unsafe {
        core::ptr::write_bytes(buf_addr as *mut u8, 0, 144);
        let b = buf_addr as *mut u8;
        (b.add(20) as *mut u64).write_unaligned(1); // st_nlink
        (b.add(24) as *mut u32).write_unaligned(0o100644); // st_mode: regular
        (b.add(48) as *mut i64).write_unaligned(size as i64); // st_size
    }
    0
}

/// meminfo(ptr): escreve [bump, used, entries] da arena no buffer do
/// user (3 usize). Só leitura da arena, nenhum efeito colateral.
fn do_meminfo(arg: usize) -> usize {
    if arg == 0 || !crate::syscall::user_range_ok(arg, 3 * core::mem::size_of::<usize>()) {
        return errno(-14); // EFAULT
    }
    let (bump, used, entries) = crate::anon::stats();
    unsafe {
        let out = arg as *mut usize;
        out.write(bump);
        out.add(1).write(used);
        out.add(2).write(entries);
    }
    0
}

/// ENOMEM da arena anônima, com o estado dela no serial: sem isso o
/// "no memory" do userland não diz se a arena encheu por uso real,
/// por tabela de blocos cheia ou por vazamento, kyun~ <3
fn anon_enomem() -> usize {
    let (bump, used, entries) = crate::anon::stats();
    serial_write_str("[anon] ENOMEM bump=");
    serial_write_num(bump);
    serial_write_str(" used=");
    serial_write_num(used);
    serial_write_str(" entries=");
    serial_write_num(entries);
    serial_write_str(" pid=");
    serial_write_num(process::current_pid());
    serial_write_str("\n");
    errno(-12)
}

fn errno(e: isize) -> usize {
    e as usize
}

/// Valida um intervalo de memoria do userland: comeco >= 4096 (endereco
/// nulo/baixo nunca e valido) e fim dentro do mapa identidade de 1 GB,
/// sem overflow. Qualquer falha -> o chamador retorna EFAULT; o kernel
/// NUNCA toca um ponteiro invalido (nunca Page Fault por culpa do userland).
/// DESVIO DO REDONDO: o Redondo so checava `buf < 4096`; aqui tambem se
/// valida o fim do intervalo (`checked_add` + limite de 1 GB).
pub fn user_range_ok(ptr: usize, len: usize) -> bool {
    if ptr < 4096 {
        return false;
    }
    match ptr.checked_add(len) {
        Some(end) => end <= IDENTITY_SIZE,
        None => false,
    }
}

/// Compara uma string C do userland com o esperado, sem ler alem de
/// `MAX_PATH` bytes e sem sair do mapa identidade. Retorna false se nao
/// houver NUL dentro da janela (o Redondo lia sem limite — aqui o limite
/// impede ler alem do mapa).
fn user_cstr_eq(ptr: usize, expected: &[u8]) -> bool {
    const MAX_PATH: usize = 256;
    if !user_range_ok(ptr, MAX_PATH) {
        return false;
    }
    let mut i = 0;
    while i < MAX_PATH {
        let b = unsafe { *(ptr as *const u8).add(i) };
        if b == 0 {
            return i == expected.len();
        }
        if i >= expected.len() || b != expected[i] {
            return false;
        }
        i += 1;
    }
    false
}

/// Le um usize do userland (ex.: elemento de argv). None se invalido.
pub fn user_ptr_read(ptr: usize) -> Option<usize> {
    if !user_range_ok(ptr, 8) {
        return None;
    }
    Some(unsafe { *(ptr as *const usize) })
}

/// Copia uma string C do userland para `buf` (sem o NUL).
/// Retorna o tamanho ou None (ponteiro invalido / sem NUL em 256 bytes).
pub fn user_cstr_copy(ptr: usize, buf: &mut [u8]) -> Option<usize> {
    if ptr < 4096 {
        return None;
    }
    let max = core::cmp::min(buf.len(), 256);
    if !user_range_ok(ptr, max) {
        return None;
    }
    let mut i = 0;
    while i < max {
        let b = unsafe { *(ptr as *const u8).add(i) };
        if b == 0 {
            return Some(i);
        }
        buf[i] = b;
        i += 1;
    }
    None
}

/// Copia uma string C do userland e devolve como &str (buffer estatico).
pub(crate) fn user_path_str(ptr: usize) -> Option<&'static str> {
    static mut BUF: [u8; 256] = [0; 256];
    unsafe {
        let buf = &mut *(&raw mut BUF);
        let len = user_cstr_copy(ptr, buf)?;
        core::str::from_utf8(&BUF[..len]).ok()
    }
}

// RSP do usuario salvo pelo stub `syscall` (syscall_entry.asm).
// Lido pelo tradutor Linux (star::user_ret_ctx) para o fork.
extern "C" {
    static mut saved_user_rsp: usize;
}

pub fn linux_user_rsp() -> usize {
    unsafe { saved_user_rsp }
}

/// Escreve o RSP do usuario salvo pelo stub `syscall` (o escalonador
/// restaura este valor por processo ao trocar — ver process::scheduler).
pub fn set_linux_user_rsp(v: usize) {
    unsafe {
        saved_user_rsp = v;
    }
}

/// Le o contexto de retorno da syscall (frame de interrupcao da CPU,
/// logo acima do Frame): [RIP, CS, RFLAGS, RSP, SS].
fn ret_ctx(frame: *const Frame) -> [usize; 5] {
    let base = frame as *const usize;
    unsafe {
        [
            *base.add(16),
            *base.add(17),
            *base.add(18),
            *base.add(19),
            *base.add(20),
        ]
    }
}

/// Escreve o contexto de retorno (execve: troca o RIP/RSP do user).
fn set_ret_ctx(frame: *mut Frame, ctx: [usize; 5]) {
    let base = frame as *mut usize;
    unsafe {
        *base.add(16) = ctx[0];
        *base.add(17) = ctx[1];
        *base.add(18) = ctx[2];
        *base.add(19) = ctx[3];
        *base.add(20) = ctx[4];
    }
}

pub(crate) fn do_write(fd: usize, buf_addr: usize, count: usize) -> usize {
    // Socket e pty (master/slave): escrevem no ring buffer do peer.
    // O pty reutiliza os endpoints de socket (ver pty.rs).
    if let Some(entry) = unsafe { process::fd_get(fd) } {
        let k = entry.kind as usize;
        if k == process::FD_SOCKET || k == process::FD_PTY_MASTER || k == process::FD_PTY_SLAVE {
            if !user_range_ok(buf_addr, count) {
                return errno(-14);
            }
            let data = unsafe {
                core::slice::from_raw_parts(buf_addr as *const u8, core::cmp::min(count, 4096))
            };
            // Entrada do terminal: o que o st escreve no MASTER (teclas do
            // usuário) passa pela disciplina de linha (echo, modo canônico,
            // erase/kill, ICRNL). Sem isso o termios mentia ICANON|ECHO e
            // ninguém fazia o trabalho — o shell no st ficava "mudo".
            if k == process::FD_PTY_MASTER {
                return crate::pty::pty_input(entry.sock as usize, data);
            }
            // ONLCR (saida do pty slave): o ash escreve "\n" e o st
            // (emulador de terminal) interpreta LF so como "desce
            // uma linha" — sem o "\r" o cursor nao volta a coluna 0
            // e a saida sai deslocada p/ a direita (bug 2026-12-04,
            // print desktop-input-3). Expande "\n" -> "\r\n" em
            // blocos de 512 bytes (buffer de 1024 na stack; 4096
            // estouraria a stack de kernel — ver o fix do do_read).
            // Devolve os bytes do usuario consumidos (data.len()).
            if k == process::FD_PTY_SLAVE
                && crate::pty::pty_onlcr(entry.sock as usize)
            {
                let mut exp: [u8; 1024] = [0; 1024];
                let mut off = 0usize;
                while off < data.len() {
                    let chunk = core::cmp::min(512, data.len() - off);
                    let mut elen = 0usize;
                    let mut i = 0usize;
                    while i < chunk {
                        let b = data[off + i];
                        if b == b'\n' {
                            exp[elen] = b'\r';
                            elen += 1;
                        }
                        exp[elen] = b;
                        elen += 1;
                        i += 1;
                    }
                    let mut woff = 0usize;
                    while woff < elen {
                        let n =
                            crate::socket::write_to(entry.sock as usize, &exp[woff..elen]);
                        if n > 0 {
                            woff += n;
                            continue;
                        }
                        if !crate::socket::peer_alive(entry.sock as usize) {
                            return errno(-32); // EPIPE: peer fechou
                        }
                        unsafe {
                            process::scheduler();
                        }
                    }
                    off += chunk;
                }
                return data.len();
            }
            // Socket/pipe: bloqueia (yield) ate haver espaco no buffer
            // do peer, como o read bloqueia ate haver dado (2026-12-04).
            // Antes retornava 0 sem espaco e o X girava em writev
            // (~2M syscalls/s), matando de fome o init_thread (flush do
            // display) e a sessao (sleep_yield do xstart). Peer morto
            // (sem peer) -> EPIPE, nao 0. Nao retornar -EAGAIN: o X usa
            // sockets bloqueantes e o -EAGAIN corrompia o heap do musl
            // (revertido em 2026-12-04). O kernel nao tem O_NONBLOCK.
            loop {
                let n = crate::socket::write_to(entry.sock as usize, data);
                if n > 0 {
                    return n;
                }
                if !crate::socket::peer_alive(entry.sock as usize) {
                    return errno(-32); // EPIPE: peer fechou
                }
                unsafe {
                    process::scheduler();
                }
            }
        }
        if entry.kind as usize == process::FD_NULL {
            return count; // /dev/null: descarta
        }
        // stdio duplicado (dup2): `sock` = fd original (0/1/2).
        // Escreve no serial se for stdout/stderr; stdin -> EBADF.
        if entry.kind as usize == process::FD_STD {
            if entry.sock as usize == 1 || entry.sock as usize == 2 {
                // Cai no caminho do serial abaixo (fd 1/2).
                // (Nao retorna aqui: o codigo do serial usa `fd`.)
            } else {
                return errno(-9); // stdin nao e gravavel
            }
        }
        if entry.kind as usize == process::FD_TTY {
            return count; // /dev/tty0: descarta (o X escreve pouco)
        }
        if entry.kind as usize == process::FD_DIR {
            return errno(-21); // EISDIR
        }
        if entry.kind as usize == process::FD_TMP {
            // Arquivo gravavel do tmpfs (/tmp/): escreve no offset do fd.
            if !user_range_ok(buf_addr, count) {
                return errno(-14);
            }
            let idx = entry.sock as usize;
            let off = entry.off as usize;
            let n = crate::tmpfs::tmp_write(idx, off, buf_addr as *const u8, core::cmp::min(count, 4096));
            unsafe {
                let pcb = process::current_pcb_pub();
                if !pcb.is_null() {
                    (*pcb).fds[fd].off = (off + n) as u32;
                }
            }
            return n;
        }
    }
    // stdout (fd 1) e stderr (fd 2) vao para o serial: o BusyBox
    // escreve o usage (bare `busybox`) no fd 2, e sem isso ele
    // sai 0 sem imprimir nada. Um fd duplicado de stdout/stderr
    // (FD_STD, sock 1/2) tambem vai p/ o serial (dup2 p/ fd alto).
    let is_std_out = fd == 1 || fd == 2;
    let is_dup_std_out = match unsafe { process::fd_get(fd) } {
        Some(e) => {
            e.kind as usize == process::FD_STD
                && (e.sock as usize == 1 || e.sock as usize == 2)
        }
        None => false,
    };
    if !is_std_out && !is_dup_std_out {
        return errno(-9); // so stdout/stderr (serial) por ora
    }
    if count == 0 {
        return 0;
    }
    let n = if count > 4096 { 4096 } else { count };
    if !user_range_ok(buf_addr, n) {
        return errno(-14); // EFAULT: evita Page Fault
    }
    let buf = buf_addr as *const u8;
    let mut i = 0;
    while i < n {
        let b = unsafe { *buf.add(i) };
        crate::serial_putchar(b);
        // TTY: rastreia o cursor e detecta o DSR `ESC[6n` na saída
        // (o ash espera a resposta `ESC[{row};{col}R` na entrada).
        crate::tty::on_output_byte(b);
        i += 1;
    }
    n
}

// stdin (fd 0): le do driver de teclado PS/2. Bloqueia (yield) ate
// haver pelo menos 1 byte — o shell espera na prompt.
pub(crate) fn do_read(fd: usize, buf_addr: usize, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let max = if count > 4096 { 4096 } else { count };
    if !user_range_ok(buf_addr, max) {
        return errno(-14);
    }
    let buf = buf_addr as *mut u8;
    // Arquivos do initramfs: le do offset do fd (sem bloquear).
    if let Some(entry) = unsafe { process::fd_get(fd) } {
        match entry.kind as usize {
            k if k == process::FD_TMP => {
                // Arquivo gravavel do tmpfs (/tmp/): le do offset do fd.
                let idx = entry.sock as usize;
                let off = entry.off as usize;
                let n = crate::tmpfs::tmp_read(idx, off, buf, max);
                unsafe {
                    let pcb = process::current_pcb_pub();
                    if !pcb.is_null() {
                        (*pcb).fds[fd].off = (off + n) as u32;
                    }
                }
                return n;
            }
            k if k == process::FD_FILE => {
                let idx = entry.sock as usize;
                if idx >= crate::initramfs::FILES.len() {
                    return errno(-9);
                }
                let data = crate::initramfs::FILES[idx].data;
                let off = entry.off as usize;
                if off >= data.len() {
                    return 0;
                }
                let n = core::cmp::min(max, data.len() - off);
                unsafe {
                    core::ptr::copy_nonoverlapping(data.as_ptr().add(off), buf, n);
                }
                unsafe {
                    let pcb = process::current_pcb_pub();
                    if !pcb.is_null() {
                        (*pcb).fds[fd].off = (off + n) as u32;
                    }
                }
                return n;
            }
            k if k == process::FD_SYS => {
                // /sys minimo (Fase 7): conteudo estatico da tabela.
                let data = crate::compat::linux::syscalls::sys_content(entry.sock as u8);
                let off = entry.off as usize;
                if off >= data.len() {
                    return 0;
                }
                let n = core::cmp::min(max, data.len() - off);
                unsafe {
                    core::ptr::copy_nonoverlapping(data.as_ptr().add(off), buf, n);
                }
                unsafe {
                    let pcb = process::current_pcb_pub();
                    if !pcb.is_null() {
                        (*pcb).fds[fd].off = (off + n) as u32;
                    }
                }
                return n;
            }
            k if k == process::FD_INPUT_EVENT1 => {
                // /dev/input/mice: bytes crus do mouse (nao bloqueia).
                let mut i = 0;
                while i < max {
                    match crate::mouse::MOUSE.read_raw() {
                        Some(b) => {
                            unsafe { *buf.add(i) = b; }
                            i += 1;
                        }
                        None => break,
                    }
                }
                return i;
            }
            k if k == process::FD_INPUT_EVENT2 => {
                // /dev/input/event1 (mouse evdev): struct input_event
                // (24 bytes) — so eventos inteiros, nunca parcial.
                // Fila vazia = EAGAIN (fd non-blocking) ou cede a CPU:
                // devolver 0 faz o X achar que o device fechou e parar
                // de ler.
                if max < 24 {
                    return errno(-22);
                }
                let nonblock = entry.spare & process::FD_NONBLOCK != 0;
                loop {
                    let mut i = 0;
                    while i + 24 <= max {
                        match crate::input::pop_mouse() {
                            Some(ev) => {
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        &ev as *const crate::input::InputEvent as *const u8,
                                        buf.add(i),
                                        24,
                                    );
                                }
                                i += 24;
                            }
                            None => break,
                        }
                    }
                    if i > 0 {
                        return i;
                    }
                    if nonblock {
                        return errno(-11); // EAGAIN
                    }
                    unsafe {
                        process::scheduler();
                    }
                }
            }
            k if k == process::FD_INPUT_EVENT0 => {
                // /dev/input/event0 (teclado evdev): struct input_event
                // (24 bytes) — EV_KEY + EV_SYN; so eventos inteiros.
                // Antes devolvia scancodes crus de 1 byte e o KDrive
                // lia 24 scancodes como 1 evento (lixo) — 2026-12-04.
                //
                // Fila vazia NÃO é EOF: devolver 0 fazia o X concluir
                // que o teclado fechou e parar de encaminhar teclas
                // (só a primeira tecla digitada chegava no st). Com
                // O_NONBLOCK devolve EAGAIN; sem, cede a CPU e espera.
                if max < 24 {
                    return errno(-22);
                }
                let nonblock = entry.spare & process::FD_NONBLOCK != 0;
                loop {
                    let mut i = 0;
                    while i + 24 <= max {
                        match crate::input::pop_kbd() {
                            Some(ev) => {
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        &ev as *const crate::input::InputEvent as *const u8,
                                        buf.add(i),
                                        24,
                                    );
                                }
                                i += 24;
                            }
                            None => break,
                        }
                    }
                    if i > 0 {
                        return i;
                    }
                    if nonblock {
                        return errno(-11); // EAGAIN
                    }
                    unsafe {
                        process::scheduler();
                    }
                }
            }
            k if k == process::FD_SOCKET
                || k == process::FD_PTY_MASTER
                || k == process::FD_PTY_SLAVE =>
            {
                // Socket e pty: bloqueiam (yield) ate haver dado ou o
                // peer fechar — EXCETO se o fd esta em O_NONBLOCK
                // (fcntl F_SETFL / ioctl FIONBIO): ai sem dado retorna
                // -EAGAIN na hora. Sem isso o servidor X (que poe os
                // sockets dos clientes em non-blocking) travava no
                // recvmsg de um cliente ocioso e nunca aceitava o
                // proximo (st) — 2026-12-04.
                let nonblock = entry.spare & process::FD_NONBLOCK != 0;
                loop {
                    // Le direto p/ o buffer do usuario (validado na
                    // entrada do do_read): o `tmp = [0u8; 4096]` antigo
                    // estourava a stack de kernel de 8 KB (ver
                    // socket::read_from_raw).
                    let n = crate::socket::read_from_raw(entry.sock as usize, buf, max);
                    if n > 0 {
                        return n;
                    }
                    if !crate::socket::peer_alive(entry.sock as usize) {
                        return 0;
                    }
                    if nonblock {
                        return errno(-11); // EAGAIN
                    }
                    unsafe {
                        process::scheduler();
                    }
                }
            }
            k if k == process::FD_NULL => return 0,
            k if k == process::FD_DIR => return errno(-21), // EISDIR
            k if k == process::FD_DRI => return errno(-11), // EAGAIN: sem eventos
            k if k == process::FD_STD => {
                // stdio duplicado (dup2): sock = fd original.
                // stdin (0) le do teclado; stdout/stderr -> EBADF.
                if entry.sock as usize == 0 {
                    // Cai no caminho do teclado abaixo (fd 0).
                } else {
                    return errno(-9);
                }
            }
            _ => {}
        }
    }
    if fd != 0 {
        // fd duplicado de stdin (FD_STD, sock 0): tambem le do
        // teclado — o check `fd != 0` acima nao pode barrar o dup.
        let is_dup_stdin = match unsafe { process::fd_get(fd) } {
            Some(e) => {
                e.kind as usize == process::FD_STD && e.sock as usize == 0
            }
            None => false,
        };
        if !is_dup_stdin {
            return errno(-9);
        }
    }
    // Respostas injetadas (ex.: DSR `ESC[{row};{col}R`) vão primeiro,
    // sem esperar o teclado.
    let mut i = 0;
    while i < max {
        match crate::tty::pop_injected() {
            Some(b) => {
                unsafe {
                    *buf.add(i) = b;
                }
                i += 1;
            }
            None => break,
        }
    }
    if i > 0 {
        return i;
    }
    // TTY raw (ICANON limpo, via TCSETS): o ash faz o próprio line
    // editing e precisa dos bytes imediatamente, sem esperar `\n`.
    // Retorna o que houver (até `max`), cedendo a CPU se não houver
    // nada. ECHO (se setado) ecoa o byte no serial.
    if !crate::tty::is_canonical() {
        loop {
            // 1. Drena injetados (respostas ao DSR) primeiro.
            while i < max {
                match crate::tty::pop_injected() {
                    Some(b) => {
                        unsafe {
                            *buf.add(i) = b;
                        }
                        i += 1;
                    }
                    None => break,
                }
            }
            if i > 0 {
                return i;
            }
            // 2. Teclado.
            keyboard::keyboard_poll();
            match keyboard::keyboard_pop() {
                Some(ch) => {
                    if crate::tty::is_echo() {
                        crate::serial_putchar(ch);
                    }
                    unsafe {
                        *buf.add(i) = ch;
                    }
                    i += 1;
                    // Drena o resto que já está no buffer, sem
                    // bloquear por mais.
                    while i < max {
                        match keyboard::keyboard_pop() {
                            Some(c2) => {
                                if crate::tty::is_echo() {
                                    crate::serial_putchar(c2);
                                }
                                unsafe {
                                    *buf.add(i) = c2;
                                }
                                i += 1;
                            }
                            None => break,
                        }
                    }
                    return i;
                }
                None => unsafe {
                    process::scheduler();
                },
            }
        }
    }
    // TTY canonico (linha): acumula ate `\n` (incluido) ou `max` bytes,
    // cedendo a CPU enquanto espera. E o que o shell e o `sh` do
    // BusyBox esperam de um read(0): uma linha por chamada. Backspace
    // (0x08/0x7F) apaga o ultimo caractere da linha.
    let mut i = 0;
    loop {
        keyboard::keyboard_poll();
        match keyboard::keyboard_pop() {
            Some(ch) => {
                if ch == b'\n' || ch == b'\r' {
                    unsafe {
                        *buf.add(i) = b'\n';
                    }
                    return i + 1;
                }
                if ch == 0x08 || ch == 0x7F {
                    if i > 0 {
                        i -= 1;
                    }
                    continue;
                }
                if i < max {
                    unsafe {
                        *buf.add(i) = ch;
                    }
                    i += 1;
                    if i >= max {
                        return i;
                    }
                }
            }
            None => unsafe {
                process::scheduler();
            }, // sem tecla: cede a CPU e tenta de novo
        }
    }
}

/// Normaliza um caminho absoluto (colapsa "//", ".", "..") em `out`.
/// Retorna o tamanho. Usado pelo open/stat nativos: o HotSpot abre
/// "//lib/modules" (java.home="/" + caminho).
fn norm_path(path: &str, out: &mut [u8; 256]) -> usize {
    out[0] = b'/';
    let mut n = 1usize;
    let mut ends = [0usize; 32]; // fim de cada componente já escrito
    let mut k = 0usize;
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if k > 0 {
                k -= 1;
                n = ends[k]; // volta pro fim do componente anterior
            }
            continue;
        }
        if n > 1 {
            out[n] = b'/';
            n += 1;
        }
        let take = core::cmp::min(part.len(), 255 - n);
        out[n..n + take].copy_from_slice(&part.as_bytes()[..take]);
        n += take;
        if k < ends.len() {
            ends[k] = n;
            k += 1;
        }
    }
    n
}

pub(crate) fn do_open(path_addr: usize, flags: usize) -> usize {
    if path_addr < 4096 {
        return errno(-14);
    }
    if user_cstr_eq(path_addr, b"/dev/fb0") {
        match unsafe { process::fd_alloc(process::FD_FB0 as u8, 0) } {
            Some(fd) => return fd,
            None => return errno(-24), // EMFILE
        }
    }
    if user_cstr_eq(path_addr, b"/dev/input/mice") {
        match unsafe { process::fd_alloc(process::FD_INPUT_EVENT1 as u8, 0) } {
            Some(fd) => return fd,
            None => return errno(-24),
        }
    }
    if user_cstr_eq(path_addr, b"/dev/input/event0") {
        match unsafe { process::fd_alloc(process::FD_INPUT_EVENT0 as u8, 0) } {
            Some(fd) => return fd,
            None => return errno(-24),
        }
    }
    if user_cstr_eq(path_addr, b"/dev/input/event1") {
        match unsafe { process::fd_alloc(process::FD_INPUT_EVENT2 as u8, 0) } {
            Some(fd) => return fd,
            None => return errno(-24),
        }
    }
    if user_cstr_eq(path_addr, b"/dev/null") {
        match unsafe { process::fd_alloc(process::FD_NULL as u8, 0) } {
            Some(fd) => return fd,
            None => return errno(-24),
        }
    }
    // Com flags (ex.: O_CREAT|O_WRONLY do ~/.tipshrc) usa o VFS completo,
    // que tem o overlay gravavel da home. Sem flags segue o caminho
    // rapido do initramfs.
    if flags != 0 {
        return crate::compat::linux::syscalls::do_openat(
            crate::compat::linux::syscalls::AT_FDCWD, path_addr, flags) as usize;
    }
    // Arquivos do initramfs (/bin/shell, /bin/hello, ...).
    if let Some(path) = user_path_str(path_addr) {
        // Normaliza: o HotSpot abre "//lib/modules" (java.home="/" + path)
        // e comparações exatas não toleram barras duplicadas, baka~ >_<
        let mut nb = [0u8; 256];
        let nn = norm_path(path, &mut nb);
        let norm = core::str::from_utf8(&nb[..nn]).unwrap_or(path);
        // A home tem overlay gravavel: o reopen do ~/.tipshrc (sem flags)
        // precisa passar pelo VFS completo também.
        if norm.starts_with("/home/user/") {
            return crate::compat::linux::syscalls::do_openat(
                crate::compat::linux::syscalls::AT_FDCWD, path_addr, flags) as usize;
        }
        for (i, f) in crate::initramfs::FILES.iter().enumerate() {
            if f.path == norm {
                match unsafe { process::fd_alloc(process::FD_FILE as u8, i as u16) } {
                    Some(fd) => return fd,
                    None => return errno(-24),
                }
            }
        }
    }
    errno(-2) // ENOENT
}

/// PROT_WRITE do mmap(2) (PROT_READ=1, PROT_WRITE=2, PROT_EXEC=4).
const PROT_WRITE: usize = 2;

pub(crate) fn do_mmap(
    _addr: usize,
    len: usize,
    prot: usize,
    flags: usize,
    fd: usize,
    off: usize,
) -> usize {
    // mmap anonimo (fd = -1): arena anonima.
    if fd == usize::MAX {
        if len == 0 {
            return errno(-22); // EINVAL (o Linux rejeita len 0)
        }
        let base = crate::anon::alloc(len);
        if base == 0 {
            return anon_enomem(); // ENOMEM — NUNCA devolver 0 como
            // "sucesso": o musl trataria 0 como mapeamento valido e
            // usaria o endereco 0 (fisico 0 / dado do kernel) como
            // memoria do processo (bug real 2026-12-04: arena exausta
            // -> mmap 0x8b000 do X devolveu 0 -> enframe/hlt).
        }
        unsafe { process::mem_track(process::current_pcb_pub(), base) };
        return base;
    }
    match unsafe { process::fd_get(fd) } {
        Some(entry) if entry.kind as usize == process::FD_FB0 => {
            crate::drivers::vesa::mmap(off, len)
        }
        Some(entry) if entry.kind as usize == process::FD_DRI => {
            // Fase 7: o offset veio do VIRTGPU_MAP e codifica
            // (slot do arquivo, handle GEM); devolve a base do BO.
            crate::drm::mmap_lookup(off, len)
        }
        Some(entry) if entry.kind as usize == process::FD_MEMPOOL => {
            // memfd: garante o tamanho e devolve a base (+ offset).
            match crate::anon::memfd_ensure(entry.sock as usize, len + off) {
                Some(base) => base + off,
                None => errno(-12), // ENOMEM (nunca 0; ver acima)
            }
        }
        Some(entry) if entry.kind as usize == process::FD_FILE => {
            // Arquivo: copia para a arena e devolve o endereco.
            // Aloca o `len` INTEIRO pedido (nao so o conteudo do
            // arquivo) e zera o resto: o mmap(2) garante que a regiao
            // mapeada tem `len` bytes (o que passa do fim do arquivo
            // e zero). Antes alocava so `n` e quem lia [n, len) lia
            // a memoria vizinha (heap de outro processo) — o
            // freetype lia lixo como dado de fonte e corrompia o heap
            // do Xfbdev (enframe/hlt ao criar a janela do st,
            // 2026-12-04).
            let idx = entry.sock as usize;
            if idx >= crate::initramfs::FILES.len() {
                return errno(-9);
            }
            let data = crate::initramfs::FILES[idx].data;
            // Leitura pura (sem PROT_WRITE): devolve o proprio endereco
            // do initramfs, que ja esta em RAM identity-mapped. Antes
            // todo mmap de fonte/config copiava o arquivo inteiro pra
            // arena e ocupava uma entrada da tabela: o X mapeando
            // dezenas de fontes enchia as 256 entradas e estourava a
            // arena de 48 MB (medido 2026-12-12: bump=48 MB, 256/256
            // entradas no boot do desktop). Zero-copy resolve os dois,
            // kyun~ <3
            if prot & PROT_WRITE == 0 && off < data.len() {
                return data.as_ptr() as usize + off;
            }
            // off alem do EOF: mapeamento zerado de `len` bytes (o
            // Linux permite; acessar alem do EOF daria SIGBUS — aqui
            // devolve zeros). Antes retornava 0 ("sucesso" no
            // endereco 0); e o `data.len() - off` abaixo daria
            // underflow sem este guarda.
            let n = if off >= data.len() {
                0
            } else {
                core::cmp::min(len, data.len() - off)
            };
            let base = crate::anon::alloc(len);
            if base == 0 {
                return anon_enomem(); // ENOMEM (nunca 0; ver acima)
            }
            unsafe {
                core::ptr::copy_nonoverlapping(data.as_ptr().add(off), base as *mut u8, n);
                if len > n {
                    core::ptr::write_bytes((base as *mut u8).add(n), 0, len - n);
                }
                process::mem_track(process::current_pcb_pub(), base);
            }
            let _ = flags;
            base
        }
        _ => errno(-9),
    }
}

/// munmap(addr, len): libera um bloco da arena anonima (fb/memfd: no-op).
pub(crate) fn do_munmap(addr: usize, len: usize) -> usize {
    // Só solta o bloco se o munmap cobre ele inteiro (ver
    // anon::free_range). Bloco cuja faixa começa em `addr` mas é maior
    // que `len`: munmap parcial, ignorado.
    if crate::anon::index_of(addr).is_some() && !crate::anon::block_covered(addr, len) {
        return 0;
    }
    // Solta o bit do PCB ANTES do free: o bloco pode ser reusado por outro
    // processo logo depois, e o exit não pode soltar de novo (ver
    // process::mem_untrack).
    unsafe { process::mem_untrack(process::current_pcb_pub(), addr) };
    let _ = crate::anon::free_range(addr, len);
    0 // fb, memfd e arquivos: sem liberacao (documentado)
}

/// brk(addr): 0 = consulta; senao, ajusta o fim do heap do processo.
/// O heap do processo vive na arena anonima (max 16 MB por processo).
/// (Era 1 MB: o Xfbdev estourava o heap no InitFonts e o malloc do
/// musl abortava com a_crash (EXC vec=13 rip=0x6a7ac3, deterministico,
/// apos os warnings _FontTransOpen). 16 MB cabem na regiao livre
/// abaixo dos stacks (0x04000000) e dentro de um slot ET_DYN de 32 MB
/// p/ os programas atuais — verificado em 2026-12-04.)
/// Tamanho maximo do heap (brk) por processo, reservado de uma vez na
/// primeira chamada (ver do_brk). 4 MB: o Xfbdev estourava 1 MB no
/// InitFonts; 4 MB cabem ~6 heaps na arena anonima de 32 MB junto com
/// os mmaps (a arena e compartilhada — se anon::alloc falhar, o brk
/// retorna ENOMEM e o musl usa mmap p/ blocos grandes).
/// Teto do heap (brk) por processo. 4 MB: o do_brk reserva o teto
/// INTEIRO de uma vez na arena anon, e o heap do X precisa de mais
/// de 2 MB (com 2 MB o st morria com BadAlloc no CreatePixmap).
/// A arena anon tem 36 MB (0x04400000-0x06800000) e 7 processos
/// concorrentes no desktop reservam 28 MB — cabe com o pixmap do
/// wallpaper (4 MB) + mmaps de fontes. (Ver anon.rs.)
const BRK_MAX: usize = 4 * 1024 * 1024;

pub(crate) fn do_brk(addr: usize) -> usize {
    unsafe {
        let mut pcb = process::current_pcb_pub();
        if pcb.is_null() {
            return errno(-9);
        }
        // Threads compartilham o heap do grupo: o brk vive no PCB do
        // lider (tgid). Sem isso, thread e pai estendiam o brk cada um
        // no seu PCB e as alocacoes se sobrepunham (o espaco de
        // endereco e unico — um so pml4).
        if (*pcb).tgid != (*pcb).pid {
            let leader = process::find_pid((*pcb).tgid);
            if !leader.is_null() {
                pcb = leader;
            }
        }
        if addr == 0 {
            return (*pcb).brk_end;
        }
        if (*pcb).brk_base == 0 {
            // Primeira chamada: reserva a regiao INTEIRA do heap
            // (BRK_MAX) de uma vez. Antes era so 4096 bytes e o heap
            // podia crescer ate 16 MB, INVADINDO a regiao do proximo
            // processo (brk_base a 4096 bytes) ou um mmap — o malloc
            // do Xfbdev corrompia e o `enframe` abortava com `hlt`
            // (EXC vec=13, 2026-12-04, ao criar a janela do st).
            // Reservar tudo upfront impede qualquer overlap: o bump
            // allocator nunca entrega essa faixa a outro uso.
            //
            // alloc_uninit: a região é zerada sob demanda, só a faixa
            // que o processo expõe (abaixo). Antes zerava os 4 MB
            // inteiros no primeiro brk, mesmo que o malloc usasse 200 KB.
            let base = crate::anon::alloc_uninit(BRK_MAX);
            if base == 0 {
                return anon_enomem(); // ENOMEM
            }
            (*pcb).brk_base = base;
            (*pcb).brk_end = base;
            // Registra o bloco no PCB (o exit/execve devolve via bitset).
            process::mem_track(pcb, base);
        }
        // Processos de ELF alto (>= 0x20000000: JVM, st, fvwm...) têm
        // região própria de centenas de MB abaixo do próximo ELF fixo;
        // os baixos (tipsh, X) ficam no teto pequeno pra não invadir as
        // arenas vizinhas, baka~ >_<
        // 192 MB: a JVM (fastdebug) estourava os 64 MB antigos; o
        // espaço entre o ELF alto e o próximo slot fixo (0x36000000)
        // comporta. Processos baixos seguem no teto pequeno.
        let cap = if (*pcb).brk_base >= 0x2000_0000 {
            192 * 1024 * 1024
        } else {
            BRK_MAX
        };
        if addr < (*pcb).brk_base || addr > (*pcb).brk_base + cap {
            return errno(-12);
        }
        // O heap é compartilhado entre fork siblings (mesmo brk_base):
        // usa o maior brk_end do grupo e propaga o novo. Sem isso o
        // filho do fork (thread do HotSpot) zerava dados vivos do pai.
        let effective_end = process::brk_sync(pcb, addr);
        // O Linux garante heap zerado: zera só o trecho recém-exposto
        // [brk_end efetivo, addr novo). Poupa CPU e touch dos 4 MB.
        // Se o brk passou do limite de RAM (processo com imagem alta),
        // mapeia as páginas dinamicamente antes de escrever.
        if addr > effective_end {
            // Antes de mapear por cima: [effective_end, addr) nao pode
            // invadir o brk/stack de outro processo (o espaco de endereco
            // e unico; um overlap corrompe o heap alheio - classe do bug
            // do OopMap zerado).
            if let Some(other) = unsafe { process::brk_conflict(pcb, effective_end, addr) } {
                crate::serial_write_str("BRK-OVERLAP pid=");
                crate::serial_write_num((*pcb).pid);
                crate::serial_write_str(" com pid=");
                crate::serial_write_num(other);
                crate::serial_write_str("\n");
                return errno(-12);
            }
            if !crate::paging::ensure_dynamic_range(effective_end, addr - effective_end) {
                return errno(-12);
            }
            unsafe {
                core::ptr::write_bytes(
                    effective_end as *mut u8,
                    0,
                    addr - effective_end,
                );
            }
        }
        (*pcb).brk_end = addr;
        addr
    }
}

pub(crate) fn do_close(fd: usize) -> usize {
    // POSIX: 0/1/2 são fecháveis como qualquer fd. O xterm faz
    // `for (i=0;i<=2;i++){ close(i); dup(ttyfd); }` para pôr o pty no
    // stdio do filho; com o close bloqueado os dup caíam em fds altos e
    // o shell rodava no console em vez da janela.
    // NOTA: o destroy do endpoint de socket e feito pelo fd_close()
    // abaixo (ponto unico). Destruir aqui E no fd_close() decrementava
    // o refcount DUAS vezes por close: o primeiro close() de um pipe
    // apos o fork ja destruia o endpoint e desvinculava o peer — o
    // popen() lia EOF imediato e o write do filho retornava 0 (bug
    // real, 2026-12-04: `pipetest` mostrou read=0 e write=0).
    if let Some(entry) = unsafe { process::fd_get(fd) } {
        if entry.kind as usize == process::FD_EPOLL {
            crate::epoll::epoll_destroy(fd);
        }
    }
    unsafe {
        process::fd_close(fd);
    }
    0
}

// ioctl(fd, cmd, arg): em /dev/fb0, FB_FLUSH publica o scanout
// (virtio-gpu: TRANSFER+FLUSH; VBE: no-op, a memoria ja e o scanout)
// e FB_INFO escreve um FbInfo (ver vesa.rs) no ponteiro do userland.
pub(crate) fn do_ioctl(fd: usize, cmd: usize, arg: usize) -> usize {
    // Como no do_ioctl_linux: o request e 32 bits; mascara p/ nao
    // depender de como o userland estende p/ 64 bits.
    let cmd = cmd as u32 as usize;
    // FIONBIO: O_NONBLOCK em qualquer fd (paridade com o caminho Linux).
    if cmd == 0x5421 {
        if arg == 0 || !user_range_ok(arg, 4) {
            return errno(-14);
        }
        let on = unsafe { *(arg as *const u32) } != 0;
        unsafe {
            process::fd_set_nonblock(fd, on);
        }
        return 0;
    }
    match unsafe { process::fd_get(fd) } {
        Some(entry) if entry.kind as usize == process::FD_FB0 => {
            if cmd == FB_FLUSH {
                if crate::drivers::vesa::flush() == 0 {
                    0
                } else {
                    errno(-5) // EIO
                }
            } else if cmd == crate::drivers::vesa::FB_INFO {
                if !user_range_ok(arg, core::mem::size_of::<crate::drivers::vesa::FbInfo>()) {
                    return errno(-14);
                }
                let info = crate::drivers::vesa::info();
                unsafe {
                    core::ptr::write(arg as *mut crate::drivers::vesa::FbInfo, info);
                }
                0
            } else {
                errno(-38)
            }
        }
        Some(_) if fd <= 2 => {
            // stdin/stdout/stderr (fd 0..2) nao tem entrada real na
            // tabela (FD_FIRST = 3; o fd_get sempre devolve Some p/
            // fd < 128, entao o braco None abaixo e inalcancavel p/
            // eles): ioctls de TTY (TCGETS/TCSETS/TIOCGWINSZ/...) vao
            // p/ o ioctl_tty do compat Linux — o mesmo que o
            // do_ioctl_linux faz no final. E o que poe o stdin do
            // shell em modo raw (o ash faz o mesmo pelo caminho
            // Linux); sem isso o shell nao consegue ecoar o que e
            // digitado ao digitar (bug 2026-12-05: o usuario digitava
            // e nada aparecia ate o Enter — o read canonico nao ecoa
            // no framebuffer, e o backspace era engolido pela edicao
            // canonica do kernel). (A primeira versao deste fix
            // colocou o roteamento no braco None — codigo morto.)
            crate::compat::linux::syscalls::ioctl_tty(fd, cmd, arg) as usize
        }
        Some(_) => errno(-25), // ENOTTY
        None => errno(-9),
    }
}

pub(crate) fn do_socket() -> usize {
    match crate::socket::create() {
        Some(ep) => match unsafe { process::fd_alloc(process::FD_SOCKET as u8, ep as u16) } {
            Some(fd) => fd,
            None => {
                crate::socket::destroy(ep);
                errno(-24)
            }
        },
        None => errno(-24),
    }
}

fn fd_socket_ep(fd: usize) -> Option<usize> {
    match unsafe { process::fd_get(fd) } {
        Some(e) if e.kind as usize == process::FD_SOCKET => Some(e.sock as usize),
        _ => None,
    }
}

pub(crate) fn do_bind(fd: usize, path_addr: usize, len: usize) -> usize {
    let ep = match fd_socket_ep(fd) {
        Some(e) => e,
        None => return errno(-9),
    };
    if len == 0 || len > 64 || !user_range_ok(path_addr, len) {
        return errno(-14);
    }
    let path = unsafe { core::slice::from_raw_parts(path_addr as *const u8, len) };
    if crate::socket::bind(ep, path) {
        0
    } else {
        errno(-98) // EADDRINUSE
    }
}

pub(crate) fn do_listen(fd: usize, _backlog: usize) -> usize {
    match fd_socket_ep(fd) {
        Some(ep) if crate::socket::listen(ep) => 0,
        _ => errno(-9),
    }
}

pub(crate) fn do_accept(fd: usize) -> usize {
    let ep = match fd_socket_ep(fd) {
        Some(e) => e,
        None => return errno(-9),
    };
    loop {
        if let Some(server_ep) = crate::socket::accept(ep) {
            match unsafe { process::fd_alloc(process::FD_SOCKET as u8, server_ep as u16) } {
                Some(new_fd) => return new_fd,
                None => {
                    crate::socket::destroy(server_ep);
                    return errno(-24);
                }
            }
        }
        unsafe {
            process::scheduler();
        }
    }
}

pub(crate) fn do_connect(fd: usize, path_addr: usize, len: usize) -> usize {
    let ep = match fd_socket_ep(fd) {
        Some(e) => e,
        None => return errno(-9),
    };
    if len == 0 || len > 64 || !user_range_ok(path_addr, len) {
        return errno(-14);
    }
    let path = unsafe { core::slice::from_raw_parts(path_addr as *const u8, len) };
    match crate::socket::connect(path) {
        Some(server_ep) => {
            crate::socket::finish_connect(ep, server_ep);
            0
        }
        None => errno(-111), // ECONNREFUSED
    }
}

pub(crate) fn do_socketpair(fds_addr: usize) -> usize {
    if !user_range_ok(fds_addr, 8) {
        return errno(-14);
    }
    let a = match crate::socket::create() {
        Some(e) => e,
        None => return errno(-24),
    };
    let b = match crate::socket::create() {
        Some(e) => e,
        None => {
            crate::socket::destroy(a);
            return errno(-24);
        }
    };
    crate::socket::finish_connect(a, b);
    let fa = match unsafe { process::fd_alloc(process::FD_SOCKET as u8, a as u16) } {
        Some(f) => f,
        None => {
            crate::socket::destroy(a);
            crate::socket::destroy(b);
            return errno(-24);
        }
    };
    let fb = match unsafe { process::fd_alloc(process::FD_SOCKET as u8, b as u16) } {
        Some(f) => f,
        None => {
            unsafe {
                process::fd_close(fa);
            }
            crate::socket::destroy(a);
            crate::socket::destroy(b);
            return errno(-24);
        }
    };
    unsafe {
        *(fds_addr as *mut i32) = fa as i32;
        *(fds_addr as *mut i32).add(1) = fb as i32;
    }
    0
}

/// poll(fds, nfds, timeout_ms): fds = pollfd {fd:i32, events:i16, revents:i16}.
/// Retorna o numero de fds prontos (POLLIN=1). Timeout cooperativo
/// aproximado: cada iteracao cede a CPU uma vez (ate timeout/10 + 1).
pub(crate) fn do_poll(fds_addr: usize, nfds: usize, timeout_ms: usize) -> usize {
    if nfds == 0 || nfds > 64 {
        return 0;
    }
    if !user_range_ok(fds_addr, nfds * 8) {
        return errno(-14);
    }
    let max_iter = if timeout_ms == 0 { 1 } else { timeout_ms / 10 + 1 };
    for _ in 0..max_iter {
        let mut ready = 0;
        for i in 0..nfds {
            let base = fds_addr + i * 8;
            let fd = unsafe { *(base as *const i32) } as usize;
            // pollfd: fd@0 (i32), events@4 (i16), revents@6 (i16).
            let events_req = unsafe { *(base as *const i16).add(2) } as u16;
            let mut revents: i16 = 0;
            let is_socket = matches!(unsafe { process::fd_get(fd) },
                Some(e) if e.kind as usize == process::FD_SOCKET
                    || e.kind as usize == process::FD_PTY_MASTER
                    || e.kind as usize == process::FD_PTY_SLAVE);
            let is_ready = match unsafe { process::fd_get(fd) } {
                Some(e)
                    if e.kind as usize == process::FD_SOCKET
                        || e.kind as usize == process::FD_PTY_MASTER
                        || e.kind as usize == process::FD_PTY_SLAVE =>
                {
                    crate::socket::readable(e.sock as usize)
                        || crate::socket::has_pending(e.sock as usize)
                }
                Some(e) if e.kind as usize == process::FD_INPUT_EVENT1 => {
                    crate::mouse::MOUSE.raw_available()
                }
                Some(e) if e.kind as usize == process::FD_INPUT_EVENT2 => {
                    crate::input::mouse_available()
                }
                Some(e) if e.kind as usize == process::FD_INPUT_EVENT0 => {
                    crate::input::kbd_available()
                }
                _ => {
                    // fd 0 (stdin): teclado OU resposta injetada
                    // (DSR `ESC[{row};{col}R`) — sem isso o ash faz
                    // poll, vê "nada pronto" e nunca chama read().
                    fd == 0
                        && (keyboard::keyboard_available()
                            || crate::tty::injected_available())
                }
            };
            if is_ready && (events_req & 0x1) != 0 {
                revents |= 1; // POLLIN
            }
            if is_socket {
                let sock = match unsafe { process::fd_get(fd) } {
                    Some(e) => e.sock as usize,
                    None => usize::MAX,
                };
                // POLLOUT (2026-12-04, bug do desktop): o poll() nunca
                // reportava escrita — os clientes X (libxcb) pedem
                // POLLIN|POLLOUT (events=5) apos o connect e o poll
                // girava para sempre, sem nunca escrever o setup. Um
                // socket conectado com espaco no buffer do peer e
                // gravavel (igual ao `w = true` do epoll).
                if (events_req & 0x4) != 0 && crate::socket::writable(sock) {
                    revents |= 0x4; // POLLOUT
                }
                // Peer morto: erro/hangup (sempre reportado, mesmo sem
                // ter sido pedido) — sem isso o poll nao retorna quando
                // o outro lado fecha.
                if crate::socket::peer_died(sock) {
                    revents |= 0x8 | 0x10; // POLLERR|POLLHUP
                }
            }
            if revents != 0 {
                ready += 1;
            }
            unsafe {
                // pollfd: fd@0 (i32), events@4 (i16), revents@6 (i16).
                // add(3) sobre *mut i16 = +6 bytes = revents. Antes
                // estava add(2) (+4), que sobrescrevia `events` e
                // deixava revents zerado — o poll do BusyBox via
                // sempre 0 (Fase 5).
                *(base as *mut i16).add(3) = revents;
            }
        }
        if ready > 0 {
            return ready;
        }
        if timeout_ms == 0 {
            return 0;
        }
        unsafe {
            process::scheduler();
        }
    }
    0
}

pub(crate) fn do_memfd_create() -> usize {
    match crate::anon::memfd_create() {
        Some(idx) => match unsafe { process::fd_alloc(process::FD_MEMPOOL as u8, idx as u16) } {
            Some(fd) => fd,
            None => errno(-24),
        },
        None => errno(-24),
    }
}

pub(crate) fn do_ftruncate(fd: usize, len: usize) -> usize {
    match unsafe { process::fd_get(fd) } {
        Some(e) if e.kind as usize == process::FD_MEMPOOL => {
            if crate::anon::memfd_resize(e.sock as usize, len) {
                0
            } else {
                errno(-12)
            }
        }
        _ => errno(-9),
    }
}

/// waitpid(pid, status_ptr, options): pid=-1 = qualquer filho.
/// Retorna o pid do filho ou -ECHILD (-10) sem filhos / 0 com WNOHANG.
pub(crate) fn do_waitpid(pid: usize, status_addr: usize, options: usize) -> usize {
    let cur = process::current_pid();
    loop {
        let found = unsafe { process::reap_child(cur) };
        if let Some((cpid, code)) = found {
            if pid != usize::MAX && pid != cpid {
                // Nao era o filho pedido: devolve-o a lista (nao
                // implementado — o ORRA so reapa o primeiro zombie).
                let _ = code;
                return cpid;
            }
            if status_addr != 0 {
                if !user_range_ok(status_addr, 4) {
                    return errno(-14);
                }
                unsafe {
                    *(status_addr as *mut i32) = (code as i32) << 8;
                }
            }
            return cpid;
        }
        if options & 1 != 0 {
            return 0; // WNOHANG
        }
        if !unsafe { process::has_child(cur) } {
            return errno(-10); // ECHILD
        }
        unsafe {
            process::scheduler();
        }
    }
}

/// clone(flags, stack, parent_tidptr, tls, child_tidptr) pela ABI nativa.
/// Mesma semantica do clone do Linux: CLONE_VM sem CLONE_VFORK = thread
/// real (espaco de endereco compartilhado, tgid do grupo); o resto cai
/// no fork normal. O HotSpot usa isso no os::create_thread (antes era
/// fork, e cada "thread" virava um processo com memoria copiada).
fn do_clone(frame: *mut Frame, flags: usize, stack: usize,
            parent_tidptr: usize, tls: usize, child_tidptr: usize) -> usize {
    const CLONE_VM: usize = 0x100;
    const CLONE_VFORK: usize = 0x4000;
    if flags & CLONE_VM != 0 && flags & CLONE_VFORK == 0 {
        let f = unsafe { &*frame };
        let ctx = ret_ctx(frame);
        let st = if stack != 0 { Some(stack) } else { None };
        match unsafe {
            process::fork_thread(f, &ctx, st, tls, parent_tidptr, child_tidptr, flags)
        } {
            0 => errno(-12),
            pid => pid,
        }
    } else {
        do_fork(frame)
    }
}

pub(crate) fn do_fork(frame: *mut Frame) -> usize {
    let ctx = ret_ctx(frame);
    let f = unsafe { &*frame };
    // fork nativo: espaço de endereço novo (cópia profunda das tabelas).
    match unsafe { process::fork_current(f, &ctx, None, false) } {
        0 => errno(-12), // ENOMEM
        pid => pid,
    }
}

/// Copia argv/envp do userland. `ptr==0` = vazio (execve com envp
/// NULL e comum). Retorna as fatias (buffers estaticos do elf.rs).
pub(crate) fn copy_user_vec(
    ptr: usize,
    slot: usize,
) -> Option<([&'static [u8]; 16], usize)> {
    if ptr == 0 {
        return Some(([&[]; 16], 0));
    }
    crate::compat::linux::elf::copy_user_argv(ptr, slot)
}

/// Carrega um ELF do initramfs, monta a pilha nova (argv/envp) e
/// atualiza o PCB atual (entry, stack, brk, nome, fs_base zerado).
/// Retorna (entry, rsp) ou None (ELF invalido / sem memoria).
/// Compartilhado pelo execve nativo (do_execve, que reescreve o frame
/// de interrupcao) e pelo execve Linux (syscalls.rs, que registra o
/// alvo para o stub `syscall` fazer sysret para ele).
pub(crate) fn execve_load(
    path: &str,
    argv: &[&[u8]],
    envp: &[&[u8]],
) -> Option<(usize, usize)> {
    let loaded = crate::compat::linux::elf::load(path)?;
    let (base, top) = unsafe { process::alloc_user_stack() };
    let rsp = crate::compat::linux::elf::build_stack(
        top,
        argv,
        envp,
        loaded.entry,
        loaded.at_entry,
        loaded.phdr,
        loaded.phnum,
    );
    if rsp == 0 {
        return None;
    }
    unsafe {
        let pcb = process::current_pcb_pub();
        if pcb.is_null() {
            return None;
        }
        (*pcb).entry = loaded.entry as usize;
        (*pcb).user_stack_base = base;
        (*pcb).user_stack_size = process::USER_STACK_ARENA_SIZE;
        // Nova stack no exec: o mapeamento fork (stack do pai -> stack
        // do filho) nao vale mais p/ proximos execve.
        (*pcb).fork_parent_stack_base = 0;
        (*pcb).brk_base = (loaded.brk_base + 4095) & !4095;
        (*pcb).brk_end = (*pcb).brk_base;
        // Slot ET_DYN: a imagem nova ja pegou o slot dela no load();
        // libera a ref do slot antigo (que o fork pode ter compartilhado
        // com o pai — o pai mantem a dele). So depois do load OK: se o
        // load falhasse, o processo continuaria na imagem antiga.
        let old_dyn = (*pcb).dyn_base;
        if old_dyn != 0 {
            crate::compat::linux::elf::dyn_slot_release(old_dyn);
        }
        (*pcb).dyn_base = loaded.dyn_base;
        // Nova imagem: sem TLS ate o proximo arch_prctl SET_FS.
        (*pcb).fs_base = 0;
        crate::compat::linux::star::set_fs_base(0);
        // Nome do processo = caminho (truncado a 63).
        let n = core::cmp::min(path.len(), 63);
        core::ptr::copy_nonoverlapping(
            path.as_ptr(),
            core::ptr::addr_of_mut!((*pcb).name).cast::<u8>(),
            n,
        );
        (*pcb).name[n] = 0;
    }
    Some((loaded.entry as usize, rsp))
}

/// execve(path, argv, envp): carrega o ELF do initramfs e REESCREVE
/// o frame de retorno da syscall para o entry point novo (mesmo pid,
/// como no POSIX). Retorna 0 (nunca observado em sucesso) ou -errno.
pub(crate) fn do_execve(
    frame: *mut Frame,
    path_addr: usize,
    argv_addr: usize,
    envp_addr: usize,
) -> usize {
    let path = match user_path_str(path_addr) {
        Some(p) => p,
        None => return errno(-14),
    };
    let (argv, argc) = match copy_user_vec(argv_addr, 0) {
        Some(t) => t,
        None => return errno(-14),
    };
    let (envp, envc) = match copy_user_vec(envp_addr, 1) {
        Some(t) => t,
        None => return errno(-14),
    };
    let mut argv_refs: [&[u8]; 16] = [&[]; 16];
    for i in 0..argc {
        argv_refs[i] = argv[i];
    }
    let mut envp_refs: [&[u8]; 16] = [&[]; 16];
    for i in 0..envc {
        envp_refs[i] = envp[i];
    }
    let (entry, rsp) = match execve_load(path, &argv_refs[..argc], &envp_refs[..envc]) {
        Some(t) => t,
        None => return errno(-2), // ENOENT / ENOEXEC / ENOMEM
    };
    // Reescreve o frame de interrupcao: o iretq do isr_common vai
    // para o entry point novo, em Ring 3, com a pilha nova.
    set_ret_ctx(frame, [entry, 0x1B, 0x202, rsp, 0x23]);
    0
}

/// dup(fd): duplica para o menor fd livre.
pub(crate) fn do_dup(fd: usize) -> usize {
    match unsafe { process::fd_dup(fd) } {
        Some(n) => n,
        None => errno(-9),
    }
}

/// dup2(oldfd, newfd).
pub(crate) fn do_dup2(oldfd: usize, newfd: usize) -> usize {
    match unsafe { process::fd_dup2(oldfd, newfd) } {
        Some(n) => n,
        None => errno(-9),
    }
}

/// pipe(fds): dois fds sobre o transporte AF_UNIX (ring buffer do
/// socket.rs). Na pratica o par e bidirecional; o uso como pipe
/// (escrita num fd, leitura no outro) funciona (ver syscalls.rs).
pub(crate) fn do_pipe(fds_addr: usize) -> usize {
    if !user_range_ok(fds_addr, 8) {
        return errno(-14);
    }
    let a = match crate::socket::create() {
        Some(e) => e,
        None => return errno(-24),
    };
    let b = match crate::socket::create() {
        Some(e) => e,
        None => {
            crate::socket::destroy(a);
            return errno(-24);
        }
    };
    crate::socket::finish_connect(a, b);
    let fa = match unsafe { process::fd_alloc(process::FD_SOCKET as u8, a as u16) } {
        Some(f) => f,
        None => {
            crate::socket::destroy(a);
            crate::socket::destroy(b);
            return errno(-24);
        }
    };
    let fb = match unsafe { process::fd_alloc(process::FD_SOCKET as u8, b as u16) } {
        Some(f) => f,
        None => {
            unsafe {
                process::fd_close(fa);
            }
            crate::socket::destroy(a);
            crate::socket::destroy(b);
            return errno(-24);
        }
    };
    unsafe {
        *(fds_addr as *mut i32) = fa as i32;
        *(fds_addr as *mut i32).add(1) = fb as i32;
    }
    0
}

/// lseek(fd, offset, whence): arquivos do initramfs e memfd.
/// Retorna o offset novo, ou -ESPIPE (29) se nao for seekable.
pub(crate) fn do_lseek(fd: usize, offset: usize, whence: usize) -> usize {
    let entry = match unsafe { process::fd_get(fd) } {
        Some(e) => e,
        None => return errno(-9),
    };
    let size = match entry.kind as usize {
        k if k == process::FD_TMP => crate::tmpfs::tmp_len(entry.sock as usize),
        k if k == process::FD_FILE => {
            let idx = entry.sock as usize;
            if idx >= crate::initramfs::FILES.len() {
                return errno(-9);
            }
            crate::initramfs::FILES[idx].data.len()
        }
        k if k == process::FD_SYS => {
            crate::compat::linux::syscalls::sys_content(entry.sock as u8).len()
        }
        k if k == process::FD_MEMPOOL => {
            match crate::anon::memfd_info(entry.sock as usize) {
                Some((_, sz)) => sz,
                None => return errno(-9),
            }
        }
        _ => return errno(-29), // ESPIPE
    };
    let off = entry.off as isize;
    let new_off = match whence {
        0 => offset as isize,          // SEEK_SET
        1 => off + offset as isize,    // SEEK_CUR
        2 => size as isize + offset as isize, // SEEK_END
        _ => return errno(-22),        // EINVAL
    };
    if new_off < 0 || new_off as usize > size {
        return errno(-22);
    }
    unsafe {
        let pcb = process::current_pcb_pub();
        if !pcb.is_null() {
            (*pcb).fds[fd].off = new_off as u32;
        }
    }
    new_off as usize
}

/// Metadados de um fd para fstat: (tamanho, modo, e_diretorio).
/// Modo no formato Unix (tipo + permissoes).
pub(crate) fn fd_stat(fd: usize) -> Option<(usize, u32, bool)> {
    if fd <= 2 {
        return Some((0, 0o020666, false)); // stdin/stdout/stderr: char device
    }
    let entry = unsafe { process::fd_get(fd) }?;
    match entry.kind as usize {
        k if k == process::FD_FILE => {
            let idx = entry.sock as usize;
            if idx >= crate::initramfs::FILES.len() {
                return None;
            }
            let f = &crate::initramfs::FILES[idx];
            let mode = if f.path.ends_with(".elf") { 0o100755 } else { 0o100644 };
            Some((f.data.len(), mode, false))
        }
        k if k == process::FD_SYS => {
            // /sys minimo (Fase 7): arquivo regular somente-leitura.
            let data = crate::compat::linux::syscalls::sys_content(entry.sock as u8);
            Some((data.len(), 0o100444, false))
        }
        k if k == process::FD_FB0 => Some((0, 0o020600, false)),
        k if k == process::FD_SOCKET => Some((0, 0o140777, false)),
        k if k == process::FD_MEMPOOL => {
            let (_, sz) = crate::anon::memfd_info(entry.sock as usize)?;
            Some((sz, 0o100644, false))
        }
        k if k == process::FD_NULL => Some((0, 0o020666, false)),
        k if k == process::FD_INPUT_EVENT0 => Some((0, 0o020600, false)),
        k if k == process::FD_INPUT_EVENT1 => Some((0, 0o020600, false)),
        k if k == process::FD_INPUT_EVENT2 => Some((0, 0o020600, false)),
        k if k == process::FD_DIR => Some((4096, 0o040755, true)),
        _ => None,
    }
}

pub(crate) fn do_getpid() -> usize {
    process::current_pid()
}

pub(crate) fn do_yield() -> usize {
    // Sem flush aqui: o compositor publica a tela so quando is_dirty
    // (ioctl FB_FLUSH). Yield apenas cede a CPU.
    unsafe {
        process::scheduler();
    }
    0
}

pub(crate) fn do_exit(code: usize) -> usize {
    let pid = process::current_pid();
    serial_write_str("exit pid=");
    serial_write_num(pid);
    serial_write_str(" code=");
    serial_write_num(code);
    let pcb = unsafe { process::find_pid(pid) };
    if !pcb.is_null() {
        unsafe {
            // Thread (CLONE_CHILD_CLEARTID): zera o tid no endereco
            // guardado — o pthread_join do pai espera via futex nesse
            // endereco (o WAIT faz polling do valor, entao basta zerar).
            if (*pcb).clear_tid != 0
                && crate::syscall::user_range_ok((*pcb).clear_tid, 4)
            {
                *((*pcb).clear_tid as *mut u32) = 0;
            }
            // Fecha todos os fds do processo morto (libera endpoints de
            // socket — refcount): sem isso o peer de um pipe nunca via o
            // EOF e o leitor (ex.: popen) bloqueava para sempre.
            for i in 0..process::FD_TABLE_SIZE {
                process::fd_close(i);
            }
            // Slot ET_DYN: libera a ref deste processo. O fork pode ter
            // compartilhado o slot com o pai — o refcount protege o pai.
            if (*pcb).dyn_base != 0 {
                crate::compat::linux::elf::dyn_slot_release((*pcb).dyn_base);
                (*pcb).dyn_base = 0;
            }
            // Devolve pra arena todos os blocos do processo (brk/mmap),
            // respeitando o refcount herdado no fork. Antes ninguém
            // liberava e cada processo morto deixava memória presa.
            process::mem_release_all(pcb);
            // Stack de usuario: devolve JA no exit. O reap nunca chega
            // para orfaos (o desktop deixa varios) e a arena de 32 slots
            // esgotava com as threads da JVM ("arena de stacks de
            // usuario cheia", 2026-12-15). Zera o campo para o reap de
            // um zumbi nao liberar o slot que outro processo reusou.
            // A stack de KERNEL nao e liberada aqui: ainda estamos
            // rodando nela.
            process::free_user_stack((*pcb).user_stack_base);
            (*pcb).user_stack_base = 0;
            (*pcb).brk_base = 0;
            (*pcb).brk_end = 0;
            (*pcb).exit_code = code;
            (*pcb).state = process::ProcState::Zombie;
            // Lider do grupo saindo = processo terminando: elimina as
            // outras threads. O exit() cru (ex.: o launcher da JVM chama
            // SYS_EXIT direto) so encerra a thread chamadora; as demais
            // ficavam parkeadas/girando e o waitpid do pai nunca voltava
            // (2026-12-15). No Linux isso e o exit_group; aqui o lider
            // saindo ja encerra o grupo (documentado).
            if (*pcb).pid == (*pcb).tgid {
                process::kill_thread_group((*pcb).tgid, (*pcb).pid);
            }
        }
        serial_write_str(" found\n");
    } else {
        serial_write_str(" NOTFOUND\n");
    }
    // Nunca retorna: o scheduler troca para o proximo processo RUNNING.
    unsafe {
        process::scheduler();
    }
    // Se nao houver outro processo RUNNING, o scheduler volta — halt.
    loop {
        unsafe {
            core::arch::asm!("cli; hlt", options(nomem, nostack, preserves_flags));
        }
    }
}

/// Gancho chamado no inicio de cada syscall (nativa e Linux).
/// A cada 200.000 syscalls: cede a CPU via `scheduler()` (preempcao
/// cooperativa — sem isso um processo em loop de syscalls mata de fome
/// os outros processos) e, no virtio-gpu, empurra o framebuffer para o
/// host (`vesa::flush()`). Motivo do flush aqui: o Xfbdev (KDrive) nunca
/// emite FBIOPAN_DISPLAY — ele so pinta na memoria do fb — entao o unico
/// jeito do screendump do QEMU ver o X e flushar periodicamente.
/// Custo: 1 TRANSFER de 4 MB por chamada; a ~10 Hz sao ~40 MB/s.
static mut SYSCALL_TICK: u64 = 0;

pub(crate) fn tick_hook() {
    unsafe {
        SYSCALL_TICK = SYSCALL_TICK.wrapping_add(1);
        // Flush do fb no contexto da syscall (2026-12-04): o flush
        // periodico do init_thread NAO atualiza o display (o screendump
        // fica no padrao da Fase 4 mesmo com o fb contendo o stipple e
        // os comandos TRANSFER+FLUSH completando com OK); o flush no
        // tick_hook funcionava (02:27, screendump com o stipple do X).
        // O try_lock em scanout_flush impede a concorrencia entre dois
        // contextos flushando ao mesmo tempo (o motivo da remocao
        // anterior). So no virtio. O Xfbdev nunca emite FBIOPAN_DISPLAY.
        if SYSCALL_TICK % 200_000 == 0 {
            crate::process::scheduler();
            if crate::drivers::vesa::is_virtio() {
                let _ = crate::drivers::vesa::flush();
            }
        }
    }
}

/// exit_group(code): sai do processo inteiro. O exit normal (SYS_EXIT)
/// termina só a thread chamadora; aqui as outras threads do grupo são
/// eliminadas antes (como no Linux, onde só o líder vira zombie). O
/// `_exit`/`exit` da musl usa este número (231).
pub(crate) fn do_exit_group(code: usize) -> usize {
    let tgid = process::current_tgid();
    let pid = process::current_pid();
    unsafe { process::kill_thread_group(tgid, pid) };
    do_exit(code)
}

/// Chamado por syscall_entry.asm quando frame.vector == 0x80.
/// Escreve o valor de retorno de volta em frame.rax.
#[no_mangle]
pub extern "C" fn syscall_dispatch(frame: *mut Frame) {
    // Gancho de preempcao cooperativa + flush do fb (Fase 6, 2026-12-04):
    // um processo em loop de syscalls (ex.: Xfbdev em writev) nunca cede
    // a CPU e o escalonador cooperativo nunca roda init/child; sem isso o
    // flush periodico do fb nunca acontecia e o screendump ficava parado.
    tick_hook();
    let f = unsafe { &mut *frame };
    let result: usize = match f.rax {
        SYS_EXIT => do_exit(f.rdi),
        SYS_WRITE => do_write(f.rdi, f.rsi, f.rdx),
        SYS_READ => do_read(f.rdi, f.rsi, f.rdx),
        SYS_OPEN => do_open(f.rdi, f.rsi),
        SYS_MMAP => do_mmap(f.rdi, f.rsi, f.rdx, f.r10, f.r8, f.r9),
        SYS_IOCTL => do_ioctl(f.rdi, f.rsi, f.rdx),
        SYS_CLOSE => do_close(f.rdi),
        SYS_SOCKET => do_socket(),
        SYS_BIND => do_bind(f.rdi, f.rsi, f.rdx),
        SYS_LISTEN => do_listen(f.rdi, f.rsi),
        SYS_ACCEPT => do_accept(f.rdi),
        SYS_CONNECT => do_connect(f.rdi, f.rsi, f.rdx),
        SYS_POLL => do_poll(f.rdi, f.rsi, f.rdx),
        SYS_MEMFD_CREATE => do_memfd_create(),
        SYS_UNLINK => 0,
        SYS_MUNMAP => do_munmap(f.rdi, f.rsi),
        SYS_YIELD => do_yield(),
        SYS_FCNTL => 0, // fcntl: no-op por ora (flags ignoradas)
        SYS_BRK => do_brk(f.rdi),
        SYS_WAITPID => do_waitpid(f.rdi, f.rsi, f.rdx),
        SYS_FORK => do_fork(frame),
        SYS_EXECVE => do_execve(frame, f.rdi, f.rsi, f.rdx),
        SYS_GETPID => do_getpid(),
        SYS_SOCKETPAIR => do_socketpair(f.rdi),
        SYS_FTRUNCATE => do_ftruncate(f.rdi, f.rsi),
        SYS_DUP => do_dup(f.rdi),
        SYS_DUP2 => do_dup2(f.rdi, f.rsi),
        SYS_PIPE => do_pipe(f.rdi),
        SYS_LSEEK => do_lseek(f.rdi, f.rsi, f.rdx),
        SYS_MEMINFO => do_meminfo(f.rdi),
        SYS_SIGACTION => do_sigaction(f.rdi, f.rsi, f.rdx),
        SYS_SIGRETURN => do_sigreturn(frame),
        SYS_FUTEX => do_futex(f.rdi, f.rsi, f.rdx, f.r10),
        SYS_SET_TLS => do_set_tls(f.rdi),
        SYS_CLOCKGETTIME => do_clockgettime(f.rdi, f.rsi),
        SYS_NANOSLEEP => do_nanosleep(f.rdi),
        SYS_STAT => do_stat(f.rdi, f.rsi),
        // fstat por fd (struct stat do Linux, mesmo layout do musl): o
        // VFS de compat ja sabe statar um descritor (stat_fd).
        SYS_FSTAT => crate::compat::linux::syscalls::stat_fd(f.rdi, f.rsi) as usize,
        SYS_CLONE => do_clone(frame, f.rdi, f.rsi, f.rdx, f.r10, f.r8),
        SYS_GETTID => process::current_pid(),
        // Numeros do ABI Linux que a musl emite mesmo em binario nativo
        // (o shim do TipOS nao cobre tudo): o fstatat0 do JDK usa
        // statx(332) ou newfstatat(262) e, sem eles, Files.isRegularFile
        // dava sempre false (javac: "not a file", 2026-12-15). So a
        // resolucao de caminho da VFS e usada; dirfd e ignorado.
        262 => crate::compat::linux::syscalls::do_newfstatat(f.rsi, f.rdx, f.r10) as usize,
        332 => crate::compat::linux::syscalls::do_statx(f.rdi, f.rsi, f.rdx, f.r8) as usize,
        // exit_group da musl (o exit() chama 231): o SYS_EXIT nativo só
        // encerra a thread chamadora.
        231 => do_exit_group(f.rdi),
        n => {
            // Debug de port: mostra (limitado) o que um binario nativo
            // pediu e o kernel nao tem. Sem isso, ENOSYS era silencioso.
            static mut DESCONHECIDAS: u32 = 0;
            unsafe {
                if DESCONHECIDAS < 16 {
                    DESCONHECIDAS += 1;
                    serial_write_str("syscall nativa desconhecida: ");
                    serial_write_num(n);
                    serial_write_str("\n");
                }
            }
            errno(-38) // -ENOSYS
        }
    };
    f.rax = result;
}

/// Despacho de IRQ do PIC (vetores 0x20..0x2F), chamado por
/// `irq_common` (syscall_entry.asm) com o frame em rdi. Delega para
/// `pic::irq_dispatch`, que so marca flags/contadores e faz EOI —
/// nunca usa serial nem locks (ver pic.rs).
#[no_mangle]
pub extern "C" fn irq_dispatch(frame: *mut Frame) {
    let vec = unsafe { (*frame).vector };
    crate::drivers::pic::irq_dispatch(vec);
}

/// Excecoes da CPU sem handler especifico: loga e para (halt).
/// frame.vector e o numero do vetor (syscall_entry.asm ja empurrou).
#[no_mangle]
pub extern "C" fn isr_default(frame: *mut Frame) {
    let vec = unsafe { (*frame).vector };
    // Sinais (2026-12-12): exceção vinda do ring 3 com handler
    // instalado vira entrega de sinal (SIGSEGV etc.) em vez de dump +
    // halt. O handler roda no user e volta por sigreturn.
    if unsafe { process::deliver_signal(frame, vec) } {
        return;
    }
    // Watchpoint de hardware (DR0): vec 1 = #DB. Imprime o DR6 (qual
    // breakpoint disparou) e o RIP — o RIP e a instrucao DEPOIS da
    // escrita que bateu no watchpoint (o escritor e identificado por
    // ele via objdump no kernel.elf). Ver process::arm_watchpoint.
    if vec == 1 {
        serial_write_str("WATCHPOINT-HIT dr6=0x");
        crate::serial_write_hex(unsafe { crate::process::debug_status() });
        serial_write_str(" pid=");
        serial_write_num(crate::process::current_pid());
        serial_write_str("\n");
    }
    serial_write_str("EXC vec=");
    serial_write_num(vec);
    // Excecoes com codigo de erro da CPU (8, 10..14, 17): o erro esta
    // logo acima do Frame e o RIP falho logo depois dele. Sem error
    // code, o que esta acima do Frame e o proprio RIP.
    let base = frame as *const usize;
    let (err, rip) = match vec {
        8 | 10 | 11 | 12 | 13 | 14 | 17 => unsafe { (*base.add(16), *base.add(17)) },
        _ => (0, unsafe { *base.add(16) }),
    };
    serial_write_str(" err=0x");
    crate::serial_write_hex(err);
    serial_write_str(" rip=0x");
    crate::serial_write_hex(rip);
    // Page fault (vec 14): CR2 = endereco linear que falhou. Sem ele
    // nao da p/ saber se a thread leu heap, stack, TLS ou mmap.
    if vec == 14 {
        let cr2: usize;
        unsafe {
            core::arch::asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack, preserves_flags));
        }
        serial_write_str(" cr2=0x");
        crate::serial_write_hex(cr2);
    }
    // CS/RFLAGS do frame: distinguem falha em Ring 0 (CS=0x08, o kernel
    // pulou p/ lugar errado) de falha em Ring 3 (CS=0x1B/0x2B, o user
    // executou lixo). Sem error code o frame e [RIP,CS,RFLAGS,RSP,SS]
    // a partir de base+16; com error code, 1 qword a mais no meio.
    let (cs, rflags) = match vec {
        8 | 10 | 11 | 12 | 13 | 14 | 17 => unsafe { (*base.add(18), *base.add(19)) },
        _ => unsafe { (*base.add(17), *base.add(18)) },
    };
    serial_write_str(" cs=0x");
    crate::serial_write_hex(cs);
    serial_write_str(" rflags=0x");
    crate::serial_write_hex(rflags);
    // Endereco do Frame (rsp do handler = rsp da falha - 128) e o
    // frame da CPU por extenso: sem isso nao da p/ saber se o iretq
    // carregaria lixo (RIP=0/CS=0x8) ou se o `ret` do kernel pulou p/ 0.
    serial_write_str(" frame=0x");
    crate::serial_write_hex(frame as usize);
    serial_write_str(" cpuframe:");
    unsafe {
        for i in 16..21 {
            serial_write_str(" 0x");
            crate::serial_write_hex(*base.add(i));
        }
    }
    serial_write_str("\n");
    unsafe {
        let pcb = crate::process::current_pcb_pub();
        if !pcb.is_null() {
            serial_write_str("PCB regs.rip=0x");
            crate::serial_write_hex((*pcb).regs.rip);
            serial_write_str(" regs.rsp=0x");
            crate::serial_write_hex((*pcb).regs.rsp);
            serial_write_str(" kstack_top=0x");
            crate::serial_write_hex((*pcb).kernel_stack_top);
            serial_write_str(" entered=");
            crate::serial_write_num((*pcb).entered as usize);
            serial_write_str("\n");
        }
    }
    // Quem faultou (pid + nome): sem isso nao da p/ saber se o EXC e
    // do X, do filho do popen (que ainda roda a imagem do pai antes
    // do execve) ou do shell.
    serial_write_str(" pid=");
    serial_write_num(crate::process::current_pid());
    unsafe {
        let pcb = crate::process::current_pcb_pub();
        if !pcb.is_null() {
            serial_write_str(" name=");
            let n = (*pcb).name;
            let mut i = 0;
            while i < 64 && n[i] != 0 {
                crate::serial_write_byte(n[i]);
                i += 1;
            }
        }
    }
    serial_write_str("\n");
    // Registradores do userland no momento da falha (p/ identificar o
    // ponteiro invalido passado ao free/malloc, etc.).
    let (rdi, rsi, rax, rbx, rdx, rcx) = unsafe {
        (
            (*frame).rdi,
            (*frame).rsi,
            (*frame).rax,
            (*frame).rbx,
            (*frame).rdx,
            (*frame).rcx,
        )
    };
    serial_write_str("REGS rdi=0x");
    crate::serial_write_hex(rdi);
    serial_write_str(" rsi=0x");
    crate::serial_write_hex(rsi);
    serial_write_str(" rax=0x");
    crate::serial_write_hex(rax);
    serial_write_str(" rbx=0x");
    crate::serial_write_hex(rbx);
    serial_write_str(" rdx=0x");
    crate::serial_write_hex(rdx);
    serial_write_str(" rcx=0x");
    crate::serial_write_hex(rcx);
    serial_write_str("\n");
    // Mini stack-trace do userland (p/ localizar quem chamou o malloc
    // que abortou): RSP/RBP do frame + 8 qwords do topo da pilha +
    // cadeia de RBP (ate 6 frames: [rbp]=rbp anterior, [rbp+8]=ret).
    // Tudo com user_range_ok p/ nao faultar o kernel lendo lixo.
    unsafe {
        // RSP real do frame: com error code o layout a partir de base+16
        // e [ERR,RIP,CS,RFLAGS,RSP,SS] — o RSP esta em base+20 (o codigo
        // antigo lia base+19, que e o RFLAGS=0x202, e o dump saia vazio).
        let ursp = *base.add(20);
        let rbp = (*frame).rbp;
        serial_write_str("STACK rsp=0x");
        crate::serial_write_hex(ursp);
        serial_write_str(" rbp=0x");
        crate::serial_write_hex(rbp);
        serial_write_str("\n");
        if user_range_ok(ursp, 256) {
            serial_write_str("STACK top:");
            for i in 0..32 {
                serial_write_str(" 0x");
                crate::serial_write_hex(*(ursp as *const usize).add(i));
            }
            serial_write_str("\n");
        }
        let mut fp = rbp;
        let mut depth = 0;
        while depth < 6 && user_range_ok(fp, 16) && fp != 0 {
            let prev = *(fp as *const usize);
            let ret = *(fp as *const usize).add(1);
            serial_write_str("FRAME ");
            serial_write_num(depth);
            serial_write_str(" rbp=0x");
            crate::serial_write_hex(fp);
            serial_write_str(" ret=0x");
            crate::serial_write_hex(ret);
            serial_write_str("\n");
            if prev == 0 || prev <= fp {
                break;
            }
            fp = prev;
            depth += 1;
        }
    }
    // Ultimas trocas do scheduler antes do crash (anel de 64).
    crate::process::sched_trace_dump();
    loop {
        unsafe {
            core::arch::asm!("cli; hlt", options(nomem, nostack, preserves_flags));
        }
    }
}

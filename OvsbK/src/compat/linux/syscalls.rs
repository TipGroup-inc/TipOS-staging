// OvsbOS ORRA - Traducao de syscalls Linux -> nativas + VFS minimo (Fase 5).
//
// O BusyBox (musl estatico) e qualquer ELF Linux falam a ABI Linux
// (`syscall`, numeros x86-64); o kernel ORRA fala a ABI nativa
// (`int 0x80`, numeros do Redondo). Este modulo e a ponte entre os
// dois mundos (Reboot.md §8): traduz cada numero Linux para a funcao
// nativa equivalente e emula o que nao existe no kernel (VFS sobre o
// initramfs, struct stat, getdents64, termios fake, uname, ...).
//
// O que existe aqui:
//   - VFS somente-leitura sobre o initramfs: /bin (ELFs + symlinks dos
//     applets do BusyBox), /dev/null, /dev/fb0, /proc/self/exe,
//     /hello.txt, /etc (vazio). Sem disco real, sem escrita: open com
//     O_CREAT/O_WRONLY/O_TRUNC retorna -EROFS.
//   - stat/fstat/newfstatat/statx, getdents64, readlink, access.
//   - mmap/mprotect/munmap/brk, poll/select, dup/dup2, pipe (sobre o
//     transporte AF_UNIX), lseek, readv/writev, pread/pwrite.
//   - fork/clone/vfork (via process::fork_current, com o frame salvo
//     pelo stub em star::linux_frame), execve (via syscall::execve_load
//     + star::set_execve_target), wait4, exit/exit_group.
//   - arch_prctl SET_FS/GET_FS (TLS do musl — ver star.rs),
//     rt_sigaction/rt_sigprocmask (aceitos, sem entrega de sinais),
//     futex (aceito, sem espera real), set_tid_address, clock_gettime
//     (zeros — sem RTC), getrandom (xorshift), uname, getcwd/chdir.
//   - sockets AF_UNIX (41..55) para o servidor X falar com os clientes.
//   - ioctl: TCGETS (termios — o `sh` do BusyBox precisa dele para
//     o modo interativo; o lflag é o atual, ver tty.rs), TIOCGWINSZ
//     (80x25), TCSETS/TCSETSW/TCSETSF (aplicam o lflag no TTY — modo
//     raw p/ o line editing do ash), TIOCSPGRP (aceito), FB_INFO/FB_FLUSH
//     (via do_ioctl).
//   - epoll (213/232/233/291, Fase 6) — ver kernel/epoll.rs.
//     O DSR `ESC[6n` do ash é respondido pelo TTY (tty.rs).
//
// O que NAO existe (retorna -ENOSYS, documentado em Reboot.md §8):
//   threads (clone com CLONE_VM), escrita em arquivos, /proc alem de
//   self/exe, sinais de verdade.
//
// **Caminho do Codigo:** `src/compat/linux/syscalls.rs`
// **Depende de:** [star.rs](star.rs.md) (frame/alvo do execve, FS_BASE),
//   [elf.rs](elf.rs.md) (carregador), [../../kernel/syscall.rs](../../kernel/syscall.rs.md)
//   (syscalls nativas), [../../kernel/process.rs](../../kernel/process.rs.md),
//   [../../kernel/initramfs.rs](../../kernel/initramfs.rs.md) (VFS)
// **E dependencia de:** [star.rs](star.rs.md) (linux_syscall_dispatch)

use crate::compat::linux::star;
use crate::initramfs;
use crate::keyboard;
use crate::process;
use crate::syscall;

fn errno(e: i64) -> u64 {
    e as u64
}

// --- Constantes Linux (x86-64, unistd_64.h) ---

pub(crate) const AT_FDCWD: usize = (-100isize) as usize;
const AT_SYMLINK_NOFOLLOW: usize = 0x100;

const O_ACCMODE: usize = 0o3;
const O_NONBLOCK: usize = 0o4000;
const O_WRONLY: usize = 0o1;
const O_RDWR: usize = 0o2;
const O_CREAT: usize = 0o100;
const O_TRUNC: usize = 0o1000;
const O_APPEND: usize = 0o2000;
const O_DIRECTORY: usize = 0o200000;
const O_NOFOLLOW: usize = 0o400000;

const DT_DIR: u8 = 4;
const DT_REG: u8 = 8;
const DT_LNK: u8 = 10;
const DT_CHR: u8 = 2;

const ARCH_SET_FS: usize = 0x1002;
const ARCH_GET_FS: usize = 0x1003;

// --- Escritas no userland (sempre apos user_range_ok) ---

fn w8(buf: usize, off: usize, v: u8) {
    unsafe {
        *((buf + off) as *mut u8) = v;
    }
}
fn w16(buf: usize, off: usize, v: u16) {
    unsafe {
        *((buf + off) as *mut u16) = v;
    }
}
fn w32(buf: usize, off: usize, v: u32) {
    unsafe {
        *((buf + off) as *mut u32) = v;
    }
}
fn w64(buf: usize, off: usize, v: u64) {
    unsafe {
        *((buf + off) as *mut u64) = v;
    }
}
fn r16(buf: usize, off: usize) -> u16 {
    unsafe { *((buf + off) as *const u16) }
}
fn r32(buf: usize, off: usize) -> u32 {
    unsafe { *((buf + off) as *const u32) }
}
fn r64(buf: usize, off: usize) -> u64 {
    unsafe { *((buf + off) as *const u64) }
}

/// Le um `struct timespec` do userland e devolve os nanosegundos.
/// None se o ponteiro for invalido ou o valor for invalido
/// (seg < 0 ou nsec fora de [0, 1e9)) — o chamador vira EINVAL.
fn read_timespec_ns(ptr: usize) -> Option<u64> {
    if ptr == 0 || !syscall::user_range_ok(ptr, 16) {
        return None;
    }
    let sec = unsafe { *(ptr as *const i64) };
    let nsec = unsafe { *((ptr + 8) as *const i64) };
    if sec < 0 || nsec < 0 || nsec >= 1_000_000_000 {
        return None;
    }
    Some((sec as u128 * 1_000_000_000u128 + nsec as u128).min(u64::MAX as u128) as u64)
}

/// Espera (cedendo a CPU ao escalonador) ate o relogio chegar ao
/// deadline (ns desde o boot). Os IRQs do PIT continuam chegando
/// durante a syscall (IF=1 no caminho `syscall`), entao os ticks
/// avancam mesmo quando so este processo esta rodando.
fn sleep_until_ns(deadline: u64) {
    loop {
        if crate::drivers::pit::now_ns() >= deadline {
            return;
        }
        unsafe {
            crate::process::scheduler();
        }
    }
}
fn w_bytes(buf: usize, off: usize, data: &[u8]) {
    unsafe {
        core::ptr::copy_nonoverlapping(data.as_ptr(), (buf + off) as *mut u8, data.len());
    }
}

// --- VFS minimo sobre o initramfs ---

#[derive(Clone, Copy, PartialEq)]
enum VfsNode {
    File(usize),
    Dir(u8), // 0=/, 1=/bin, 2=/dev, 3=/proc, 4=/etc, 5=/share, 6=/share/X11, 7=/share/X11/xkb, 8..=13=xkb/{compat,geometry,keycodes,rules,symbols,types}, 14=/share/fonts, 15=/share/fonts/X11, 16=.../misc, 17=.../truetype, 18=/tmp, 19=/dev/dri, 29=/share/fvwm, 30=/share/fvwm/modules, 31=/share/themes, 32=/home, 33=/home/user, 34=/home/user/.fvwm
    DevNull,
    DevFb0,
    /// /dev/tty0: terminal virtual. O Xfbdev abre p/ VT switching;
    /// ioctls VT_* sao no-op de sucesso (so ha um VT, o nosso).
    DevTty0,
    /// /dev/tty: terminal controlador do processo. Sem sessões de verdade:
    /// abre como dup do fd 0 (stdin é o terminal na prática).
    DevTty,
    /// /dev/input/event0: teclado evdev (struct input_event).
    /// Adicionado 2026-12-04 p/ o emulador Game Boy (§8): a camada
    /// Linux nao tinha esse no — so a syscall nativa (syscall.rs)
    /// abria event0. Leitura nao-bloqueante via syscall::do_read.
    DevInputEvent0,
    /// /dev/input/event1: mouse evdev (struct input_event) — o
    /// KDrive (evdev.c) abre p/ o ponteiro. Antes nem existia:
    /// o mouse tentava o event1 e caia no fallback /dev/input/mice,
    /// que nao move o cursor. Leitura via syscall::do_read.
    DevInputEvent1,
    /// /dev/ptmx: master do pty (open cria um par pty novo).
    DevPtmx,
    /// /dev/dri/card0: DRM do virtio-gpu virgl (Fase 7).
    DevDri,
    /// /dev/dri/renderD128: no de render do mesmo DRM (Fase 7). O
    /// EGL surfaceless do Mesa exige um render node p/ o caminho HW
    /// (o card0 so e usado p/ swrast); sem ele o probe nao acha device.
    DevDriRender,
    /// Arquivo do /sys minimo (Fase 7, libdrm): indice em SYS_FILES.
    SysFile(u8),
    /// /dev/pts/N: slave do pty N (criado pelo open de /dev/ptmx).
    DevPts(u8),
    ProcSelfExe,
    Link(usize), // indice em LINKS (lstat: nao segue)
    NotFound,
}

/// /sys minimo para o libdrm (Fase 7).
///
/// A enumeracao de devices do libdrm (drmGetDevices2 / drmGetDevice2)
/// le, para o card0 (rdev 226:0):
///   /sys/dev/char/226:0/device/{uevent,vendor,device,
///     subsystem_vendor,subsystem_device,revision,subsystem}
/// e faz stat de /sys/dev/char/226:0/device/drm. Sem isso o
/// drmGetDevices2 volta 0 devices e o EGL surfaceless do Mesa nao
/// encontra a GPU (eglInitialize falha). O `subsystem` e um symlink
/// (ver initramfs::LINKS) apontando para um caminho terminado em
/// "/pci"; os demais sao arquivos regulares somente-leitura.
///
/// O uevent carrega o slot PCI real do virtio-gpu (preenchido no boot
/// por sysfs_set_gpu_slot(), chamado de virtio_gpu::init); o valor
/// inicial e um default plausivel caso a GPU nao seja encontrada.
static mut SYS_UEVENT_BUF: [u8; 40] = *b"PCI_SLOT_NAME=0000:00:04.0\n             ";
static mut SYS_UEVENT_LEN: usize = 27; // len de "PCI_SLOT_NAME=0000:00:04.0\n"

/// Conteudos fixos do /sys (indices 1..=5). O indice 0 e o uevent.
const SYS_FIXED: [&[u8]; 5] = [
    b"0x1af4\n", // vendor (Red Hat / virtio)
    b"0x1050\n", // device (virtio-gpu)
    b"0x1af4\n", // subsystem_vendor
    b"0x1100\n", // subsystem_device
    b"0x01\n",   // revision
];

/// Caminhos absolutos dos arquivos do /sys (mesma ordem de SYS_FILES).
const SYS_PATHS: [&str; 6] = [
    "/sys/dev/char/226:0/device/uevent",
    "/sys/dev/char/226:0/device/vendor",
    "/sys/dev/char/226:0/device/device",
    "/sys/dev/char/226:0/device/subsystem_vendor",
    "/sys/dev/char/226:0/device/subsystem_device",
    "/sys/dev/char/226:0/device/revision",
];

/// Conteudo de um arquivo do /sys pelo indice (0=uevent, 1..=5 fixos).
pub(crate) fn sys_content(idx: u8) -> &'static [u8] {
    match idx {
        0 => unsafe { &SYS_UEVENT_BUF[..SYS_UEVENT_LEN] },
        1..=5 => SYS_FIXED[(idx - 1) as usize],
        _ => b"",
    }
}

/// Preenche o uevent com o slot PCI real do virtio-gpu
/// ("PCI_SLOT_NAME=0000:BB:DD.F\n"). Chamado uma vez no boot, antes
/// do userland subir; depois disso o buffer nunca mais muda.
pub(crate) fn sysfs_set_gpu_slot(bus: u8, dev: u8, func: u8) {
    let mut buf = [0u8; 40];
    let pre = b"PCI_SLOT_NAME=0000:";
    buf[..pre.len()].copy_from_slice(pre);
    let mut n = pre.len();
    let hex = b"0123456789abcdef";
    buf[n] = hex[(bus >> 4) as usize];
    buf[n + 1] = hex[(bus & 15) as usize];
    n += 2;
    buf[n] = b':';
    n += 1;
    buf[n] = hex[(dev >> 4) as usize];
    buf[n + 1] = hex[(dev & 15) as usize];
    n += 2;
    buf[n] = b'.';
    n += 1;
    buf[n] = hex[(func & 15) as usize];
    n += 1;
    buf[n] = b'\n';
    n += 1;
    unsafe {
        SYS_UEVENT_BUF[..n].copy_from_slice(&buf[..n]);
        SYS_UEVENT_LEN = n;
    }
}

fn dir_path(idx: u8) -> &'static str {
    match idx {
        0 => "/",
        1 => "/bin",
        2 => "/dev",
        3 => "/proc",
        4 => "/etc",
        5 => "/share",
        6 => "/share/X11",
        7 => "/share/X11/xkb",
        8 => "/share/X11/xkb/compat",
        9 => "/share/X11/xkb/geometry",
        10 => "/share/X11/xkb/keycodes",
        11 => "/share/X11/xkb/rules",
        12 => "/share/X11/xkb/symbols",
        13 => "/share/X11/xkb/types",
        14 => "/share/fonts",
        15 => "/share/fonts/X11",
        16 => "/share/fonts/X11/misc",
        17 => "/share/fonts/truetype",
        18 => "/tmp",
        19 => "/dev/dri",
        // /sys minimo (Fase 7, libdrm).
        20 => "/sys",
        21 => "/sys/dev",
        22 => "/sys/dev/char",
        23 => "/sys/dev/char/226:0",
        24 => "/sys/dev/char/226:0/device",
        25 => "/sys/dev/char/226:0/device/drm",
        // /sys do render node (mesmo GPU, minor 128).
        26 => "/sys/dev/char/226:128",
        27 => "/sys/dev/char/226:128/device",
        28 => "/sys/dev/char/226:128/device/drm",
        // FHS do TipOS: dados do fvwm e home do usuário.
        29 => "/share/fvwm",
        30 => "/share/fvwm/modules",
        31 => "/share/themes",
        32 => "/home",
        33 => "/home/user",
        34 => "/home/user/.fvwm",
        _ => "/etc",
    }
}

/// Normaliza um caminho absoluto em `out` (resolve "." e "..").
/// Retorna o tamanho, ou 0 se nao couber (max 255).
fn normalize_path(abs: &[u8], out: &mut [u8; 256]) -> usize {
    let mut comps: [&[u8]; 32] = [&[]; 32];
    let mut n = 0;
    for part in abs.split(|&b| b == b'/') {
        if part.is_empty() || part == b"." {
            continue;
        }
        if part == b".." {
            if n > 0 {
                n -= 1;
            }
            continue;
        }
        if n >= 32 {
            return 0;
        }
        comps[n] = part;
        n += 1;
    }
    let mut len = 0;
    out[len] = b'/';
    len += 1;
    for i in 0..n {
        if i > 0 {
            out[len] = b'/';
            len += 1;
        }
        if len + comps[i].len() > 255 {
            return 0;
        }
        out[len..len + comps[i].len()].copy_from_slice(comps[i]);
        len += comps[i].len();
    }
    len
}

/// Resolve um caminho (absoluto ou relativo ao cwd) para um no do VFS.
/// Segue symlinks (max 8 saltos), salvo se `follow` for false — nesse
/// caso o componente final, se for link, volta como Link(idx).
fn resolve_path(path: &str, follow: bool) -> VfsNode {
    let mut abs = [0u8; 256];
    let abs_len;
    if path.as_bytes().first() == Some(&b'/') {
        let b = path.as_bytes();
        let n = core::cmp::min(b.len(), 255);
        abs[..n].copy_from_slice(&b[..n]);
        abs_len = n;
    } else {
        // Relativo: cwd + '/' + path.
        unsafe {
            let pcb = process::current_pcb_pub();
            if pcb.is_null() {
                return VfsNode::NotFound;
            }
            let cwd = core::slice::from_raw_parts((*pcb).cwd.as_ptr(), (*pcb).cwd_len);
            let mut n = 0;
            abs[..cwd.len()].copy_from_slice(cwd);
            n += cwd.len();
            if n == 0 || abs[n - 1] != b'/' {
                abs[n] = b'/';
                n += 1;
            }
            let b = path.as_bytes();
            let take = core::cmp::min(b.len(), 255 - n);
            abs[n..n + take].copy_from_slice(&b[..take]);
            abs_len = n + take;
        }
    }
    let mut norm = [0u8; 256];
    let nlen = normalize_path(&abs[..abs_len], &mut norm);
    if nlen == 0 && abs_len > 1 {
        return VfsNode::NotFound;
    }
    let mut cur = [0u8; 256];
    cur[..nlen].copy_from_slice(&norm[..nlen]);
    let mut cur_len = nlen;
    // Segue links (o alvo pode ser absoluto).
    for _ in 0..8 {
        let cur_str = match core::str::from_utf8(&cur[..cur_len]) {
            Ok(s) => s,
            Err(_) => return VfsNode::NotFound,
        };
        let mut is_link = None;
        for (i, (link, target)) in initramfs::LINKS.iter().enumerate() {
            if *link == cur_str {
                is_link = Some((i, *target));
                break;
            }
        }
        match is_link {
            Some((i, target)) => {
                if !follow {
                    return VfsNode::Link(i);
                }
                let t = target.as_bytes();
                let n = core::cmp::min(t.len(), 255);
                cur[..n].copy_from_slice(&t[..n]);
                cur_len = n;
                // O alvo ja e absoluto; normaliza de novo (sem "..").
                let mut norm2 = [0u8; 256];
                let nl = normalize_path(&cur[..cur_len], &mut norm2);
                cur[..nl].copy_from_slice(&norm2[..nl]);
                cur_len = nl;
            }
            None => break,
        }
    }
    let s = match core::str::from_utf8(&cur[..cur_len]) {
        Ok(s) => s,
        Err(_) => return VfsNode::NotFound,
    };
    match s {
        "/" => VfsNode::Dir(0),
        "/bin" => VfsNode::Dir(1),
        "/dev" => VfsNode::Dir(2),
        "/proc" => VfsNode::Dir(3),
        "/etc" => VfsNode::Dir(4),
        // Diretorios do FHS do TipOS (sem /usr): o xkbcomp faz
        // chdir("/share/X11/xkb") e o X le as fontes PCF em
        // /share/fonts/X11/misc. Sem estes Dirs, o chdir dava
        // -ENOENT e o xkbcomp ignorava o -R ("Failed to compile
        // keymap"). Os arquivos em si ja estao no initramfs; so
        // faltava o diretorio ser reconhecivel, baka~ >_<
        "/share" => VfsNode::Dir(5),
        "/share/X11" => VfsNode::Dir(6),
        "/share/X11/xkb" => VfsNode::Dir(7),
        "/share/X11/xkb/compat" => VfsNode::Dir(8),
        "/share/X11/xkb/geometry" => VfsNode::Dir(9),
        "/share/X11/xkb/keycodes" => VfsNode::Dir(10),
        "/share/X11/xkb/rules" => VfsNode::Dir(11),
        "/share/X11/xkb/symbols" => VfsNode::Dir(12),
        "/share/X11/xkb/types" => VfsNode::Dir(13),
        "/share/fonts" => VfsNode::Dir(14),
        "/share/fonts/X11" => VfsNode::Dir(15),
        "/share/fonts/X11/misc" => VfsNode::Dir(16),
        "/share/fonts/truetype" => VfsNode::Dir(17),
        "/share/fvwm" => VfsNode::Dir(29),
        "/share/fvwm/modules" => VfsNode::Dir(30),
        "/share/themes" => VfsNode::Dir(31),
        "/home" => VfsNode::Dir(32),
        "/home/user" => VfsNode::Dir(33),
        "/home/user/.fvwm" => VfsNode::Dir(34),
        "/tmp" => VfsNode::Dir(18),
        "/dev/dri" => VfsNode::Dir(19),
        // /sys minimo (Fase 7, libdrm).
        "/sys" => VfsNode::Dir(20),
        "/sys/dev" => VfsNode::Dir(21),
        "/sys/dev/char" => VfsNode::Dir(22),
        "/sys/dev/char/226:0" => VfsNode::Dir(23),
        "/sys/dev/char/226:0/device" => VfsNode::Dir(24),
        "/sys/dev/char/226:0/device/drm" => VfsNode::Dir(25),
        "/sys/dev/char/226:0/device/uevent" => VfsNode::SysFile(0),
        "/sys/dev/char/226:0/device/vendor" => VfsNode::SysFile(1),
        "/sys/dev/char/226:0/device/device" => VfsNode::SysFile(2),
        "/sys/dev/char/226:0/device/subsystem_vendor" => VfsNode::SysFile(3),
        "/sys/dev/char/226:0/device/subsystem_device" => VfsNode::SysFile(4),
        "/sys/dev/char/226:0/device/revision" => VfsNode::SysFile(5),
        // Render node (mesmo GPU; os arquivos do /sys tem o mesmo
        // conteudo — o slot PCI e o mesmo).
        "/sys/dev/char/226:128" => VfsNode::Dir(26),
        "/sys/dev/char/226:128/device" => VfsNode::Dir(27),
        "/sys/dev/char/226:128/device/drm" => VfsNode::Dir(28),
        "/sys/dev/char/226:128/device/uevent" => VfsNode::SysFile(0),
        "/sys/dev/char/226:128/device/vendor" => VfsNode::SysFile(1),
        "/sys/dev/char/226:128/device/device" => VfsNode::SysFile(2),
        "/sys/dev/char/226:128/device/subsystem_vendor" => VfsNode::SysFile(3),
        "/sys/dev/char/226:128/device/subsystem_device" => VfsNode::SysFile(4),
        "/sys/dev/char/226:128/device/revision" => VfsNode::SysFile(5),
        "/dev/null" => VfsNode::DevNull,
        "/dev/fb0" => VfsNode::DevFb0,
        "/dev/dri/card0" => VfsNode::DevDri,
        "/dev/dri/renderD128" => VfsNode::DevDriRender,
        "/dev/input/event0" => VfsNode::DevInputEvent0,
        "/dev/input/event1" => VfsNode::DevInputEvent1,
        "/proc/self/exe" => VfsNode::ProcSelfExe,
        "/proc/self" => VfsNode::Dir(3),
        _ => {
            // /dev/ttyN (N = 0..63): todos mapeiam para o unico VT.
            if let Some(rest) = s.strip_prefix("/dev/tty") {
                if rest.is_empty() {
                    return VfsNode::DevTty;
                }
                if rest.bytes().all(|b| b.is_ascii_digit()) {
                    return VfsNode::DevTty0;
                }
            }
            // /dev/ptmx (master) e /dev/pts/N (slave) — pty p/ o st.
            if s == "/dev/ptmx" {
                return VfsNode::DevPtmx;
            }
            if let Some(rest) = s.strip_prefix("/dev/pts/") {
                if !rest.is_empty()
                    && rest.bytes().all(|b| b.is_ascii_digit())
                    && rest.len() <= 2
                {
                    if let Ok(n) = rest.parse::<u8>() {
                        return VfsNode::DevPts(n);
                    }
                }
            }
            // Apelido de FHS: binários antigos abrem /usr/share/...,
            // mas o TipOS guarda tudo em /share/... (sem /usr). Tenta
            // o caminho exato e depois o apelido, kyun~ <3
            let mut abuf = [0u8; 256];
            let mut apath = s;
            if let Some(rest) = s.strip_prefix("/usr/share/") {
                let pre = b"/share/";
                if pre.len() + rest.len() <= abuf.len() {
                    abuf[..pre.len()].copy_from_slice(pre);
                    abuf[pre.len()..pre.len() + rest.len()].copy_from_slice(rest.as_bytes());
                    if let Ok(alias) = core::str::from_utf8(&abuf[..pre.len() + rest.len()]) {
                        apath = alias;
                    }
                }
            }
            for (i, f) in initramfs::FILES.iter().enumerate() {
                if f.path == apath {
                    return VfsNode::File(i);
                }
            }
            VfsNode::NotFound
        }
    }
}

/// Caminho absoluto canonico de um no (para execveat / readlink).
fn node_abs_path(node: VfsNode, out: &mut [u8; 256]) -> usize {
    let s: &str = match node {
        VfsNode::File(i) => initramfs::FILES[i].path,
        VfsNode::Dir(d) => dir_path(d),
        VfsNode::DevNull => "/dev/null",
        VfsNode::DevFb0 => "/dev/fb0",
        VfsNode::DevDri => "/dev/dri/card0",
        VfsNode::DevDriRender => "/dev/dri/renderD128",
        VfsNode::SysFile(i) => SYS_PATHS[i as usize],
        VfsNode::DevTty0 => "/dev/tty0",
        VfsNode::DevTty => "/dev/tty",
        VfsNode::DevInputEvent0 => "/dev/input/event0",
        VfsNode::DevInputEvent1 => "/dev/input/event1",
        VfsNode::DevPtmx => "/dev/ptmx",
        VfsNode::DevPts(_) => "/dev/pts/0",
        VfsNode::ProcSelfExe => {
            // O executavel do processo atual (PCB.name).
            unsafe {
                let pcb = process::current_pcb_pub();
                if pcb.is_null() {
                    return 0;
                }
                let name = &(*pcb).name;
                let mut n = 0;
                while n < 64 && name[n] != 0 {
                    n += 1;
                }
                let b = &name[..n];
                let m = core::cmp::min(b.len(), 255);
                out[..m].copy_from_slice(&b[..m]);
                return m;
            }
        }
        VfsNode::Link(i) => initramfs::LINKS[i].1,
        VfsNode::NotFound => return 0,
    };
    let b = s.as_bytes();
    let n = core::cmp::min(b.len(), 255);
    out[..n].copy_from_slice(&b[..n]);
    n
}

/// Lista de entradas de um diretorio: (nome, tipo, ino).
fn dir_entries(
    dir: u8,
    names: &mut [&'static str; 128],
    types: &mut [u8; 128],
    inos: &mut [u64; 128],
) -> usize {
    let mut n = 0;
    match dir {
        0 => {
            let e: [(&str, u8, u64); 10] = [
                ("bin", DT_DIR, 101),
                ("dev", DT_DIR, 102),
                ("proc", DT_DIR, 103),
                ("etc", DT_DIR, 104),
                ("sys", DT_DIR, 105),
                ("share", DT_DIR, 106),
                ("home", DT_DIR, 107),
                ("lib", DT_DIR, 109),
                ("tmp", DT_DIR, 111),
                ("hello.txt", DT_REG, 2),
            ];
            for (name, ty, ino) in e {
                names[n] = name;
                types[n] = ty;
                inos[n] = ino;
                n += 1;
            }
        }
        1 => {
            let mut files: [&'static str; 32] = [""; 32];
            let nf = initramfs::list_dir("/bin", &mut files);
            for i in 0..nf {
                if n >= names.len() {
                    break; // /bin cresceu alem da tabela: trunca, nao panica
                }
                names[n] = files[i];
                types[n] = DT_REG;
                // ino = indice do arquivo + 1.
                for (j, f) in initramfs::FILES.iter().enumerate() {
                    if f.path.strip_prefix("/bin/") == Some(files[i]) {
                        inos[n] = (j + 1) as u64;
                        break;
                    }
                }
                n += 1;
            }
            let mut links: [&'static str; 128] = [""; 128];
            let nl = initramfs::list_links("/bin", &mut links);
            for i in 0..nl {
                if n >= names.len() {
                    break; // idem: trunca em vez de panicar
                }
                names[n] = links[i];
                types[n] = DT_LNK;
                inos[n] = 200 + i as u64;
                n += 1;
            }
        }
        2 => {
            names[n] = "null";
            types[n] = DT_CHR;
            inos[n] = 300;
            n += 1;
            names[n] = "fb0";
            types[n] = DT_CHR;
            inos[n] = 301;
            n += 1;
            names[n] = "dri";
            types[n] = DT_DIR;
            inos[n] = 305;
            n += 1;
        }
        19 => {
            // /dev/dri: card0 (primario) + renderD128 (no de render;
            // o EGL surfaceless exige o render node p/ o caminho HW).
            names[n] = "card0";
            types[n] = DT_CHR;
            inos[n] = 305;
            n += 1;
            names[n] = "renderD128";
            types[n] = DT_CHR;
            inos[n] = 306;
            n += 1;
        }
        // /sys minimo (Fase 7, libdrm): o libdrm varre /dev/dri e
        // le os arquivos do device PCI do card0.
        20 => {
            names[n] = "dev";
            types[n] = DT_DIR;
            inos[n] = 120;
            n += 1;
        }
        21 => {
            names[n] = "char";
            types[n] = DT_DIR;
            inos[n] = 121;
            n += 1;
        }
        22 => {
            names[n] = "226:0";
            types[n] = DT_DIR;
            inos[n] = 122;
            n += 1;
            names[n] = "226:128";
            types[n] = DT_DIR;
            inos[n] = 126;
            n += 1;
        }
        23 => {
            names[n] = "device";
            types[n] = DT_DIR;
            inos[n] = 123;
            n += 1;
        }
        24 => {
            let e: [(&str, u8, u64); 8] = [
                ("uevent", DT_REG, 600),
                ("vendor", DT_REG, 601),
                ("device", DT_REG, 602),
                ("subsystem_vendor", DT_REG, 603),
                ("subsystem_device", DT_REG, 604),
                ("revision", DT_REG, 605),
                ("subsystem", DT_LNK, 606),
                ("drm", DT_DIR, 125),
            ];
            for (name, ty, ino) in e {
                names[n] = name;
                types[n] = ty;
                inos[n] = ino;
                n += 1;
            }
        }
        25 => {
            names[n] = "card0";
            types[n] = DT_DIR;
            inos[n] = 305;
            n += 1;
        }
        // /sys do render node (mesmo GPU, minor 128).
        26 => {
            names[n] = "device";
            types[n] = DT_DIR;
            inos[n] = 127;
            n += 1;
        }
        27 => {
            let e: [(&str, u8, u64); 8] = [
                ("uevent", DT_REG, 600),
                ("vendor", DT_REG, 601),
                ("device", DT_REG, 602),
                ("subsystem_vendor", DT_REG, 603),
                ("subsystem_device", DT_REG, 604),
                ("revision", DT_REG, 605),
                ("subsystem", DT_LNK, 606),
                ("drm", DT_DIR, 128),
            ];
            for (name, ty, ino) in e {
                names[n] = name;
                types[n] = ty;
                inos[n] = ino;
                n += 1;
            }
        }
        28 => {
            names[n] = "card0";
            types[n] = DT_DIR;
            inos[n] = 305;
            n += 1;
        }
        3 => {
            names[n] = "self";
            types[n] = DT_DIR;
            inos[n] = 400;
            n += 1;
        }
        // Diretorios do FHS (idx 5..=17, 29..=34): lista os filhos
        // imediatos (arquivos e subdiretorios) varrendo o initramfs.
        // Sem isso, o getdents do xkbcomp e do X nestes diretorios
        // voltava vazio.
        5..=17 | 29..=34 => {
            let prefix = dir_path(dir);
            let mut seen: [&'static str; 64] = [""; 64];
            let mut nseen = 0usize;
            for f in initramfs::FILES {
                let Some(rest) = f.path.strip_prefix(prefix) else {
                    continue;
                };
                let rest = rest.strip_prefix('/').unwrap_or(rest);
                if rest.is_empty() {
                    continue;
                }
                // Primeiro componente: o filho imediato.
                let (child, is_dir) = match rest.find('/') {
                    Some(i) => (&rest[..i], true),
                    None => (rest, false),
                };
                // Deduplica (varios arquivos no mesmo subdir).
                let mut dup = false;
                for i in 0..nseen {
                    if seen[i] == child {
                        dup = true;
                        break;
                    }
                }
                if dup || n >= names.len() || nseen >= seen.len() {
                    continue;
                }
                seen[nseen] = child;
                nseen += 1;
                names[n] = child;
                types[n] = if is_dir { DT_DIR } else { DT_REG };
                inos[n] = 500 + n as u64;
                n += 1;
            }
        }
        _ => {}
    }
    n
}

// --- struct stat (144 bytes, x86-64) ---

/// Escreve um `struct stat` no userland. `ino` = numero do inode.
fn write_stat(buf: usize, size: usize, mode: u32, is_dir: bool, ino: u64) -> u64 {
    if !syscall::user_range_ok(buf, 144) {
        return errno(-14);
    }
    let nlink: u64 = if is_dir { 2 } else { 1 };
    let blocks: u64 = ((size + 511) / 512) as u64;
    w64(buf, 0, 1); // st_dev
    w64(buf, 8, ino);
    w64(buf, 16, nlink);
    w32(buf, 24, mode);
    w32(buf, 28, 0); // uid
    w32(buf, 32, 0); // gid
    w32(buf, 36, 0); // __pad0
    w64(buf, 40, 0); // rdev (0; /dev/null usa write_stat_rdev)
    w64(buf, 48, size as u64);
    w64(buf, 56, 4096); // blksize
    w64(buf, 64, blocks);
    // atim/mtim/ctim (timespec, 16 bytes cada) = zeros.
    for off in [72, 88, 104] {
        w64(buf, off, 0);
        w64(buf, off + 8, 0);
    }
    0
}

fn write_stat_rdev(buf: usize, size: usize, mode: u32, ino: u64, rdev: u64) -> u64 {
    let r = write_stat(buf, size, mode, false, ino);
    if r == 0 {
        w64(buf, 40, rdev);
    }
    r
}

/// stat de um caminho (follow = segue link final).
/// newfstatat(dirfd, path, statbuf, flags): o dirfd é ignorado (o kernel
/// só resolve caminho absoluto ou relativo ao cwd). Compartilhado pelo
/// dispatch Linux e pelo nativo (a musl emite o número Linux mesmo em
/// binário nativo).
pub(crate) fn do_newfstatat(path_addr: usize, statbuf: usize, flags: usize) -> u64 {
    let path = match syscall::user_path_str(path_addr) {
        Some(p) => p,
        None => return errno(-14),
    };
    stat_path(path, statbuf, flags & AT_SYMLINK_NOFOLLOW == 0)
}

fn stat_path(path: &str, buf: usize, follow: bool) -> u64 {
    // /tmp/ (tmpfs): o X faz stat no lock file e em /tmp.
    if path == "/tmp" {
        return write_stat(buf, 4096, 0o040755, true, 400);
    }
    // /home/user/ overlay gravavel: o que ja foi criado no tmpfs vive la
    if path.starts_with("/home/user/") {
        let name = &path[1..];
        if let Some(idx) = crate::tmpfs::tmp_lookup(name.as_bytes()) {
            let size = crate::tmpfs::tmp_len(idx);
            return write_stat(buf, size, 0o100644, false, 500 + idx as u64);
        }
    }
    if let Some(name) = path.strip_prefix("/tmp/") {
        // Diretorio criado por mkdir() (ex.: .X11-unix): o X exige
        // modo 01777 (sticky + 0777). Retorna diretorio com o modo
        // do mkdir + sticky bit (o /tmp/ e sticky por tradicao).
        if let Some(mode) = crate::tmpfs::tmp_lookup_dir(name.as_bytes()) {
            let m = 0o040000 | 0o1000 | (mode & 0o777);
            return write_stat(buf, 4096, m, true, 600);
        }
        return match crate::tmpfs::tmp_lookup(name.as_bytes()) {
            Some(idx) => {
                let size = crate::tmpfs::tmp_len(idx);
                write_stat(buf, size, 0o100644, false, 500 + idx as u64)
            }
            None => errno(-2),
        };
    }
    let node = resolve_path(path, follow);
    match node {
        VfsNode::File(i) => {
            let f = &initramfs::FILES[i];
            let mode = if f.path.ends_with(".elf") { 0o100755 } else { 0o100644 };
            write_stat(buf, f.data.len(), mode, false, (i + 1) as u64)
        }
        VfsNode::Dir(d) => write_stat(buf, 4096, 0o040755, true, 100 + d as u64),
        VfsNode::DevNull => write_stat_rdev(buf, 0, 0o020666, 300, 0x0103),
        VfsNode::DevFb0 => write_stat_rdev(buf, 0, 0o020600, 301, 0),
        VfsNode::DevDri => write_stat_rdev(buf, 0, 0o020660, 305, 0xE200), // DRM major 226, minor 0
        VfsNode::DevDriRender => write_stat_rdev(buf, 0, 0o020660, 306, 0xE280), // DRM major 226, minor 128
        VfsNode::SysFile(i) => {
            let data = sys_content(i);
            write_stat(buf, data.len(), 0o100444, false, 600 + i as u64)
        }
        VfsNode::DevTty0 => write_stat_rdev(buf, 0, 0o020600, 302, 0x0400),
        VfsNode::DevTty => write_stat_rdev(buf, 0, 0o020666, 303, 0x0500),
        VfsNode::DevInputEvent0 => write_stat_rdev(buf, 0, 0o020600, 303, 0),
        VfsNode::DevInputEvent1 => write_stat_rdev(buf, 0, 0o020600, 307, 0),
        VfsNode::DevPtmx => write_stat_rdev(buf, 0, 0o020666, 304, 0x0502),
        VfsNode::DevPts(n) => write_stat_rdev(buf, 0, 0o020600, 310 + n as u64, 0x0503),
        VfsNode::ProcSelfExe => {
            // stat do executavel do processo atual.
            let mut p = [0u8; 256];
            let n = node_abs_path(node, &mut p);
            if n == 0 {
                return errno(-2);
            }
            let s = match core::str::from_utf8(&p[..n]) {
                Ok(s) => s,
                Err(_) => return errno(-2),
            };
            match initramfs::find(s) {
                Some(data) => {
                    let mode = if s.ends_with(".elf") { 0o100755 } else { 0o100644 };
                    let mut ino = 1u64;
                    for (i, f) in initramfs::FILES.iter().enumerate() {
                        if f.path == s {
                            ino = (i + 1) as u64;
                            break;
                        }
                    }
                    write_stat(buf, data.len(), mode, false, ino)
                }
                None => errno(-2),
            }
        }
        VfsNode::Link(i) => {
            let target = initramfs::LINKS[i].1;
            write_stat(buf, target.len(), 0o120777, false, 200 + i as u64)
        }
        VfsNode::NotFound => errno(-2),
    }
}

/// stat de um fd (fstat).
pub(crate) fn stat_fd(fd: usize, buf: usize) -> u64 {
    if fd <= 2 {
        return write_stat(buf, 0, 0o020666, false, 500 + fd as u64);
    }
    let entry = match unsafe { process::fd_get(fd) } {
        Some(e) => e,
        None => return errno(-9),
    };
    match entry.kind as usize {
        k if k == process::FD_FILE => {
            let idx = entry.sock as usize;
            if idx >= initramfs::FILES.len() {
                return errno(-9);
            }
            let f = &initramfs::FILES[idx];
            let mode = if f.path.ends_with(".elf") { 0o100755 } else { 0o100644 };
            write_stat(buf, f.data.len(), mode, false, (idx + 1) as u64)
        }
        k if k == process::FD_SYS => {
            let data = sys_content(entry.sock as u8);
            write_stat(buf, data.len(), 0o100444, false, 600 + entry.sock as u64)
        }
        k if k == process::FD_DIR => {
            write_stat(buf, 4096, 0o040755, true, 100 + entry.sock as u64)
        }
        k if k == process::FD_FB0 => write_stat(buf, 0, 0o020600, false, 301),
        k if k == process::FD_DRI => {
            // fstat do card0/renderD128: rdev certo p/ cada no
            // (226:0 vs 226:128) — o libdrm usa o rdev p/ achar o device.
            if crate::drm::file_is_render(entry.sock as usize) {
                write_stat_rdev(buf, 0, 0o020660, 306, 0xE280)
            } else {
                write_stat_rdev(buf, 0, 0o020660, 305, 0xE200)
            }
        }
        k if k == process::FD_TTY => write_stat(buf, 0, 0o020600, false, 302),
        k if k == process::FD_INPUT_EVENT0 => write_stat(buf, 0, 0o020600, false, 303),
        k if k == process::FD_INPUT_EVENT2 => write_stat(buf, 0, 0o020600, false, 307),
        k if k == process::FD_PTY_MASTER => write_stat_rdev(buf, 0, 0o020666, 304, 0x0502),
        k if k == process::FD_PTY_SLAVE => write_stat_rdev(buf, 0, 0o020600, 310, 0x0503),
        k if k == process::FD_SOCKET => write_stat(buf, 0, 0o140777, false, 600),
        k if k == process::FD_MEMPOOL => {
            let sz = match crate::anon::memfd_info(entry.sock as usize) {
                Some((_, s)) => s,
                None => return errno(-9),
            };
            write_stat(buf, sz, 0o100644, false, 700)
        }
        k if k == process::FD_TMP => {
            let idx = entry.sock as usize;
            let size = crate::tmpfs::tmp_len(idx);
            write_stat(buf, size, 0o100644, false, 500 + idx as u64)
        }
        k if k == process::FD_NULL => write_stat_rdev(buf, 0, 0o020666, 300, 0x0103),
        _ => write_stat(buf, 0, 0o020600, false, 800),
    }
}

// --- openat ---

/// Abre um no do VFS (openat). `flags` no formato Linux.
fn open_node(node: VfsNode, flags: usize) -> u64 {
    let acc = flags & O_ACCMODE;
    let want_write = acc == O_WRONLY || acc == O_RDWR;
    let want_create = flags & O_CREAT != 0;
    let want_trunc = flags & O_TRUNC != 0;
    match node {
        VfsNode::File(i) => {
            if flags & O_DIRECTORY != 0 {
                return errno(-20); // ENOTDIR
            }
            if want_write || want_create || want_trunc {
                return errno(-30); // EROFS (FS somente-leitura)
            }
            match unsafe { process::fd_alloc(process::FD_FILE as u8, i as u16) } {
                Some(fd) => fd as u64,
                None => errno(-24),
            }
        }
        VfsNode::SysFile(i) => {
            // /sys: somente leitura (fopen do libdrm).
            if flags & O_DIRECTORY != 0 {
                return errno(-20); // ENOTDIR
            }
            if want_write || want_create || want_trunc {
                return errno(-30); // EROFS
            }
            match unsafe { process::fd_alloc(process::FD_SYS as u8, i as u16) } {
                Some(fd) => fd as u64,
                None => errno(-24),
            }
        }
        VfsNode::Dir(d) => {
            if want_write {
                return errno(-21); // EISDIR
            }
            match unsafe { process::fd_alloc(process::FD_DIR as u8, d as u16) } {
                Some(fd) => fd as u64,
                None => errno(-24),
            }
        }
        VfsNode::DevNull => match unsafe { process::fd_alloc(process::FD_NULL as u8, 0) } {
            Some(fd) => fd as u64,
            None => errno(-24),
        },
        VfsNode::DevTty0 => match unsafe { process::fd_alloc(process::FD_TTY as u8, 0) } {
            Some(fd) => fd as u64,
            None => errno(-24),
        },
        VfsNode::DevFb0 => match unsafe { process::fd_alloc(process::FD_FB0 as u8, 0) } {
            Some(fd) => fd as u64,
            None => errno(-24),
        },
        VfsNode::DevDri => {
            // open("/dev/dri/card0"): aloca um slot de arquivo DRM; o
            // contexto virgl nasce no primeiro RESOURCE_CREATE.
            match crate::drm::file_open() {
                Some(slot) => {
                    match unsafe {
                        process::fd_alloc(process::FD_DRI as u8, slot as u16)
                    } {
                        Some(fd) => fd as u64,
                        None => {
                            crate::drm::file_close(slot);
                            errno(-24)
                        }
                    }
                }
                None => errno(-24),
            }
        }
        VfsNode::DevDriRender => {
            // open("/dev/dri/renderD128"): mesmo DRM, no de render.
            match crate::drm::file_open_render() {
                Some(slot) => {
                    match unsafe {
                        process::fd_alloc(process::FD_DRI as u8, slot as u16)
                    } {
                        Some(fd) => fd as u64,
                        None => {
                            crate::drm::file_close(slot);
                            errno(-24)
                        }
                    }
                }
                None => errno(-24),
            }
        }
        VfsNode::DevInputEvent0 => {
            match unsafe { process::fd_alloc(process::FD_INPUT_EVENT0 as u8, 0) } {
                Some(fd) => fd as u64,
                None => errno(-24),
            }
        }
        VfsNode::DevInputEvent1 => {
            match unsafe { process::fd_alloc(process::FD_INPUT_EVENT2 as u8, 0) } {
                Some(fd) => fd as u64,
                None => errno(-24),
            }
        }
        VfsNode::DevTty => {
            // /dev/tty: dup do terminal do processo (fd 0). É o suficiente
            // p/ tcgetattr/tcsetpgrp/read/write de quem abre o tty.
            match unsafe { process::fd_dup(0) } {
                Some(fd) => fd as u64,
                None => errno(-6), // ENXIO
            }
        }
        VfsNode::DevPtmx => {
            // open("/dev/ptmx"): cria um par pty novo; retorna o fd
            // master (o slave e /dev/pts/N, N = numero do pty).
            match crate::pty::pty_create() {
                Some((master_ep, _slave_ep, _num)) => {
                    match unsafe {
                        process::fd_alloc(process::FD_PTY_MASTER as u8, master_ep as u16)
                    } {
                        Some(fd) => {
                            // O endpoint nasceu com o pin do pty; o fd
                            // precisa da referencia dele (fechar o fd
                            // nao pode matar o par pty).
                            crate::socket::add_ref(master_ep);
                            // Master nasce non-blocking: o terminal-emulador
                            // (st) multiplexa com select e faz read em loop
                            // ate -1; um read blocking no fim do loop trava
                            // o processo inteiro (teclas param de chegar).
                            // Quem quiser blocking limpa com fcntl.
                            unsafe {
                                process::fd_set_nonblock(fd, true);
                            }
                            fd as u64
                        }
                        None => {
                            crate::pty::pty_destroy_by_master(master_ep);
                            errno(-24)
                        }
                    }
                }
                None => errno(-24),
            }
        }
        VfsNode::DevPts(n) => {
            // open("/dev/pts/N"): retorna o fd slave do pty N.
            match crate::pty::pty_slave_ep(n) {
                Some(slave_ep) => {
                    match unsafe {
                        process::fd_alloc(process::FD_PTY_SLAVE as u8, slave_ep as u16)
                    } {
                        Some(fd) => {
                            // Referencia do fd ao endpoint (o pty ja tem
                            // o pin dele).
                            crate::socket::add_ref(slave_ep);
                            fd as u64
                        }
                        None => errno(-24),
                    }
                }
                None => errno(-2),
            }
        }
        VfsNode::ProcSelfExe => {
            // Abrir /proc/self/exe = abrir o executavel do processo.
            let mut p = [0u8; 256];
            let n = node_abs_path(node, &mut p);
            if n == 0 {
                return errno(-2);
            }
            let s = match core::str::from_utf8(&p[..n]) {
                Ok(s) => s,
                Err(_) => return errno(-2),
            };
            open_node(resolve_path(s, true), flags)
        }
        VfsNode::Link(_) => errno(-2), // nao deveria chegar aqui (segue)
        VfsNode::NotFound => {
            if want_create || want_write {
                errno(-30) // EROFS: nao se cria nada no FS somente-leitura
            } else {
                errno(-2)
            }
        }
    }
}

/// Abre (ou cria) um arquivo em /tmp/ (tmpfs em RAM).
/// `name` e o resto do caminho apos "/tmp/".
fn open_tmp(name: &str, flags: usize) -> u64 {
    let b = name.as_bytes();
    if b.is_empty() || b.len() > crate::tmpfs::TMP_MAX_NAME {
        return errno(-2);
    }
    if flags & O_DIRECTORY != 0 {
        return errno(-20); // ENOTDIR
    }
    let acc = flags & O_ACCMODE;
    let _ = acc;
    if let Some(idx) = crate::tmpfs::tmp_lookup(b) {
        if flags & O_TRUNC != 0 {
            crate::tmpfs::tmp_truncate(idx);
        }
        return match unsafe { process::fd_alloc(process::FD_TMP as u8, idx as u16) } {
            Some(fd) => fd as u64,
            None => errno(-24),
        };
    }
    if flags & O_CREAT == 0 {
        return errno(-2); // ENOENT
    }
    match crate::tmpfs::tmp_create(b) {
        Some(idx) => match unsafe { process::fd_alloc(process::FD_TMP as u8, idx as u16) } {
            Some(fd) => fd as u64,
            None => errno(-24),
        },
        None => errno(-28), // ENOSPC
    }
}

/// openat(dirfd, path, flags, mode). dirfd = AT_FDCWD (-100) ou um
/// fd de diretorio (FD_DIR). Caminhos relativos usam o cwd do PCB.
pub(crate) fn do_openat(dirfd: usize, path_addr: usize, flags: usize) -> u64 {
    let path = match syscall::user_path_str(path_addr) {
        Some(p) => p,
        None => return errno(-14),
    };
    // /tmp/ e gravavel (tmpfs em RAM): o X server cria o lock
    // /tmp/.tX0-lock e o diretorio de socket /tmp/.X11-unix/.
    if path.as_bytes().first() == Some(&b'/') && path.starts_with("/tmp/") {
        return open_tmp(&path[5..], flags);
    }
    // /home/user/ tem overlay gravavel (tmpfs em RAM) por cima do FS
    // read-only: o tipsh cria o ~/.tipshrc no primeiro boot. O nome no
    // tmpfs e o caminho inteiro sem a '/' inicial, p/ nao colidir com
    // os nomes de /tmp.
    if path.as_bytes().first() == Some(&b'/') && path.starts_with("/home/user/") {
        let name = &path[1..];
        if crate::tmpfs::tmp_lookup(name.as_bytes()).is_some() || flags & O_CREAT != 0 {
            return open_tmp(name, flags);
        }
    }
    if path == "/tmp" {
        // Abrir /tmp como diretorio: FD_DIR com o indice do /tmp
        // (18), p/ operacoes relativas contra o fd (openat/mkdirat/
        // fstatat) resolverem p/ /tmp/ e nao p/ / (era sock=0, raiz).
        if flags & O_ACCMODE != 0 {
            return errno(-21);
        }
        return match unsafe { process::fd_alloc(process::FD_DIR as u8, 18) } {
            Some(fd) => fd as u64,
            None => errno(-24),
        };
    }
    let resolved = if path.as_bytes().first() == Some(&b'/') || dirfd == AT_FDCWD {
        resolve_path(path, flags & O_NOFOLLOW == 0)
    } else {
        // dirfd relativo: base = diretorio do fd.
        let entry = match unsafe { process::fd_get(dirfd) } {
            Some(e) => e,
            None => return errno(-9),
        };
        if entry.kind as usize != process::FD_DIR {
            return errno(-20); // ENOTDIR
        }
        let base = dir_path(entry.sock as u8);
        let mut joined = [0u8; 256];
        let b = base.as_bytes();
        let p = path.as_bytes();
        let n = core::cmp::min(b.len() + 1 + p.len(), 255);
        joined[..b.len()].copy_from_slice(b);
        joined[b.len()] = b'/';
        joined[b.len() + 1..n].copy_from_slice(&p[..n - b.len() - 1]);
        let s = match core::str::from_utf8(&joined[..n]) {
            Ok(s) => s,
            Err(_) => return errno(-2),
        };
        resolve_path(s, flags & O_NOFOLLOW == 0)
    };
    let fd = open_node(resolved, flags);
    // O_NONBLOCK do open vale para QUALQUER tipo de fd. O st abre o master
    // do pty (e talvez o event0) com O_NONBLOCK; ignorar isso deixava o fd
    // blocking e o read do master travava o terminal depois da 1a tecla.
    if (fd as i64) >= 0 && flags & O_NONBLOCK != 0 {
        unsafe {
            process::fd_set_nonblock(fd as usize, true);
        }
    }
    fd
}

/// getdents64(fd, buf, count): lista um diretorio aberto.
/// O `off` do fd guarda o indice da proxima entrada (nao bytes).
fn do_getdents64(fd: usize, buf: usize, count: usize) -> u64 {
    let entry = match unsafe { process::fd_get(fd) } {
        Some(e) => e,
        None => return errno(-9),
    };
    if entry.kind as usize != process::FD_DIR {
        return errno(-20); // ENOTDIR
    }
    if count == 0 {
        return 0;
    }
    if !syscall::user_range_ok(buf, count) {
        return errno(-14);
    }
    let mut names: [&'static str; 128] = [""; 128];
    let mut types: [u8; 128] = [0; 128];
    let mut inos: [u64; 128] = [0; 128];
    let n = dir_entries(entry.sock as u8, &mut names, &mut types, &mut inos);
    let mut written = 0usize;
    let mut idx = entry.off as usize;
    while idx < n {
        let name = names[idx].as_bytes();
        // reclen = 19 + nome + NUL, alinhado para 8.
        let reclen = (19 + name.len() + 1 + 7) & !7;
        if written + reclen > count {
            break;
        }
        let base = buf + written;
        w64(base, 0, inos[idx]); // d_ino
        w64(base, 8, (written + reclen) as u64); // d_off (proxima)
        w16(base, 16, reclen as u16); // d_reclen
        w8(base, 18, types[idx]); // d_type
        w_bytes(base, 19, name);
        w8(base, 19 + name.len(), 0);
        written += reclen;
        idx += 1;
    }
    unsafe {
        let pcb = process::current_pcb_pub();
        if !pcb.is_null() {
            (*pcb).fds[fd].off = idx as u32;
        }
    }
    written as u64
}

// --- ioctl: TTY fake + framebuffer ---

/// ioctl Linux. TCGETS/TIOCGWINSZ usam um termios/winsize falsos mas
/// plausiveis (o `sh` do BusyBox decide o modo interativo por eles);
/// TCSETS/TIOCSPGRP sao aceitos e ignorados (nao ha TTY de verdade —
/// o stdin e canonico no kernel, ver syscall::do_read).
fn do_ioctl_linux(fd: usize, cmd: usize, arg: usize) -> u64 {
    // O request do ioctl e um `unsigned int` de 32 bits (ABI Linux):
    // o wrapper ioctl() do musl faz movslq (estende com sinal) no
    // request, entao um comando com o bit 31 ligado (ex.: TIOCGPTN
    // 0x80045430) chega aqui como 0xffffffff80045430. Comparar o cmd
    // de 64 bits com as constantes de 32 bits falharia (bug real:
    // openpty() do musl -> ENOTTY, e o st morria). Mascara p/ 32 bits
    // na entrada — vale p/ todos os ioctls abaixo (pty, fb, drm, tty).
    let cmd = cmd as u32 as usize;
    let entry = match unsafe { process::fd_get(fd) } {
        Some(e) => e,
        None => {
            if fd > 2 {
                return errno(-9);
            }
            // stdin/stdout/stderr (fd 0..2) nao tem entrada na tabela.
            return ioctl_tty(fd, cmd, arg);
        }
    };
    // FIONBIO (0x5421): liga/desliga O_NONBLOCK em QUALQUER fd. Antes só
    // valia p/ socket; o st usa no master do pty e, sem isso, o read dele
    // ficava blocking e travava o terminal (sem processar mais teclas).
    if cmd == 0x5421 {
        if arg == 0 || !syscall::user_range_ok(arg, 4) {
            return errno(-14);
        }
        let on = unsafe { *(arg as *const u32) } != 0;
        unsafe {
            process::fd_set_nonblock(fd, on);
        }
        return 0;
    }
    if entry.kind as usize == process::FD_FB0 {
        return ioctl_fb_linux(fd, cmd, arg);
    }
    if entry.kind as usize == process::FD_DRI {
        return crate::drm::ioctl_drm(entry.sock as usize, cmd, arg);
    }
    // evdev (/dev/input/event0 = teclado, event1 = mouse): o KDrive
    // exige EVIOCGRAB + EVIOCGBIT na habilitacao (ver kernel::input).
    if entry.kind as usize == process::FD_INPUT_EVENT0 {
        return crate::input::ioctl(crate::input::DEV_KBD, cmd, arg);
    }
    if entry.kind as usize == process::FD_INPUT_EVENT2 {
        return crate::input::ioctl(crate::input::DEV_MOUSE, cmd, arg);
    }
    // FIONBIO (0x5421): poe/tira O_NONBLOCK num socket. O libxtrans do
    // X usa p/ os sockets dos clientes; sem isso o read bloqueava para
    // sempre e o servidor nao aceitava novos clientes (2026-12-04).
    if entry.kind as usize == process::FD_SOCKET && cmd == 0x5421 {
        if arg == 0 || !syscall::user_range_ok(arg, 4) {
            return errno(-14);
        }
        let on = unsafe { *(arg as *const u32) } != 0;
        unsafe { process::fd_set_nonblock(fd, on); }
        return 0;
    }
    if entry.kind as usize == process::FD_TTY {
        return ioctl_vt_linux(cmd, arg);
    }
    if entry.kind as usize == process::FD_PTY_MASTER {
        return ioctl_pty_master(entry.sock as usize, cmd, arg);
    }
    if entry.kind as usize == process::FD_PTY_SLAVE {
        return ioctl_pty_slave(entry.sock as usize, cmd, arg);
    }
    if fd <= 2 || entry.kind as usize == process::FD_FILE {
        return ioctl_tty(fd, cmd, arg);
    }
    errno(-25) // ENOTTY
}

/// ioctls do pty master (/dev/ptmx): TIOCGPTN (numero) e TIOCSPTLCK
/// (unlock, no-op). O musl `openpty()` usa os dois.
fn ioctl_pty_master(master_ep: usize, cmd: usize, arg: usize) -> u64 {
    const TIOCGPTN: usize = 0x80045430;
    const TIOCSPTLCK: usize = 0x40045431;
    const TIOCGWINSZ: usize = 0x5413;
    const TIOCSWINSZ: usize = 0x5414;
    const TIOCGPGRP: usize = 0x540F;
    const TIOCSPGRP: usize = 0x5410;
    const TCGETS: usize = 0x5401;
    const TCSETS: usize = 0x5402;
    const TCSETSW: usize = 0x5403;
    const TCSETSF: usize = 0x5404;
    const FIONREAD: usize = 0x541B;
    const TCFLSH: usize = 0x540B;
    match cmd {
        TIOCGPTN => {
            let n = match crate::pty::pty_num_for_master(master_ep) {
                Some(n) => n,
                None => return errno(-6),
            };
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                w32(arg, 0, n as u32);
            }
            0
        }
        TIOCSPTLCK => 0, // unlock: o pty ja nasce desbloqueado
        // O st poe o tamanho da janela do terminal no master
        // (ttyresize); o shell le no slave via TIOCGWINSZ.
        TIOCSWINSZ => {
            if arg != 0 && syscall::user_range_ok(arg, 8) {
                crate::pty::pty_set_winsize(master_ep, r16(arg, 0), r16(arg, 2));
            }
            0
        }
        TIOCGWINSZ => {
            if arg != 0 && syscall::user_range_ok(arg, 8) {
                let (rows, cols) = crate::pty::pty_winsize(master_ep);
                w16(arg, 0, rows);
                w16(arg, 2, cols);
                w16(arg, 4, 0);
                w16(arg, 6, 0);
            }
            0
        }
        // O st tambem faz tcgetattr/tcsetattr no MASTER (o Linux aceita).
        TCGETS => {
            fill_termios(arg, master_ep);
            0
        }
        TCSETS | TCSETSW | TCSETSF => {
            apply_termios(arg, master_ep);
            0
        }
        // Grupo de processos em primeiro plano (job control): guarda o
        // pid que o shell/terminal setar e devolve no TIOCGPGRP.
        // Adoção: sem sessão/controlling-terminal, o grupo começa 0 e o
        // ash faz `while (tcgetpgrp != getpgrp) kill(SIGTTIN)` para
        // sempre (o kernel não entrega o sinal). O primeiro processo
        // que pergunta vira o foreground (equivale ao TIOCSCTTY).
        TIOCGPGRP => {
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                let mut pid = crate::pty::pty_fg_pid(master_ep);
                if pid == 0 {
                    pid = crate::process::current_pid();
                    crate::pty::pty_set_fg_pid(master_ep, pid);
                }
                w32(arg, 0, pid as u32);
            }
            0
        }
        TIOCSPGRP => {
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                crate::pty::pty_set_fg_pid(master_ep, r32(arg, 0) as usize);
            }
            0
        }
        // Nao rastreamos bytes pendentes: 0 (nada a ler) e seguro.
        FIONREAD => {
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                w32(arg, 0, 0);
            }
            0
        }
        TCFLSH => 0,
        _ => errno(-25),
    }
}

/// struct termios (60 bytes) do pty: o guardado pela disciplina de
/// linha (iflag/oflag/lflag/cc). Usado pelo TCGETS tanto no slave
/// quanto no master (o st le os dois).
fn fill_termios(arg: usize, ep: usize) {
    if arg == 0 || !syscall::user_range_ok(arg, 60) {
        return;
    }
    for i in 0..60 {
        w8(arg, i, 0);
    }
    let (iflag, oflag, lflag, cc) = crate::pty::pty_termios(ep);
    w32(arg, 0, iflag); // c_iflag
    w32(arg, 4, oflag); // c_oflag
    w32(arg, 8, 0x1CB); // c_cflag = CS8|CREAD|B38400
    w32(arg, 12, lflag); // c_lflag
    w8(arg, 16, 0); // c_line
    // c_cc (19 bytes no Linux x86-64): VINTR..VEOL2.
    for i in 0..19 {
        w8(arg, 17 + i, cc[i]);
    }
}

/// Aplica um TCSETS: guarda iflag/oflag/lflag/c_cc no pty. É o que faz o
/// modo raw de editores (vi, less) e o no-echo de senha funcionarem.
fn apply_termios(arg: usize, ep: usize) {
    if arg == 0 || !syscall::user_range_ok(arg, 36) {
        return;
    }
    let iflag = r32(arg, 0);
    let oflag = r32(arg, 4);
    let lflag = r32(arg, 12);
    let mut cc = [0u8; 32];
    for i in 0..19 {
        cc[i] = unsafe { *((arg + 17 + i) as *const u8) };
    }
    crate::pty::pty_set_termios(ep, iflag, oflag, lflag, &cc);
}

/// ioctls do pty slave (/dev/pts/N): TIOCSCTTY (no-op), TCGETS/TCSETS
/// (termios padrao). O ash faz TCGETS p/ ler a disciplina de linha.
fn ioctl_pty_slave(slave_ep: usize, cmd: usize, arg: usize) -> u64 {
    const TIOCSCTTY: usize = 0x540E;
    const TCGETS: usize = 0x5401;
    const TCSETS: usize = 0x5402;
    const TCSETSW: usize = 0x5403;
    const TCSETSF: usize = 0x5404;
    const TIOCGWINSZ: usize = 0x5413;
    const TIOCSWINSZ: usize = 0x5414;
    const TIOCGPGRP: usize = 0x540F;
    const TIOCSPGRP: usize = 0x5410;
    const FIONREAD: usize = 0x541B;
    const TCFLSH: usize = 0x540B;
    match cmd {
        // Controlling terminal: sem sessões de verdade, mas o caller
        // vira o grupo em primeiro plano (o ash espera isso do tty).
        TIOCSCTTY => {
            crate::pty::pty_set_fg_pid(slave_ep, crate::process::current_pid());
            0
        }
        TIOCGPGRP => {
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                let mut pid = crate::pty::pty_fg_pid(slave_ep);
                if pid == 0 {
                    pid = crate::process::current_pid();
                    crate::pty::pty_set_fg_pid(slave_ep, pid);
                }
                w32(arg, 0, pid as u32);
            }
            0
        }
        TIOCSPGRP => {
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                crate::pty::pty_set_fg_pid(slave_ep, r32(arg, 0) as usize);
            }
            0
        }
        FIONREAD => {
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                w32(arg, 0, 0);
            }
            0
        }
        TCFLSH => 0,
        TCGETS => {
            fill_termios(arg, slave_ep);
            0
        }
        TCSETS | TCSETSW | TCSETSF => {
            // Guarda o termios inteiro: o ash muda o lflag (modo raw do
            // editor de linha) e o oflag (ONLCR da saida).
            apply_termios(arg, slave_ep);
            0
        }
        TIOCGWINSZ => {
            // struct winsize (8 bytes): o tamanho posto pelo st no
            // master via TIOCSWINSZ (default 24x80).
            if arg != 0 && syscall::user_range_ok(arg, 8) {
                let (rows, cols) = crate::pty::pty_winsize(slave_ep);
                w16(arg, 0, rows); // ws_row
                w16(arg, 2, cols); // ws_col
                w16(arg, 4, 0);
                w16(arg, 6, 0);
            }
            0
        }
        TIOCSWINSZ => {
            if arg != 0 && syscall::user_range_ok(arg, 8) {
                crate::pty::pty_set_winsize(slave_ep, r16(arg, 0), r16(arg, 2));
            }
            0
        }
        _ => errno(-25),
    }
}

/// ioctls de terminal virtual (/dev/tty0) para o Xfbdev.
/// So ha um VT (o nosso, sempre ativo); tudo e no-op de sucesso,
/// exceto as leituras que devolvem um valor plausivel.
fn ioctl_vt_linux(cmd: usize, arg: usize) -> u64 {
    // VT_* (linux/vt.h) e KD_* (linux/kd.h).
    const VT_OPENQRY: usize = 0x5600;
    const VT_GETMODE: usize = 0x5601;
    const VT_SETMODE: usize = 0x5602;
    const VT_GETSTATE: usize = 0x5603;
    const VT_ACTIVATE: usize = 0x5606;
    const VT_WAITACTIVE: usize = 0x5607;
    const VT_DISALLOCATE: usize = 0x5608;
    const VT_RELDISP: usize = 0x5605;
    const KDSETMODE: usize = 0x4B3A;
    const KDGETMODE: usize = 0x4B3B;
    const KDGKBMODE: usize = 0x4B44;
    const KDSKBMODE: usize = 0x4B45;
    const KDGKBTYPE: usize = 0x4B33;
    const TIOCGWINSZ: usize = 0x5413;
    match cmd {
        VT_OPENQRY => {
            // Devolve um VT livre (o 1) no inteiro apontado por arg.
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                w32(arg, 0, 1);
            }
            0
        }
        VT_GETMODE => {
            // struct vt_mode { mode(1), waitv(1), relsig(2), acqsig(2), frsig(2) }.
            // mode = VT_AUTO (0): o kernel gerencia a troca.
            if arg != 0 && syscall::user_range_ok(arg, 12) {
                w32(arg, 0, 0); // mode=VT_AUTO, waitv=0
                w32(arg, 4, 0); // relsig=0
                w32(arg, 8, 0); // acqsig/frsig=0
            }
            0
        }
        VT_GETSTATE => {
            // struct vt_stat { v_active(2), v_signal(2), v_state(2) }.
            // VT 1 ativo.
            if arg != 0 && syscall::user_range_ok(arg, 6) {
                w16(arg, 0, 1); // v_active=1
                w16(arg, 2, 0);
                w16(arg, 4, 0);
            }
            0
        }
        VT_SETMODE | VT_ACTIVATE | VT_WAITACTIVE | VT_DISALLOCATE | VT_RELDISP
        | KDSETMODE | KDSKBMODE => 0, // no-op: um so VT, sempre ativo
        KDGETMODE => {
            // KD_TEXT (0): o X depois poe KD_GRAPHICS via KDSETMODE.
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                w32(arg, 0, 0);
            }
            0
        }
        KDGKBMODE => {
            // K_RAW (0) p/ o X ler o teclado cru.
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                w32(arg, 0, 0);
            }
            0
        }
        KDGKBTYPE => {
            // KB_101 (2): teclado padrao.
            if arg != 0 && syscall::user_range_ok(arg, 4) {
                w32(arg, 0, 2);
            }
            0
        }
        TIOCGWINSZ => {
            // struct winsize { ws_row, ws_col, ws_xpixel, ws_ypixel }.
            if arg != 0 && syscall::user_range_ok(arg, 8) {
                w16(arg, 0, 50);
                w16(arg, 2, 160);
                w16(arg, 4, 1280);
                w16(arg, 6, 800);
            }
            0
        }
        _ => {
            // TCGETS/TCSETS e outros ioctls de tty: o fake termios.
            ioctl_tty(0, cmd, arg)
        }
    }
}

/// ioctl Linux do framebuffer (/dev/fb0).
///
/// ATENCAO: os numeros colidem com os ioctls NATIVOS do ORRA
/// (FB_INFO nativo = 0x4600, FB_FLUSH nativo = 0x4601), mas os layouts
/// sao DIFERENTES. O caminho nativo (int 0x80 -> syscall::do_ioctl)
/// mantem o FbInfo do ORRA (addr/width/height/pitch/size, 24 bytes).
/// O caminho Linux (syscall -> aqui) implementa os ioctls padrao do
/// Linux, que o Xfbdev (xorg-server 1.19.6) usa:
///   FBIOGET_VSCREENINFO = 0x4600 -> fb_var_screeninfo (160 bytes)
///   FBIOPUT_VSCREENINFO = 0x4601 -> aceita (nao muda o modo; o fb e
///     fixo em 1280x800 ou 1024x768 pela Fase 4)
///   FBIOGET_FSCREENINFO = 0x4602 -> fb_fix_screeninfo (80 bytes)
///   FBIOGETCMAP/FBIOPUTCMAP = 0x4604/0x4605 -> aceita (TrueColor 32bpp
///     nao usa paleta)
///   FBIOPAN_DISPLAY = 0x4606, FBIOBLANK = 0x4611 -> aceita, ignora.
/// Layouts verificados no host com /tmp/fblayout.c (linux/fb.h):
///   fb_fix_screeninfo = 80 bytes (id@0, smem_start@16, smem_len@24,
///     type@28, visual@36, line_length@48, mmio_start@56, accel@68)
///   fb_var_screeninfo = 160 bytes (xres@0, yres@4, xres_virtual@8,
///     yres_virtual@12, bits_per_pixel@24, grayscale@28, red@32,
///     green@44, blue@56, transp@68, nonstd@80, activate@84,
///     height@88, width@92, pixclock@100, left_margin@104,
///     hsync_len@120, vsync_len@124, sync@128, vmode@132, rotate@136)
/// O fb e B8G8R8A8 (32bpp): red off 16, green off 8, blue off 0,
/// transp off 24, todos com length 8.
fn ioctl_fb_linux(_fd: usize, cmd: usize, arg: usize) -> u64 {
    let info = crate::drivers::vesa::info();
    if info.width == 0 || info.height == 0 {
        return errno(-5); // EIO: fb nao pronto
    }
    match cmd {
        0x4600 => {
            // FBIOGET_VSCREENINFO
            if !syscall::user_range_ok(arg, 160) {
                return errno(-14);
            }
            write_var_screeninfo(arg, &info);
            0
        }
        0x4601 => {
            // FBIOPUT_VSCREENINFO: aceita o modo pedido (nao muda o fb,
            // que e fixo). Le e valida minimamente: se o pedido for
            // 32bpp e a resolucao for a atual, OK; senao, tambem OK
            // (o Xfbdev re-le com GET e usa o que o kernel devolve).
            // Flush aqui tambem: o KDrive fbdev NAO emite FBIOPAN_DISPLAY
            // (confirmado por grep no xorg-server 1.19.6 — o unico ioctl
            // de fb que ele emite no mode-set e este), entao sem flush
            // neste ponto o conteudo desenhado depois nunca chegaria ao
            // host. Sozinho nao basta (roda antes da pintura), por isso
            // ha tambem o flush periodico no init_thread (main.rs).
            if !syscall::user_range_ok(arg, 160) {
                return errno(-14);
            }
            let _ = crate::drivers::vesa::flush();
            0
        }
        0x4602 => {
            // FBIOGET_FSCREENINFO
            if !syscall::user_range_ok(arg, 80) {
                return errno(-14);
            }
            write_fix_screeninfo(arg, &info);
            0
        }
        0x4604 | 0x4605 | 0x4611 => 0, // cmap/blank: aceita
        0x4606 => {
            // FBIOPAN_DISPLAY: o fbdev sinaliza que o conteudo mudou.
            // Dispara o flush do virtio-gpu (TRANSFER+FLUSH), senao o
            // QEMU nao atualiza o scanout e a tela fica com o conteudo
            // antigo (o Xfbdev escreve no fb via mmap e nao tem outro
            // jeito de avisar o display).
            let _ = crate::drivers::vesa::flush();
            0
        }
        _ => errno(-25), // ENOTTY
    }
}

fn write_bitfield(addr: usize, off: usize, bit_off: u32, len: u32) {
    w32(addr, off, bit_off);
    w32(addr, off + 4, len);
    w32(addr, off + 8, 0); // msb_right
}

fn write_var_screeninfo(arg: usize, info: &crate::drivers::vesa::FbInfo) {
    // Zera os 160 bytes primeiro (reserved, etc.).
    unsafe { core::ptr::write_bytes(arg as *mut u8, 0, 160) };
    w32(arg, 0, info.width); // xres
    w32(arg, 4, info.height); // yres
    w32(arg, 8, info.width); // xres_virtual
    w32(arg, 12, info.height); // yres_virtual
    w32(arg, 16, 0); // xoffset
    w32(arg, 20, 0); // yoffset
    w32(arg, 24, 32); // bits_per_pixel
    w32(arg, 28, 0); // grayscale
    write_bitfield(arg, 32, 16, 8); // red
    write_bitfield(arg, 44, 8, 8); // green
    write_bitfield(arg, 56, 0, 8); // blue
    write_bitfield(arg, 68, 24, 8); // transp
    w32(arg, 80, 0); // nonstd
    w32(arg, 84, 0); // activate = FB_ACTIVATE_NOW
    w32(arg, 88, 190); // height (mm, ~1280x800)
    w32(arg, 92, 300); // width (mm)
    w32(arg, 96, 0); // accel_flags
    w32(arg, 100, 11976); // pixclock (ps, ~83.5 MHz p/ 1280x800@60)
    w32(arg, 104, 64); // left_margin
    w32(arg, 108, 64); // right_margin
    w32(arg, 112, 16); // upper_margin
    w32(arg, 116, 16); // lower_margin
    w32(arg, 120, 128); // hsync_len
    w32(arg, 124, 8); // vsync_len
    w32(arg, 128, 0); // sync
    w32(arg, 132, 0); // vmode = FB_VMODE_NONINTERLACED
    w32(arg, 136, 0); // rotate
    w32(arg, 140, 0); // colorspace
}

fn write_fix_screeninfo(arg: usize, info: &crate::drivers::vesa::FbInfo) {
    unsafe { core::ptr::write_bytes(arg as *mut u8, 0, 80) };
    // id[16] = "ORRAFB"
    let id = b"ORRAFB";
    unsafe {
        core::ptr::copy_nonoverlapping(id.as_ptr(), arg as *mut u8, id.len());
    }
    w64(arg, 16, info.addr); // smem_start
    w32(arg, 24, info.size); // smem_len
    w32(arg, 28, 0); // type = FB_TYPE_PACKED_PIXELS
    w32(arg, 32, 0); // type_aux
    w32(arg, 36, 2); // visual = FB_VISUAL_TRUECOLOR
    w16(arg, 40, 0); // xpanstep
    w16(arg, 42, 0); // ypanstep
    w16(arg, 44, 0); // ywrapstep
    w32(arg, 48, info.pitch); // line_length
    w64(arg, 56, 0); // mmio_start
    w32(arg, 64, 0); // mmio_len
    w32(arg, 68, 0); // accel = FB_ACCEL_NONE
    w16(arg, 72, 0); // capabilities
}

pub(crate) fn ioctl_tty(_fd: usize, cmd: usize, arg: usize) -> u64 {
    match cmd {
        0x5401 => {
            // TCGETS: struct termios (60 bytes, offsets verificados no host).
            // O ash do BusyBox usa-o para decidir o modo interativo.
            // Devolve o lflag ATUAL (o TCSETS o altera) — sem isso o
            // ash não percebe que entrou em modo raw.
            if !syscall::user_range_ok(arg, 60) {
                return errno(-14);
            }
            w32(arg, 0, 0x502); // c_iflag: BRKINT|ICRNL|IXON
            w32(arg, 4, 0x5); // c_oflag: OPOST|ONLCR
            w32(arg, 8, 0xBF); // c_cflag: B38400|CS8|CREAD
            w32(arg, 12, crate::tty::lflag()); // c_lflag: atual (TCSETS)
            w8(arg, 16, 0); // c_line
            // c_cc[32]: VINTR=3, VQUIT=28, VERASE=127, VKILL=21, VEOF=4, VMIN=1.
            for i in 0..32 {
                w8(arg, 17 + i, 0);
            }
            w8(arg, 17 + 0, 3); // VINTR
            w8(arg, 17 + 1, 28); // VQUIT
            w8(arg, 17 + 2, 127); // VERASE
            w8(arg, 17 + 3, 21); // VKILL
            w8(arg, 17 + 4, 4); // VEOF
            w8(arg, 17 + 6, 1); // VMIN
            w32(arg, 52, 38400); // c_ispeed
            w32(arg, 56, 38400); // c_ospeed
            0
        }
        0x5413 => {
            // TIOCGWINSZ: {rows=25, cols=80, xpixel=0, ypixel=0}.
            if !syscall::user_range_ok(arg, 8) {
                return errno(-14);
            }
            w16(arg, 0, 25);
            w16(arg, 2, 80);
            w16(arg, 4, 0);
            w16(arg, 6, 0);
            0
        }
        0x5402 | 0x5403 | 0x5404 => {
            // TCSETS/TCSETSW/TCSETSF: lê o lflag do termios do
            // usuário (offset 12) e o aplica no TTY (tty.rs). É o
            // que põe o stdin em modo raw (ICANON limpo) para o
            // line editing do ash — sem isso o `sh` interativo não
            // lê byte a byte. TCSETSF também descarta a entrada
            // pendente (flush do buffer canônico: não há o que
            // descartar aqui — o buffer é drenado pelo read).
            if !syscall::user_range_ok(arg, 60) {
                return errno(-14);
            }
            crate::tty::set_lflag(r32(arg, 12));
            0
        }
        0x540E => 0,                   // TIOCSPGRP: aceito
        0x540F => {
            // TIOCGPGRP: devolve o pid do processo.
            if !syscall::user_range_ok(arg, 4) {
                return errno(-14);
            }
            w32(arg, 0, process::current_pid() as u32);
            0
        }
        0x541B => {
            // FIONREAD: bytes disponiveis no stdin (0 ou 1).
            if !syscall::user_range_ok(arg, 4) {
                return errno(-14);
            }
            w32(arg, 0, if keyboard::keyboard_available() { 1 } else { 0 });
            0
        }
        _ => errno(-25), // ENOTTY
    }
}

// --- readv/writev, pread/pwrite, sendfile ---

fn do_readv(fd: usize, iov_addr: usize, iovcnt: usize) -> u64 {
    if iovcnt == 0 || iovcnt > 16 {
        return errno(-22);
    }
    if !syscall::user_range_ok(iov_addr, iovcnt * 16) {
        return errno(-14);
    }
    let mut total = 0usize;
    for i in 0..iovcnt {
        let base = match syscall::user_ptr_read(iov_addr + i * 16) {
            Some(b) => b,
            None => return errno(-14),
        };
        let len = match syscall::user_ptr_read(iov_addr + i * 16 + 8) {
            Some(l) => l,
            None => return errno(-14),
        };
        if len == 0 {
            continue;
        }
        let n = syscall::do_read(fd, base, len);
        if n as isize <= 0 && (n as i64) < 0 {
            if total > 0 {
                break;
            }
            return n as u64;
        }
        total += n;
        if n < len {
            break;
        }
    }
    total as u64
}

fn do_writev(fd: usize, iov_addr: usize, iovcnt: usize) -> u64 {
    if iovcnt == 0 || iovcnt > 16 {
        return errno(-22);
    }
    if !syscall::user_range_ok(iov_addr, iovcnt * 16) {
        return errno(-14);
    }
    let mut total = 0usize;
    for i in 0..iovcnt {
        let base = match syscall::user_ptr_read(iov_addr + i * 16) {
            Some(b) => b,
            None => return errno(-14),
        };
        let len = match syscall::user_ptr_read(iov_addr + i * 16 + 8) {
            Some(l) => l,
            None => return errno(-14),
        };
        if len == 0 {
            continue;
        }
        let n = syscall::do_write(fd, base, len);
        if (n as i64) < 0 {
            if total > 0 {
                break;
            }
            return n as u64;
        }
        total += n;
        if n < len {
            break;
        }
    }
    total as u64
}

/// pread/pwrite: posiciona com lseek, opera, restaura o offset.
fn do_pread_pwrite(fd: usize, buf: usize, count: usize, off: usize, is_write: bool) -> u64 {
    let entry = match unsafe { process::fd_get(fd) } {
        Some(e) => e,
        None => return errno(-9),
    };
    if entry.kind as usize != process::FD_FILE && entry.kind as usize != process::FD_MEMPOOL {
        return errno(-29); // ESPIPE
    }
    let saved = entry.off as usize;
    let pos = syscall::do_lseek(fd, off, 0);
    if (pos as i64) < 0 {
        return pos as u64;
    }
    let n = if is_write {
        syscall::do_write(fd, buf, count)
    } else {
        syscall::do_read(fd, buf, count)
    };
    let _ = syscall::do_lseek(fd, saved, 0);
    n as u64
}

fn do_sendfile(out_fd: usize, in_fd: usize, offset_addr: usize, count: usize) -> u64 {
    // Buffer de 512 bytes (era 4096): o do_read chamado abaixo tambem
    // tinha um buffer de 4096 na stack — os dois juntos estouravam a
    // stack de kernel de 8 KB (mesma classe do bug do ptyio, 2026-12-04).
    let mut buf = [0u8; 512];
    let mut total = 0usize;
    let mut off: Option<usize> = None;
    if offset_addr != 0 {
        if !syscall::user_range_ok(offset_addr, 8) {
            return errno(-14);
        }
        off = Some(unsafe { *(offset_addr as *const usize) });
    }
    while total < count {
        let want = core::cmp::min(512, count - total);
        let n = match off {
            Some(o) => {
                let r = do_pread_pwrite(in_fd, buf.as_mut_ptr() as usize, want, o + total, false);
                r as usize
            }
            None => syscall::do_read(in_fd, buf.as_mut_ptr() as usize, want),
        };
        if (n as i64) <= 0 {
            break;
        }
        let w = syscall::do_write(out_fd, buf.as_ptr() as usize, n);
        if (w as i64) <= 0 {
            break;
        }
        total += w;
        if w < n {
            break;
        }
    }
    if let Some(o) = off {
        if total > 0 {
            unsafe {
                *(offset_addr as *mut usize) = o + total;
            }
        }
    }
    total as u64
}

// --- select/poll (via do_poll nativo) ---

fn fd_isset(set_addr: usize, fd: usize) -> bool {
    if set_addr == 0 || fd >= 1024 {
        return false;
    }
    let byte = unsafe { *((set_addr + fd / 8) as *const u8) };
    byte & (1u8 << (fd % 8)) != 0
}

fn fd_set_bit(set_addr: usize, fd: usize) {
    if set_addr == 0 || fd >= 1024 {
        return;
    }
    unsafe {
        let p = (set_addr + fd / 8) as *mut u8;
        *p |= 1u8 << (fd % 8);
    }
}

/// select(nfds, readfds, writefds, exceptfds, timeout_ms).
/// timeout_ms = usize::MAX significa "sem timeout" (limitado a 60 s).
fn do_select_linux(
    nfds: usize,
    readfds: usize,
    writefds: usize,
    exceptfds: usize,
    timeout_ms: usize,
) -> u64 {
    if nfds > 64 {
        return errno(-22);
    }
    if readfds != 0 && !syscall::user_range_ok(readfds, 128) {
        return errno(-14);
    }
    if writefds != 0 && !syscall::user_range_ok(writefds, 128) {
        return errno(-14);
    }
    if exceptfds != 0 && !syscall::user_range_ok(exceptfds, 128) {
        return errno(-14);
    }
    // pollfd {fd:i32, events:i16, revents:i16} na stack do kernel.
    let mut pfds: [u64; 64] = [0; 64];
    let mut n = 0usize;
    let mut want_w: [bool; 64] = [false; 64];
    let mut want_r: [bool; 64] = [false; 64];
    for fd in 0..nfds {
        let want_read = fd_isset(readfds, fd);
        let want_write = fd_isset(writefds, fd);
        if !want_read && !want_write {
            continue;
        }
        // BUG (2026-12-04, digitação no st): o events só tinha
        // POLLIN (1) — mesmo com o fd em writefds, o poll nunca
        // testava POLLOUT. O st, em ttywriteraw(), faz pselect com
        // o pty master em readfds E writefds esperando ele ficar
        // gravável; sem POLLOUT o pselect voltava sempre 0 e o st
        // girava para sempre sem escrever as teclas. Agora o events
        // leva POLLIN (se em readfds) e/ou POLLOUT (se em writefds).
        let mut ev: u64 = 0;
        if want_read {
            ev |= 1; // POLLIN
        }
        if want_write {
            ev |= 4; // POLLOUT
        }
        pfds[n] = (fd as u64) | (ev << 32);
        want_r[n] = want_read;
        want_w[n] = want_write;
        n += 1;
    }
    let ms = if timeout_ms == usize::MAX {
        60000
    } else {
        core::cmp::min(timeout_ms, 60000)
    };
    let ready = if n > 0 {
        syscall::do_poll(pfds.as_ptr() as usize, n, ms)
    } else if ms > 0 {
        // Nada para vigiar: so espera o timeout.
        for _ in 0..(ms / 10 + 1) {
            unsafe {
                process::scheduler();
            }
        }
        0
    } else {
        0
    };
    // Reconstrói os fd_sets com os fds prontos.
    if readfds != 0 {
        for i in 0..128 {
            unsafe {
                *((readfds + i) as *mut u8) = 0;
            }
        }
    }
    if writefds != 0 {
        for i in 0..128 {
            unsafe {
                *((writefds + i) as *mut u8) = 0;
            }
        }
    }
    if exceptfds != 0 {
        for i in 0..128 {
            unsafe {
                *((exceptfds + i) as *mut u8) = 0;
            }
        }
    }
    let mut count = 0usize;
    for i in 0..n {
        let fd = (pfds[i] & 0xFFFF_FFFF) as usize;
        let revents = ((pfds[i] >> 48) & 0xFFFF) as u16;
        // BUG (2026-12-04): o ramo antigo testava fd_isset(writefds)
        // DEPOIS de zerar o writefds (sempre falso) e só tratava o
        // caso write-only — um fd em readfds E writefds nunca tinha
        // o bit de escrita restaurado, mesmo com POLLOUT no revents.
        // Agora usa os flags salvos (want_r/want_w) e conta o fd uma
        // só vez, pronto p/ leitura e/ou escrita.
        let mut ready = false;
        if want_r[i] && (revents & 1) != 0 {
            fd_set_bit(readfds, fd);
            ready = true;
        }
        if want_w[i] && (revents & 4) != 0 {
            fd_set_bit(writefds, fd);
            ready = true;
        }
        if want_w[i] && !want_r[i] {
            // Escrita pura: pronto se o fd for valido (comportamento
            // antigo — o poll nao reporta POLLOUT p/ fd nao-socket).
            if unsafe { process::fd_get(fd) }.is_some() {
                fd_set_bit(writefds, fd);
                ready = true;
            }
        }
        if ready {
            count += 1;
        }
    }
    let _ = ready;
    count as u64
}

/// rt_sigreturn (caminho `syscall`): restaura o contexto salvo no frame de
/// sinal e faz o stub do sysret voltar pro contexto interrompido. Devolve o
/// RAX salvo (vira o rax do sysret).
fn do_sigreturn_linux() -> u64 {
    let rsp = crate::syscall::linux_user_rsp();
    if !syscall::user_range_ok(rsp, crate::process::SIG_CTX_WORDS * 8) {
        return errno(-14);
    }
    unsafe {
        let ctx = rsp as *const usize;
        let lf = star::linux_frame.as_mut_ptr();
        for i in 0..15 {
            *lf.add(i) = *ctx.add(i);
        }
        star::set_sigreturn_target(*ctx.add(15), *ctx.add(18), *ctx.add(17));
        let pcb = process::current_pcb_pub();
        if !pcb.is_null() {
            (*pcb).sig_blocked = *ctx.add(20);
        }
        *ctx.add(14) as u64
    }
}

// --- processos: fork/clone/execve (Linux) ---

/// fork/clone/vfork pelo caminho `syscall`: usa o frame salvo pelo
/// stub (star::linux_frame) e o contexto de retorno (star::user_ret_ctx).
fn do_fork_linux(child_stack: Option<usize>) -> u64 {
    let frame = unsafe { &*star::user_frame() };
    let ctx = star::user_ret_ctx();
    // fork/vfork: espaço de endereço novo (cópia profunda das tabelas).
    match unsafe { process::fork_current(frame, &ctx, child_stack, false) } {
        0 => errno(-12),
        pid => pid as u64,
    }
}

/// clone de thread real (CLONE_VM, ex.: pthread_create): a1=flags,
/// a2=stack, a3=parent_tidptr, a4=tls, a5=child_tidptr.
fn do_clone_thread(flags: usize, stack: usize, parent_tidptr: usize, tls: usize, child_tidptr: usize) -> u64 {
    let frame = unsafe { &*star::user_frame() };
    let ctx = star::user_ret_ctx();
    let st = if stack != 0 { Some(stack) } else { None };
    match unsafe {
        process::fork_thread(frame, &ctx, st, tls, parent_tidptr, child_tidptr, flags)
    } {
        0 => errno(-12),
        pid => pid as u64,
    }
}

/// execve Linux: resolve links (/bin/sh -> /bin/busybox), carrega o
/// ELF e registra o alvo para o stub fazer sysret para ele.
/// Retorna 0 em sucesso (nunca observado — o processo recomeça).
fn do_execve_linux(path_addr: usize, argv_addr: usize, envp_addr: usize) -> u64 {
    let path = match syscall::user_path_str(path_addr) {
        Some(p) => p,
        None => return errno(-14),
    };
    let node = resolve_path(path, true);
    let mut ap = [0u8; 256];
    let n = node_abs_path(node, &mut ap);
    if n == 0 {
        return errno(-2);
    }
    let apath = match core::str::from_utf8(&ap[..n]) {
        Ok(s) => s,
        Err(_) => return errno(-2),
    };
    let (argv, argc) = match syscall::copy_user_vec(argv_addr, 0) {
        Some(t) => t,
        None => return errno(-14),
    };
    let (envp, envc) = match syscall::copy_user_vec(envp_addr, 1) {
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
    let (entry, rsp) = match syscall::execve_load(apath, &argv_refs[..argc], &envp_refs[..envc]) {
        Some(t) => t,
        None => return errno(-2),
    };
    star::set_execve_target(entry, rsp);
    0
}

/// execveat(dirfd, path, argv, envp, flags): resolve o caminho
/// (relativo ao dirfd/cwd) e executa como o execve.
fn do_execveat_linux(
    dirfd: usize,
    path_addr: usize,
    argv_addr: usize,
    envp_addr: usize,
    flags: usize,
) -> u64 {
    if flags & 0x1000 != 0 {
        return errno(-38); // AT_EMPTY_PATH: nao suportado
    }
    let path = match syscall::user_path_str(path_addr) {
        Some(p) => p,
        None => return errno(-14),
    };
    let abs_path: [u8; 256];
    let abs_len: usize;
    let mut tmp = [0u8; 256];
    if path.as_bytes().first() == Some(&b'/') || dirfd == AT_FDCWD {
        let b = path.as_bytes();
        let n = core::cmp::min(b.len(), 255);
        tmp[..n].copy_from_slice(&b[..n]);
        abs_len = n;
    } else {
        let entry = match unsafe { process::fd_get(dirfd) } {
            Some(e) => e,
            None => return errno(-9),
        };
        if entry.kind as usize != process::FD_DIR {
            return errno(-20);
        }
        let base = dir_path(entry.sock as u8);
        let b = base.as_bytes();
        let p = path.as_bytes();
        let n = core::cmp::min(b.len() + 1 + p.len(), 255);
        tmp[..b.len()].copy_from_slice(b);
        tmp[b.len()] = b'/';
        tmp[b.len() + 1..n].copy_from_slice(&p[..n - b.len() - 1]);
        abs_len = n;
    }
    abs_path = tmp;
    let s = match core::str::from_utf8(&abs_path[..abs_len]) {
        Ok(s) => s,
        Err(_) => return errno(-2),
    };
    // Reaproveita o execve: escreve o caminho absoluto num buffer
    // estatico e chama o helper com o endereco dele. Como o helper le
    // o caminho do userland, usamos o buffer do proprio syscall.rs
    // (user_path_str) — mais simples: chama a logica direta aqui.
    let node = resolve_path(s, true);
    let mut ap = [0u8; 256];
    let n = node_abs_path(node, &mut ap);
    if n == 0 {
        return errno(-2);
    }
    let apath = match core::str::from_utf8(&ap[..n]) {
        Ok(s) => s,
        Err(_) => return errno(-2),
    };
    let (argv, argc) = match syscall::copy_user_vec(argv_addr, 0) {
        Some(t) => t,
        None => return errno(-14),
    };
    let (envp, envc) = match syscall::copy_user_vec(envp_addr, 1) {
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
    let (entry, rsp) = match syscall::execve_load(apath, &argv_refs[..argc], &envp_refs[..envc]) {
        Some(t) => t,
        None => return errno(-2),
    };
    star::set_execve_target(entry, rsp);
    0
}

// --- getrandom (xorshift, sem RNG de hardware) ---

static mut RNG_STATE: u64 = 0x9E3779B97F4A7C15;

fn do_getrandom(buf: usize, len: usize) -> u64 {
    if len == 0 {
        return 0;
    }
    if len > 4096 || !syscall::user_range_ok(buf, len) {
        return errno(-14);
    }
    unsafe {
        if RNG_STATE == 0 {
            RNG_STATE = 0x9E3779B97F4A7C15;
        }
        for i in 0..len {
            // xorshift64*.
            let mut x = RNG_STATE;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            RNG_STATE = x;
            let byte = (x.wrapping_mul(0x2545F4914F6CDD1D) >> 56) as u8;
            *((buf + i) as *mut u8) = byte;
        }
    }
    len as u64
}

// --- statx (256 bytes) ---

/// chmod(path, mode): em /tmp/ atualiza o modo do diretorio
/// registrado (o X precisa do 01777 em /tmp/.X11-unix); fora de
/// /tmp/ e no-op de sucesso (o FS e somente-leitura, mas o chmod e
/// best-effort p/ a maioria dos programas). Retorna 0.
fn do_chmod_path(path: &str, mode: u32) -> u64 {
    if let Some(name) = path.strip_prefix("/tmp/") {
        if !name.is_empty() {
            crate::tmpfs::tmp_chmod_dir(name.as_bytes(), mode);
        }
        return 0;
    }
    if path == "/tmp" {
        return 0;
    }
    0
}

pub(crate) fn do_statx(dirfd: usize, path_addr: usize, flags: usize, buf: usize) -> u64 {
    let _ = dirfd;
    let _ = flags;
    let path = match syscall::user_path_str(path_addr) {
        Some(p) => p,
        None => return errno(-14),
    };
    if !syscall::user_range_ok(buf, 256) {
        return errno(-14);
    }
    // /tmp/ (tmpfs): diretorios criados por mkdir() (ex.: .X11-unix,
    // modo 01777) e arquivos do tmpfs. O statx do musl cai aqui; sem
    // isso o X via o diretorio com modo errado / ENOENT e imprimia
    // o erro do _XSERVTransmkdir a cada boot (2026-12-04).
    if path == "/tmp" {
        let (size, mode, ino, is_dir) = (4096usize, 0o040755u32, 400u64, true);
        for i in 0..256 {
            w8(buf, i, 0);
        }
        w32(buf, 0, 0x7FF);
        w32(buf, 4, 4096);
        w32(buf, 16, if is_dir { 2 } else { 1 });
        w32(buf, 20, 0);
        w32(buf, 24, 0);
        w16(buf, 28, mode as u16);
        w64(buf, 32, ino);
        w64(buf, 40, size as u64);
        w64(buf, 48, ((size + 511) / 512) as u64);
        return 0;
    }
    if let Some(name) = path.strip_prefix("/tmp/") {
        if let Some(mode) = crate::tmpfs::tmp_lookup_dir(name.as_bytes()) {
            let m = 0o040000 | 0o1000 | (mode & 0o777);
            for i in 0..256 {
                w8(buf, i, 0);
            }
            w32(buf, 0, 0x7FF);
            w32(buf, 4, 4096);
            w32(buf, 16, 2);
            w32(buf, 20, 0);
            w32(buf, 24, 0);
            w16(buf, 28, m as u16);
            w64(buf, 32, 600);
            w64(buf, 40, 4096);
            w64(buf, 48, 8);
            return 0;
        }
        if let Some(idx) = crate::tmpfs::tmp_lookup(name.as_bytes()) {
            let size = crate::tmpfs::tmp_len(idx);
            for i in 0..256 {
                w8(buf, i, 0);
            }
            w32(buf, 0, 0x7FF);
            w32(buf, 4, 4096);
            w32(buf, 16, 1);
            w32(buf, 20, 0);
            w32(buf, 24, 0);
            w16(buf, 28, 0o100644);
            w64(buf, 32, 500 + idx as u64);
            w64(buf, 40, size as u64);
            w64(buf, 48, ((size + 511) / 512) as u64);
            return 0;
        }
        return errno(-2);
    }
    let node = resolve_path(path, true);
    let (size, mode, ino, is_dir) = match node {
        VfsNode::File(i) => {
            let f = &initramfs::FILES[i];
            let mode = if f.path.ends_with(".elf") { 0o100755 } else { 0o100644 };
            (f.data.len(), mode, (i + 1) as u64, false)
        }
        VfsNode::Dir(d) => (4096, 0o040755, 100 + d as u64, true),
        VfsNode::DevNull => (0, 0o020666, 300, false),
        VfsNode::DevFb0 => (0, 0o020600, 301, false),
        VfsNode::DevDri => (0, 0o020660, 305, false),
        VfsNode::DevDriRender => (0, 0o020660, 306, false),
        VfsNode::SysFile(i) => {
            let data = sys_content(i);
            (data.len(), 0o100444, 600 + i as u64, false)
        }
        VfsNode::DevTty0 => (0, 0o020600, 302, false),
        VfsNode::DevTty => (0, 0o020666, 303, false),
        VfsNode::DevInputEvent0 => (0, 0o020600, 303, false),
        VfsNode::DevInputEvent1 => (0, 0o020600, 307, false),
        VfsNode::DevPtmx => (0, 0o020666, 304, false),
        VfsNode::DevPts(n) => (0, 0o020600, 310 + n as u64, false),
        VfsNode::ProcSelfExe => (0, 0o100755, 1, false),
        VfsNode::Link(i) => (initramfs::LINKS[i].1.len(), 0o120777, 200 + i as u64, false),
        VfsNode::NotFound => return errno(-2),
    };
    let _ = is_dir;
    for i in 0..256 {
        w8(buf, i, 0);
    }
    w32(buf, 0, 0x7FF); // stx_mask: STATX_BASIC_STATS
    w32(buf, 4, 4096); // stx_blksize
    w32(buf, 16, if is_dir { 2 } else { 1 }); // stx_nlink
    w32(buf, 20, 0); // uid
    w32(buf, 24, 0); // gid
    w16(buf, 28, mode as u16);
    w64(buf, 32, ino);
    w64(buf, 40, size as u64);
    w64(buf, 48, ((size + 511) / 512) as u64);
    0
}

// --- caminho absoluto (para chdir) ---

fn make_absolute(path: &str, out: &mut [u8; 256]) -> usize {
    let mut abs = [0u8; 256];
    let abs_len;
    if path.as_bytes().first() == Some(&b'/') {
        let b = path.as_bytes();
        let n = core::cmp::min(b.len(), 255);
        abs[..n].copy_from_slice(&b[..n]);
        abs_len = n;
    } else {
        unsafe {
            let pcb = process::current_pcb_pub();
            if pcb.is_null() {
                return 0;
            }
            let cwd = core::slice::from_raw_parts((*pcb).cwd.as_ptr(), (*pcb).cwd_len);
            let mut n = 0;
            abs[..cwd.len()].copy_from_slice(cwd);
            n += cwd.len();
            if n == 0 || abs[n - 1] != b'/' {
                abs[n] = b'/';
                n += 1;
            }
            let b = path.as_bytes();
            let take = core::cmp::min(b.len(), 255 - n);
            abs[n..n + take].copy_from_slice(&b[..take]);
            abs_len = n + take;
        }
    }
    let n = normalize_path(&abs[..abs_len], out);
    if n == 0 && abs_len <= 1 {
        // "/": normaliza para "/" (len 1).
        out[0] = b'/';
        return 1;
    }
    n
}

// --- dispatcher Linux ---

/// Anel das ultimas syscalls Linux (pid, num, a1): para identificar
/// qual syscall um processo fazia quando o frame de outro foi
/// corrompido (crash xstart 2026-12-04). Despejado no handler de
/// FRAME-CORRUPT. Barato: 1 store por syscall.
static mut SYSCALL_RING: [(usize, u64, u64); 64] = [(0, 0, 0); 64];
static mut SYSCALL_RING_IDX: usize = 0;

pub fn dump_syscall_ring() {
    unsafe {
        crate::serial_write_str("SYSCALL-RING (pid num a1):\n");
        let mut k = 0;
        while k < 32 {
            let idx = (SYSCALL_RING_IDX + 64 - 32 + k) % 64;
            let (pid, num, a1) = SYSCALL_RING[idx];
            if pid != 0 {
                crate::serial_write_str("  pid=");
                crate::serial_write_num(pid);
                crate::serial_write_str(" num=");
                crate::serial_write_num(num as usize);
                crate::serial_write_str(" a1=0x");
                crate::serial_write_hex(a1 as usize);
                crate::serial_write_str("\n");
            }
            k += 1;
        }
    }
}

/// Dispatcher das syscalls Linux (chamado por star.rs).
/// Argumentos: (num, rdi, rsi, rdx, r10, r8, r9). Retorno: 0..=2^63-1
/// em sucesso, ou -errno (como u64) em erro.
/// recvmsg/sendmsg (46/47): o libxtrans do X usa recvmsg p/ ler os
/// clientes (ele precisa de ancillary data p/ SCM_RIGHTS; aqui nao ha
/// dados ancilares — msg_controllen=0). Sem isso o servidor recebia
/// -ENOSYS no ReadRequestFromClient, fechava o cliente e o XOpenDisplay
/// falhava ("Failed to open the display", 2026-12-04). Le/escreve
/// DIRETO nos iovecs do usuario — NUNCA um buffer temporario grande na
/// stack de kernel (8 KB): um `[u8; 4096]` aqui estourou a stack e
/// corrompeu o frame do pid 5 (FRAME-CORRUPT, mesmo bug do tmp_link).
/// msghdr (x86-64): name@0, namelen@8, iov@16, iovlen@24, control@32,
/// controllen@40, flags@48.
fn do_recvmsg(fd: usize, msg: usize) -> u64 {
    if !syscall::user_range_ok(msg, 56) {
        return errno(-14);
    }
    let iov_ptr = r64(msg, 16) as usize;
    let iovlen = r64(msg, 24) as usize;
    if iovlen == 0 || iovlen > 16 {
        return errno(-22);
    }
    if !syscall::user_range_ok(iov_ptr, iovlen * 16) {
        return errno(-14);
    }
    // 1. Primeiro iovec: do_read bloqueante (cede ate haver dado ou o
    // peer morrer), lendo direto no buffer do usuario.
    let base0 = r64(iov_ptr, 0) as usize;
    let len0 = r64(iov_ptr, 8) as usize;
    if len0 == 0 {
        return 0;
    }
    if !syscall::user_range_ok(base0, len0) {
        return errno(-14);
    }
    let n0 = syscall::do_read(fd, base0, len0);
    if (n0 as i64) < 0 {
        return n0 as u64; // propaga -errno do do_read
    }
    let mut total = n0 as usize;
    // 2. Restante (resto do 1o iovec + demais iovecs): drena sem
    // bloquear o que ainda houver no buffer do socket. So p/ sockets.
    let sock = match unsafe { process::fd_get(fd) } {
        Some(e)
            if e.kind as usize == process::FD_SOCKET
                || e.kind as usize == process::FD_PTY_MASTER
                || e.kind as usize == process::FD_PTY_SLAVE =>
        {
            e.sock as usize
        }
        _ => {
            // Nao e socket: so o 1o read vale.
            w32(msg, 8, 0);
            w64(msg, 40, 0);
            w32(msg, 48, 0);
            return total as u64;
        }
    };
    // Termina o 1o iovec e os seguintes, sem bloquear.
    let mut i = 0usize;
    let mut off_in_iov = total; // ja lidos dentro do iovec i
    while i < iovlen {
        let base = r64(iov_ptr, i * 16) as usize;
        let len = r64(iov_ptr, i * 16 + 8) as usize;
        if off_in_iov >= len {
            i += 1;
            off_in_iov = 0;
            continue;
        }
        let want = len - off_in_iov;
        if !syscall::user_range_ok(base + off_in_iov, want) {
            return errno(-14);
        }
        let mut tmp = [0u8; 256];
        let chunk = core::cmp::min(want, 256);
        let got = crate::socket::read_from(sock, &mut tmp[..chunk]);
        if got == 0 {
            break; // sem mais dado em buffer; nao espera
        }
        unsafe {
            core::ptr::copy_nonoverlapping(
                tmp.as_ptr(),
                (base + off_in_iov) as *mut u8,
                got,
            );
        }
        total += got;
        off_in_iov += got;
    }
    // Sem endereco de origem (socket conectado) e sem ancillary data.
    w32(msg, 8, 0); // msg_namelen = 0
    w64(msg, 40, 0); // msg_controllen = 0
    w32(msg, 48, 0); // msg_flags = 0
    total as u64
}

fn do_sendmsg(fd: usize, msg: usize) -> u64 {
    if !syscall::user_range_ok(msg, 56) {
        return errno(-14);
    }
    let iov_ptr = r64(msg, 16) as usize;
    let iovlen = r64(msg, 24) as usize;
    if iovlen == 0 || iovlen > 16 {
        return errno(-22);
    }
    if !syscall::user_range_ok(iov_ptr, iovlen * 16) {
        return errno(-14);
    }
    // Escreve direto de cada iovec (do_write le do usuario); para no
    // primeiro write parcial (buffer cheio) e devolve o total.
    let mut total = 0usize;
    for i in 0..iovlen {
        let base = r64(iov_ptr, i * 16) as usize;
        let len = r64(iov_ptr, i * 16 + 8) as usize;
        if len == 0 {
            continue;
        }
        if !syscall::user_range_ok(base, len) {
            return errno(-14);
        }
        let n = syscall::do_write(fd, base, len);
        if (n as i64) < 0 {
            if total > 0 {
                return total as u64;
            }
            return n as u64; // propaga -errno
        }
        total += n as usize;
        if (n as usize) < len {
            break; // parcial: nao tenta os proximos iovecs
        }
    }
    total as u64
}

/// readlink(path, buf, bufsize): resolve sem seguir o link final.
/// Usado por readlink(89) e readlinkat(267). O musl usa o 89 para
/// `readlink()` (o 267 so aparece no `readlinkat()` direto) — sem o
/// 89 o libdrm falhava com -ENOSYS no `drmGetDevice2` (o
/// `get_subsystem_type` faz readlink de .../device/subsystem).
fn do_readlink(path: &str, buf: usize, bufsize: usize) -> u64 {
    let node = resolve_path(path, false);
    let target: &[u8] = match node {
        VfsNode::Link(i) => initramfs::LINKS[i].1.as_bytes(),
        VfsNode::ProcSelfExe => {
            let mut p = [0u8; 256];
            let n = node_abs_path(node, &mut p);
            if n == 0 {
                return errno(-2);
            }
            // O buffer estatico nao pode ser devolvido como slice;
            // copia direto e retorna.
            if !syscall::user_range_ok(buf, bufsize) {
                return errno(-14);
            }
            let take = core::cmp::min(n, bufsize);
            w_bytes(buf, 0, &p[..take]);
            return take as u64;
        }
        VfsNode::NotFound => return errno(-2),
        _ => return errno(-22), // EINVAL: nao e um link
    };
    if !syscall::user_range_ok(buf, bufsize) {
        return errno(-14);
    }
    let take = core::cmp::min(target.len(), bufsize);
    w_bytes(buf, 0, &target[..take]);
    take as u64
}

pub fn linux_syscall_dispatch(
    num: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
) -> u64 {
    unsafe {
        let i = SYSCALL_RING_IDX;
        SYSCALL_RING[i] = (crate::process::current_pid(), num, a1);
        SYSCALL_RING_IDX = (i + 1) % 64;
    }
    // Preempcao cooperativa + flush do fb (Fase 6): ver tick_hook().
    syscall::tick_hook();
    let a1 = a1 as usize;
    let a2 = a2 as usize;
    let a3 = a3 as usize;
    let a4 = a4 as usize;
    let a5 = a5 as usize;
    match num {
        0 => syscall::do_read(a1, a2, a3) as u64,
        1 => syscall::do_write(a1, a2, a3) as u64,
        2 => do_openat(AT_FDCWD, a1, a2),
        3 => syscall::do_close(a1) as u64,
        4 => {
            let path = match syscall::user_path_str(a1) {
                Some(p) => p,
                None => return errno(-14),
            };
            stat_path(path, a2, true)
        }
        5 => stat_fd(a1, a2),
        6 => {
            let path = match syscall::user_path_str(a1) {
                Some(p) => p,
                None => return errno(-14),
            };
            stat_path(path, a2, false)
        }
        7 => {
            // poll(fds, nfds, timeout_ms). timeout -1 = infinito.
            let r = syscall::do_poll(a1, a2, a3) as u64;
            r
        }
        8 => syscall::do_lseek(a1, a2, a3) as u64,
        9 => {
            // mmap(addr, len, prot, flags, fd, off).
            // MAP_FIXED e ignorado (o kernel escolhe o endereco);
            // fd -1 (usize::MAX) = anonimo, fd valido = mmap de arquivo.
            if a2 == 0 {
                return errno(-12);
            }
            syscall::do_mmap(a1, a2, a3, a4, a5, a6 as usize) as u64
        }
        10 => 0, // mprotect: nada a proteger (sem MMU por processo)
        11 => syscall::do_munmap(a1, a2) as u64,
        12 => syscall::do_brk(a1) as u64,
        13 => {
            // rt_sigaction(signum, act, oldact, sigsetsize). Agora guarda
            // de verdade: o kernel entrega sinais de excecao (2026-12-12).
            if a4 != 8 {
                return errno(-22);
            }
            syscall::do_sigaction(a1, a2, a3) as u64
        }
        14 => {
            // rt_sigprocmask(how, set, oldset, sigsetsize).
            if a4 != 8 {
                return errno(-22);
            }
            let pcb = unsafe { process::current_pcb_pub() };
            if pcb.is_null() {
                return errno(-9);
            }
            unsafe {
                if a3 != 0 {
                    if !syscall::user_range_ok(a3, 8) {
                        return errno(-14);
                    }
                    *(a3 as *mut u64) = (*pcb).sig_blocked as u64;
                }
                if a2 != 0 {
                    if !syscall::user_range_ok(a2, 8) {
                        return errno(-14);
                    }
                    let mask = *(a2 as *const u64) as usize;
                    if process::sig_mask(a1, mask) == usize::MAX {
                        return errno(-22);
                    }
                }
            }
            0
        }
        15 => do_sigreturn_linux(),
        16 => do_ioctl_linux(a1, a2, a3),
        17 => do_pread_pwrite(a1, a2, a3, a4, false),
        18 => do_pread_pwrite(a1, a2, a3, a4, true),
        19 => do_readv(a1, a2, a3),
        20 => do_writev(a1, a2, a3),
        21 => {
            // access(path, mode).
            let path = match syscall::user_path_str(a1) {
                Some(p) => p,
                None => return errno(-14),
            };
            let node = resolve_path(path, true);
            match node {
                VfsNode::NotFound => errno(-2),
                VfsNode::File(_) | VfsNode::Dir(_) | VfsNode::DevNull | VfsNode::DevFb0
                | VfsNode::DevTty0 | VfsNode::DevTty | VfsNode::DevInputEvent0 | VfsNode::DevInputEvent1 | VfsNode::DevPtmx
                | VfsNode::DevPts(_) | VfsNode::DevDri | VfsNode::DevDriRender
                | VfsNode::ProcSelfExe | VfsNode::SysFile(_) => {
                    if a2 & 2 != 0 {
                        // W_OK: FS somente-leitura (salvo /dev/null).
                        match node {
                            VfsNode::DevNull | VfsNode::DevFb0 | VfsNode::DevTty0
                            | VfsNode::DevTty | VfsNode::DevDri | VfsNode::DevDriRender => 0,
                            // /tmp é tmpfs gravável (o fvwm checa
                            // access(HOME, W_OK) no boot; sem isto ele
                            // reclamava "No write permissions", baka~).
                            VfsNode::Dir(18) => 0,
                            _ => errno(-30),
                        }
                    } else if a2 & 1 != 0 {
                        // X_OK: arquivo executavel. Antes era so o
                        // sufixo ".elf" no caminho — mas os modulos do
                        // fvwm (/usr/libexec/fvwm/2.6.9/FvwmIconMan, sem
                        // sufixo) e os binarios /bin/* tambem sao ELF e
                        // o fvwm procura modulos com access(X_OK). O
                        // teste certo e o magic ELF no conteudo (o
                        // execve do kernel tambem carrega por magic,
                        // nao por extensao).
                        match node {
                            VfsNode::Dir(_) => 0,
                            VfsNode::File(i) => {
                                let d = initramfs::FILES[i].data;
                                if d.len() >= 4
                                    && d[0] == 0x7f
                                    && d[1] == b'E'
                                    && d[2] == b'L'
                                    && d[3] == b'F'
                                {
                                    0
                                } else {
                                    errno(-13)
                                }
                            }
                            _ => errno(-13),
                        }
                    } else {
                        0
                    }
                }
                VfsNode::Link(_) => 0,
            }
        }
        22 => syscall::do_pipe(a1) as u64,
        23 => {
            // select(nfds, readfds, writefds, exceptfds, timeval*).
            let timeout_ms = if a5 == 0 {
                usize::MAX
            } else {
                if !syscall::user_range_ok(a5, 16) {
                    return errno(-14);
                }
                let sec = unsafe { *(a5 as *const i64) };
                let usec = unsafe { *(a5 as *const i64).add(1) };
                if sec < 0 {
                    return errno(-22);
                }
                let mut ms = (sec as usize).saturating_mul(1000) + (usec as usize) / 1000;
                if ms > 60000 {
                    ms = 60000;
                }
                ms
            };
            let r = do_select_linux(a1, a2, a3, a4, timeout_ms);
            r
        }
        24 => {
            syscall::do_yield();
            0
        }
        32 => syscall::do_dup(a1) as u64,
        33 => syscall::do_dup2(a1, a2) as u64,
        34 => {
            // pause: cede a CPU uma vez e retorna -EINTR.
            syscall::do_yield();
            errno(-4)
        }
        35 => {
            // nanosleep(req, rem): espera de verdade ate o deadline
            // (PIT 1000 Hz). Sem relogio retornava na hora e o X/
            // Openbox nunca viam o tempo avancar.
            match read_timespec_ns(a1) {
                Some(ns) => {
                    let deadline = crate::drivers::pit::now_ns().saturating_add(ns);
                    sleep_until_ns(deadline);
                    0
                }
                None => errno(-22),
            }
        }
        36 => {
            // getitimer(which, itimerval*): sem timers, devolve zeros.
            if a2 != 0 && syscall::user_range_ok(a2, 32) {
                for i in 0..32 {
                    w8(a2, i, 0);
                }
            }
            0
        }
        37 => 0, // alarm
        38 => 0, // setitimer: aceita e ignora (o Xt usa p/ timeouts)
        39 => process::current_tgid() as u64, // getpid (= tgid; p/ thread, o pid do lider)
        40 => do_sendfile(a1, a2, a3, a4),
        41 => {
            // socket(domain, type, protocol).
            if a1 != 1 {
                return errno(-97); // EAFNOSUPPORT (so AF_UNIX)
            }
            syscall::do_socket() as u64
        }
        42 => {
            // connect(fd, sockaddr*, addrlen).
            if a3 < 2 || !syscall::user_range_ok(a2, a3) {
                return errno(-22);
            }
            if unsafe { *(a2 as *const u16) } != 1 {
                return errno(-97);
            }
            let plen = core::cmp::min(a3 - 2, 107);
            let mut pbuf = [0u8; 108];
            let mut len = 0;
            if plen > 0 && unsafe { *((a2 + 2) as *const u8) } == 0 {
                // Socket ABSTRATO (mesmo encoding do bind: NUL inicial).
                pbuf[0] = 0;
                len = 1;
                for i in 1..plen {
                    pbuf[i] = unsafe { *((a2 + 2 + i) as *const u8) };
                    len += 1;
                }
            } else {
                for i in 0..plen {
                    let c = unsafe { *((a2 + 2 + i) as *const u8) };
                    if c == 0 {
                        break;
                    }
                    pbuf[i] = c;
                    len += 1;
                }
            }
            let entry = match unsafe { process::fd_get(a1) } {
                Some(e) => e,
                None => return errno(-9),
            };
            if entry.kind as usize != process::FD_SOCKET {
                return errno(-9);
            }
            let client_ep = entry.sock as usize;
            match crate::socket::connect(&pbuf[..len]) {
                Some(server_ep) => {
                    crate::socket::finish_connect(client_ep, server_ep);
                    0
                }
                None => errno(-111), // ECONNREFUSED
            }
        }
        43 => {
            // accept(fd, sockaddr*, addrlen*).
            let newfd = syscall::do_accept(a1);
            if (newfd as i64) < 0 {
                return newfd as u64;
            }
            if a2 != 0 && syscall::user_range_ok(a2, 2) {
                w16(a2, 0, 1); // AF_UNIX
                if a3 != 0 && syscall::user_range_ok(a3, 4) {
                    w32(a3, 0, 2);
                }
            }
            newfd as u64
        }
        44 => syscall::do_write(a1, a2, a3) as u64, // sendto (sem flags/destino)
        45 => syscall::do_read(a1, a2, a3) as u64,  // recvfrom
        46 => do_sendmsg(a1, a2),                    // sendmsg
        47 => do_recvmsg(a1, a2),                    // recvmsg
        48 => 0,                                     // shutdown
        49 => {
            // bind(fd, sockaddr*, addrlen).
            if a3 < 2 || !syscall::user_range_ok(a2, a3) {
                return errno(-22);
            }
            if unsafe { *(a2 as *const u16) } != 1 {
                return errno(-97);
            }
            let plen = core::cmp::min(a3 - 2, 107);
            let mut pbuf = [0u8; 108];
            let mut len = 0;
            if plen > 0 && unsafe { *((a2 + 2) as *const u8) } == 0 {
                // Socket ABSTRATO: sun_path comeca com NUL; o nome sao
                // os bytes apos o NUL, com tamanho addrlen-2 (nao e
                // NUL-terminado). O X usa p/ /tmp/.X11-unix/X0.
                // Guarda com o NUL inicial como marcador.
                pbuf[0] = 0;
                len = 1;
                for i in 1..plen {
                    pbuf[i] = unsafe { *((a2 + 2 + i) as *const u8) };
                    len += 1;
                }
            } else {
                for i in 0..plen {
                    let c = unsafe { *((a2 + 2 + i) as *const u8) };
                    if c == 0 {
                        break;
                    }
                    pbuf[i] = c;
                    len += 1;
                }
            }
            let entry = match unsafe { process::fd_get(a1) } {
                Some(e) => e,
                None => return errno(-9),
            };
            if entry.kind as usize != process::FD_SOCKET {
                return errno(-9);
            }
            if crate::socket::bind(entry.sock as usize, &pbuf[..len]) {
                0
            } else {
                errno(-98) // EADDRINUSE
            }
        }
        50 => {
            // listen(fd, backlog).
            let entry = match unsafe { process::fd_get(a1) } {
                Some(e) => e,
                None => return errno(-9),
            };
            if entry.kind as usize != process::FD_SOCKET {
                return errno(-9);
            }
            crate::socket::listen(entry.sock as usize);
            0
        }
        53 => syscall::do_socketpair(a1) as u64,
        54 => 0, // setsockopt
        55 => 0, // getsockopt
        56 => {
            // clone(flags, stack, parent_tidptr, tls, child_tidptr).
            // CLONE_VM sem CLONE_VFORK = thread real (pthread_create):
            // implementado (fork_thread) — o ORRA tem um so espaco de
            // endereco, entao a memoria ja e compartilhada; faltam so
            // TLS/tgid/clear_tid (2026-12-04: o pango do openbox cria
            // a thread '[pango] fontconfig' e sem ela o openbox aborta).
            // CLONE_VM|CLONE_VFORK = vfork (o musl usa p/ popen() e o sh
            // p/ rodar comandos): o filho execve/exit logo; tratar como
            // fork normal (copia o espaco de endereco — o filho nao
            // escreve na memoria do pai antes do exec, que e o uso do
            // popen/sh).
            // A stack do filho (a2) TEM que ser honrada: o __clone do musl
            // passa o arg do filho nela ([RSP] = arg, fn em r9); ignorar
            // a2 fazia o filho ler lixo como arg e o child() do
            // posix_spawn faultar em *(arg+0x98) (EXC vec=14 rip=0x40487b).
            if a1 & 0x100 != 0 && a1 & 0x4000 == 0 {
                return do_clone_thread(a1, a2, a3, a4, a5);
            }
            let st = if a2 != 0 { Some(a2) } else { None };
            do_fork_linux(st)
        }
        57 => do_fork_linux(None),
        58 => do_fork_linux(None), // vfork
        59 => do_execve_linux(a1, a2, a3),
        60 => syscall::do_exit(a1) as u64,
        61 => syscall::do_waitpid(a1, a2, a3) as u64,
        62 => {
            // kill(pid, sig).
            if a1 == 0 || a1 as u64 == process::current_pid() as u64 {
                0
            } else {
                errno(-3) // ESRCH
            }
        }
        63 => {
            // uname(buf): struct utsname (390 bytes).
            if !syscall::user_range_ok(a1, 390) {
                return errno(-14);
            }
            for i in 0..390 {
                w8(a1, i, 0);
            }
            let fields: [(&str, usize); 6] = [
                ("Linux", 0),
                ("ovsbos", 65),
                ("6.6.0-orra", 130),
                ("#1 ORRA SMP", 195),
                ("x86_64", 260),
                ("", 325),
            ];
            for (s, off) in fields {
                w_bytes(a1, off, s.as_bytes());
            }
            0
        }
        72 => {
            // fcntl(fd, cmd, arg).
            let entry = match unsafe { process::fd_get(a1) } {
                Some(e) => e,
                None => return errno(-9),
            };
            match a2 {
                0 | 1030 => match unsafe { process::fd_dup_min(a1, a3) } {
                    Some(fd) => fd as u64,
                    None => errno(-9),
                }, // F_DUPFD(_CLOEXEC)
                1 => 0,                                        // F_GETFD
                2 => 0,                                        // F_SETFD
                3 => {
                    // F_GETFL: modo de acesso + O_NONBLOCK se setado.
                    let base = match entry.kind as usize {
                        k if k == process::FD_FILE => 0,
                        k if k == process::FD_DIR => 0,
                        k if k == process::FD_FB0 => 2,
                        k if k == process::FD_DRI => 2,
                        k if k == process::FD_SOCKET => 2,
                        k if k == process::FD_MEMPOOL => 2,
                        k if k == process::FD_NULL => 2,
                        _ => 0,
                    };
                    if entry.spare & process::FD_NONBLOCK != 0 {
                        (base | 0x800) as u64 // O_NONBLOCK
                    } else {
                        base as u64
                    }
                }
                4 => {
                    // F_SETFL: honra O_NONBLOCK (0x800). Antes era no-op
                    // e o read de socket bloqueava para sempre — o X
                    // poe os sockets dos clientes em non-blocking e
                    // espera EAGAIN quando nao ha dado (2026-12-04).
                    let on = (a3 & 0x800) != 0;
                    unsafe { process::fd_set_nonblock(a1, on); }
                    0
                }
                5 | 6 | 7 => 0,   // F_GETLK/F_SETLK/F_SETLKW: sem locks
                _ => errno(-22), // EINVAL
            }
        }
        77 => syscall::do_ftruncate(a1, a2) as u64,
        79 => {
            // getcwd(buf, size).
            if !syscall::user_range_ok(a1, a2) {
                return errno(-14);
            }
            unsafe {
                let pcb = process::current_pcb_pub();
                if pcb.is_null() {
                    return errno(-2);
                }
                let cwd = core::slice::from_raw_parts((*pcb).cwd.as_ptr(), (*pcb).cwd_len);
                if a2 < cwd.len() + 1 {
                    return errno(-34); // ERANGE
                }
                w_bytes(a1, 0, cwd);
                w8(a1, cwd.len(), 0);
                (cwd.len() + 1) as u64
            }
        }
        80 => {
            // chdir(path).
            let path = match syscall::user_path_str(a1) {
                Some(p) => p,
                None => return errno(-14),
            };
            let node = resolve_path(path, true);
            match node {
                VfsNode::Dir(d) => {
                    let mut abs = [0u8; 256];
                    let n = make_absolute(dir_path(d), &mut abs);
                    unsafe {
                        let pcb = process::current_pcb_pub();
                        if pcb.is_null() {
                            return errno(-2);
                        }
                        core::ptr::copy_nonoverlapping(abs.as_ptr(), (*pcb).cwd.as_mut_ptr(), n);
                        (*pcb).cwd_len = n;
                    }
                    0
                }
                VfsNode::NotFound => errno(-2),
                _ => errno(-20), // ENOTDIR
            }
        }
        // Dono/grupo: FS single-user sem permissoes reais (mesma ideia
        // do setuid/setgid no-op). O grantpt() do xterm faz chown no
        // slave do pty; com ENOSYS ele caía no /dev/ptyxx legado e
        // desistia ("Cannot chown /dev/ttyxx").
        92 | 93 | 94 | 260 => 0, // chown/fchown/lchown/fchownat
        95 => 0o022, // umask: retorna a mascara antiga
        96 => {
            // gettimeofday(tv, tz): {0, 0} (sem relogio).
            if a1 != 0 {
                if !syscall::user_range_ok(a1, 16) {
                    return errno(-14);
                }
                w64(a1, 0, 0);
                w64(a1, 8, 0);
            }
            0
        }
        97 => {
            // getrlimit(resource, rlimit*).
            if !syscall::user_range_ok(a2, 16) {
                return errno(-14);
            }
            let (cur, max): (u64, u64) = match a1 {
                3 => (8 * 1024 * 1024, 8 * 1024 * 1024), // RLIMIT_STACK
                7 => (64, 64),                          // RLIMIT_NOFILE
                9 => (1 << 30, 1 << 30),                // RLIMIT_AS
                _ => (u64::MAX, u64::MAX),
            };
            w64(a2, 0, cur);
            w64(a2, 8, max);
            0
        }
        99 => {
            // sysinfo(info): struct sysinfo (112 bytes).
            if !syscall::user_range_ok(a1, 112) {
                return errno(-14);
            }
            for i in 0..112 {
                w8(a1, i, 0);
            }
            w64(a1, 32, 256 * 1024 * 1024); // totalram 256 MB
            w64(a1, 40, 200 * 1024 * 1024); // freeram 200 MB
            w64(a1, 80, 4); // procs
            w32(a1, 104, 1); // mem_unit
            0
        }
        100 => {
            // times(tms): {0,0,0,0}.
            if a1 != 0 {
                if !syscall::user_range_ok(a1, 32) {
                    return errno(-14);
                }
                for i in 0..32 {
                    w8(a1, i, 0);
                }
            }
            0
        }
        102 | 104 | 105 | 106 | 107 | 108 => 0, // getuid/getgid/setuid/setgid/geteuid/getegid — ORRA e single-user (root): setuid/setgid sao no-op que retornam 0. Sem isso, o filho do Popen() do X fazia _exit(127) (xkbcomp nunca rodava, "Failed to compile keymap", 2026-12-04).
        110 => {
            // getppid.
            unsafe {
                let pcb = process::current_pcb_pub();
                if pcb.is_null() {
                    0
                } else {
                    (*pcb).ppid as u64
                }
            }
        }
        // Grupos de processo: sem modelo de grupos, cada processo é o seu
        // (pid). setpgid aceita; o ash usa p/ habilitar job control no tty
        // ("sh: can't access tty" vinha do getpgrp sem implementação).
        109 => 0,                            // setpgid
        111 => process::current_pid() as u64, // getpgrp
        112 => process::current_pid() as u64, // setsid
        115 => 0,                              // getgroups
        116 => 0,                              // setgroups
        117 | 118 | 119 | 120 => 0, // setresuid/setresgid/getresuid/getresgid
        121 => process::current_pid() as u64, // getpgid
        124 => process::current_pid() as u64, // getsid
        137 | 138 => {
            // statfs / fstatfs: struct statfs (120 bytes), TMPFS_MAGIC.
            if !syscall::user_range_ok(a2, 120) {
                return errno(-14);
            }
            for i in 0..120 {
                w8(a2, i, 0);
            }
            w64(a2, 0, 0x01021994); // f_type TMPFS_MAGIC
            w64(a2, 8, 4096); // f_bsize
            w64(a2, 16, 8192); // f_blocks
            w64(a2, 24, 4096); // f_bfree
            w64(a2, 32, 4096); // f_bavail
            w64(a2, 40, 1024); // f_files
            w64(a2, 48, 512); // f_ffree
            w64(a2, 72, 4096); // f_frsize
            w64(a2, 80, 1); // f_flags: ST_RDONLY
            w64(a2, 64, 255); // f_namelen
            0
        }
        154 => 0, // setpgid
        157 => 0, // prctl
        158 => {
            // arch_prctl(code, addr).
            match a1 {
                ARCH_SET_FS => {
                    star::set_fs_base(a2);
                    unsafe {
                        let pcb = process::current_pcb_pub();
                        if !pcb.is_null() {
                            (*pcb).fs_base = a2;
                        }
                    }
                    0
                }
                ARCH_GET_FS => {
                    if a2 != 0 {
                        if !syscall::user_range_ok(a2, 8) {
                            return errno(-14);
                        }
                        unsafe {
                            *(a2 as *mut u64) = star::fs_base() as u64;
                        }
                    }
                    0
                }
                _ => errno(-22),
            }
        }
        159 => 0, // sched_setaffinity (aceito, 1 CPU)
        160 => 0, // sched_getaffinity (ver 204)
        161 => 0, // sched_setparam
        162 => 0, // sched_getparam
        163 => 0, // sched_setscheduler
        164 => 0, // sched_getscheduler
        165 => 99, // sched_get_priority_max
        166 => 1,  // sched_get_priority_min
        167 => {
            // sched_rr_get_interval(pid, ts).
            if a2 != 0 {
                if !syscall::user_range_ok(a2, 16) {
                    return errno(-14);
                }
                w64(a2, 0, 0);
                w64(a2, 8, 0);
            }
            0
        }
        169 => linux_reboot(a1, a2, a3), // reboot(2): desligar/reiniciar (Toca Desktop)
        186 => process::current_pid() as u64, // gettid (= pid, single-thread)
        187 => 0, // readahead
        188 => 0, // setxattr (ignorado)
        189 => 0, // lsetxattr
        190 => 0, // fsetxattr
        191 => 0, // getxattr
        192 => 0, // lgetxattr
        193 => 0, // fgetxattr
        194 => 0, // listxattr
        195 => 0, // llistxattr
        196 => 0, // flistxattr
        197 => 0, // removexattr
        198 => 0, // lremovexattr
        199 => 0, // fremovexattr
        201 => crate::drivers::pit::now_ns() / 1_000_000_000, // time: segundos desde o boot (sem RTC)
        202 => {
            // futex: WAIT bloqueia de verdade (fila em kernel/futex.rs) e
            // WAKE acorda. A mesma implementacao da ABI nativa (34).
            syscall::do_futex(a1, a2, a3, a4) as u64
        }
        203 => 0, // sched_setaffinity (duplicado, ver 159)
        204 => {
            // sched_getaffinity(pid, cpusetsize, mask): 1 CPU.
            if a3 != 0 {
                if !syscall::user_range_ok(a3, 8) {
                    return errno(-14);
                }
                w64(a3, 0, 1);
            }
            8
        }
        217 => do_getdents64(a1, a2, a3),
        218 => process::current_pid() as u64, // set_tid_address
        228 => {
            // clock_gettime(clockid, ts): relogio real (PIT 1000 Hz).
            // Sem RTC, REALTIME == MONOTONIC == BOOTTIME (desde o boot).
            // clockid invalido -> EINVAL.
            match a1 {
                0 | 1 | 7 => {
                    if !syscall::user_range_ok(a2, 16) {
                        return errno(-14);
                    }
                    let ns = crate::drivers::pit::now_ns();
                    w64(a2, 0, ns / 1_000_000_000);
                    w64(a2, 8, ns % 1_000_000_000);
                    0
                }
                _ => errno(-22),
            }
        }
        229 => {
            // clock_getres(clockid, res): {0, 1000000} (1 ms).
            if !syscall::user_range_ok(a2, 16) {
                return errno(-14);
            }
            w64(a2, 0, 0);
            w64(a2, 8, 1_000_000);
            0
        }
        230 => {
            // clock_nanosleep(clockid, flags, req, rem): espera ate o
            // deadline (absoluto se TIMER_ABSTIME, relativo se nao).
            match a1 {
                0 | 1 | 7 => {
                    let ns = match read_timespec_ns(a3) {
                        Some(ns) => ns,
                        None => return errno(-22),
                    };
                    let deadline = if a2 & 1 != 0 {
                        ns
                    } else {
                        crate::drivers::pit::now_ns().saturating_add(ns)
                    };
                    sleep_until_ns(deadline);
                    0
                }
                _ => errno(-22),
            }
        }
        231 => syscall::do_exit_group(a1) as u64, // exit_group
        213 => crate::epoll::epoll_create() as u64, // epoll_create
        232 => crate::epoll::epoll_wait(a1 as usize, a2 as usize, a3 as usize, a4 as usize) as u64, // epoll_wait
        233 => crate::epoll::epoll_ctl(a1 as usize, a2 as usize, a3 as usize, a4 as usize) as u64, // epoll_ctl
        291 => crate::epoll::epoll_create() as u64, // epoll_create1
        281 => crate::epoll::epoll_wait(a1 as usize, a2 as usize, a3 as usize, a4 as usize) as u64, // epoll_pwait (sem sigmask)
        292 => syscall::do_dup2(a1, a2) as u64, // dup3 (flags em a3 ignoradas: sem CLOEXEC)
        293 => syscall::do_pipe(a1) as u64, // pipe2 (flags em a2 ignoradas)
        // NOTA (2026-12-04): 292/293 estavam mapeados errado (epoll_ctl_old/
        // epoll_pwait) e o popen() do musl (que usa pipe2) falhava com
        // EINVAL — o Xfbdev nao conseguia rodar o xkbcomp e morria com
        // "Failed to compile keymap". Numeros certos (unistd_64.h):
        // 291=epoll_create1, 292=dup3, 293=pipe2, 294=inotify_init1.
        234 => {
            // tgkill(tgid, tid, sig).
            if a1 as u64 == process::current_pid() as u64 {
                0
            } else {
                errno(-3)
            }
        }
        257 => do_openat(a1, a2, a3),
        262 => {
            // newfstatat(dirfd, path, statbuf, flags).
            do_newfstatat(a2, a3, a4)
        }
        89 => {
            // readlink(path, buf, bufsize) — o musl usa o 89 para
            // readlink() (nao o 267); sem ele o libdrm dava -ENOSYS.
            // (87 e o unlink — nao confundir.)
            match syscall::user_path_str(a1) {
                Some(p) => do_readlink(p, a2, a3),
                None => errno(-14),
            }
        }
        267 => {
            // readlinkat(dirfd, path, buf, bufsize).
            match syscall::user_path_str(a2) {
                Some(p) => do_readlink(p, a3, a4),
                None => errno(-14),
            }
        }
        269 => {
            // faccessat(dirfd, path, mode, flags).
            let path = match syscall::user_path_str(a2) {
                Some(p) => p,
                None => return errno(-14),
            };
            let node = resolve_path(path, a4 & AT_SYMLINK_NOFOLLOW == 0);
            match node {
                VfsNode::NotFound => errno(-2),
                _ => 0,
            }
        }
        270 => {
            // pselect6(nfds, readfds, writefds, exceptfds, timespec*, sigmask*).
            let timeout_ms = if a5 == 0 {
                usize::MAX
            } else {
                if !syscall::user_range_ok(a5, 16) {
                    return errno(-14);
                }
                let sec = unsafe { *(a5 as *const i64) };
                let nsec = unsafe { *(a5 as *const i64).add(1) };
                if sec < 0 {
                    return errno(-22);
                }
                let mut ms = (sec as usize).saturating_mul(1000) + (nsec as usize) / 1_000_000;
                if ms > 60000 {
                    ms = 60000;
                }
                ms
            };
            do_select_linux(a1, a2, a3, a4, timeout_ms)
        }
        271 => {
            // ppoll(fds, nfds, timespec*, sigmask*).
            let timeout_ms = if a3 == 0 {
                usize::MAX
            } else {
                if !syscall::user_range_ok(a3, 16) {
                    return errno(-14);
                }
                let sec = unsafe { *(a3 as *const i64) };
                let nsec = unsafe { *(a3 as *const i64).add(1) };
                if sec < 0 {
                    return errno(-22);
                }
                let mut ms = (sec as usize).saturating_mul(1000) + (nsec as usize) / 1_000_000;
                if ms > 60000 {
                    ms = 60000;
                }
                ms
            };
            syscall::do_poll(a1, a2, timeout_ms) as u64
        }
        273 => 0, // set_robust_list
        288 => {
            // accept4(fd, sockaddr*, addrlen*, flags).
            let newfd = syscall::do_accept(a1);
            if (newfd as i64) < 0 {
                return newfd as u64;
            }
            if a2 != 0 && syscall::user_range_ok(a2, 2) {
                w16(a2, 0, 1);
                if a3 != 0 && syscall::user_range_ok(a3, 4) {
                    w32(a3, 0, 2);
                }
            }
            newfd as u64
        }
        290 => errno(-38), // eventfd2
        294 => errno(-38), // inotify_init1
        295 => errno(-38), // inotify_add_watch
        296 => errno(-38), // inotify_rm_watch
        297 => errno(-38), // timerfd_create
        302 => {
            // prlimit64(pid, resource, new*, old*): devolve o limite em old.
            if a4 != 0 {
                if !syscall::user_range_ok(a4, 16) {
                    return errno(-14);
                }
                let (cur, max): (u64, u64) = match a2 {
                    3 => (8 * 1024 * 1024, 8 * 1024 * 1024),
                    7 => (64, 64),
                    9 => (1 << 30, 1 << 30),
                    _ => (u64::MAX, u64::MAX),
                };
                w64(a4, 0, cur);
                w64(a4, 8, max);
            }
            0
        }
        309 => {
            // getcpu(cpu*, node*, cache*).
            if a1 != 0 {
                if !syscall::user_range_ok(a1, 4) {
                    return errno(-14);
                }
                w32(a1, 0, 0);
            }
            if a2 != 0 {
                if !syscall::user_range_ok(a2, 4) {
                    return errno(-14);
                }
                w32(a2, 0, 0);
            }
            0
        }
        318 => do_getrandom(a1, a2),
        319 => syscall::do_memfd_create() as u64,
        322 => do_execveat_linux(a1, a2, a3, a4, a5),
        332 => do_statx(a1, a2, a3, a5), // statx(dirfd, path, flags, mask, buf)
        436 => {
            // close_range(first, last, flags).
            let last = if a2 == usize::MAX { 63 } else { a2 };
            for fd in a1..=last {
                unsafe {
                    process::fd_close(fd);
                }
            }
            0
        }
        439 => errno(-38), // faccessat2
        440 => errno(-38), // process_madvise
        441 => errno(-38), // epoll_pwait2 (Fase 6)
        442 => errno(-38), // mount_setattr
        443 => errno(-38), // quotactl_fd
        444 => errno(-38), // landlock_create_ruleset
        445 => errno(-38), // landlock_add_rule
        446 => errno(-38), // landlock_restrict_self
        447 => errno(-38), // memfd_secret
        448 => errno(-38), // process_mrelease
        449 => errno(-38), // futex_waitv
        450 => errno(-38), // set_mempolicy_home_node
        73 => {
            // flock(fd, op): lock consultivo. Um so servidor X roda por
            // vez, sem contencao: sempre sucede. O X usa p/ o lock file.
            let _ = a1;
            let _ = a2;
            0
        }
        83 => {
            // mkdir(path, mode). Em /tmp/ (tmpfs plano) o diretorio
            // existe implicitamente; fora dele o FS e somente-leitura.
            // Registra o diretorio no tmpfs p/ o stat() depois
            // (o X exige modo 01777 em /tmp/.X11-unix).
            let p = match syscall::user_path_str(a1) {
                Some(p) => p,
                None => return errno(-14),
            };
            if p.starts_with("/tmp/") || p == "/tmp" {
                if let Some(name) = p.strip_prefix("/tmp/") {
                    if !name.is_empty() {
                        crate::tmpfs::tmp_mkdir(name.as_bytes(), a2 as u32);
                    }
                }
                0
            } else {
                errno(-30)
            }
        }
        258 => {
            // mkdirat(dirfd, path, mode). So /tmp/ e gravavel.
            // Registra o diretorio no tmpfs (ver mkdir, caso 83).
            // Caminho relativo: resolve contra o dirfd (como o
            // openat) — o X pode abrir /tmp e mkdirat(fd, ".X11-unix").
            let p = match syscall::user_path_str(a2) {
                Some(p) => p,
                None => return errno(-14),
            };
            // Resolve p/ absoluto.
            let mut abs = [0u8; 256];
            let abs_len: usize;
            if p.as_bytes().first() == Some(&b'/') {
                let b = p.as_bytes();
                let n = core::cmp::min(b.len(), 255);
                abs[..n].copy_from_slice(&b[..n]);
                abs_len = n;
            } else if a1 == AT_FDCWD {
                abs_len = make_absolute(p, &mut abs);
                if abs_len == 0 {
                    return errno(-2);
                }
            } else {
                let entry = match unsafe { process::fd_get(a1) } {
                    Some(e) => e,
                    None => return errno(-9),
                };
                if entry.kind as usize != process::FD_DIR {
                    return errno(-20);
                }
                let base = dir_path(entry.sock as u8);
                let b = base.as_bytes();
                let q = p.as_bytes();
                let n = core::cmp::min(b.len() + 1 + q.len(), 255);
                abs[..b.len()].copy_from_slice(b);
                abs[b.len()] = b'/';
                abs[b.len() + 1..n].copy_from_slice(&q[..n - b.len() - 1]);
                abs_len = n;
            }
            let ap = match core::str::from_utf8(&abs[..abs_len]) {
                Ok(s) => s,
                Err(_) => return errno(-2),
            };
            if ap.starts_with("/tmp/") || ap == "/tmp" {
                if let Some(name) = ap.strip_prefix("/tmp/") {
                    if !name.is_empty() {
                        crate::tmpfs::tmp_mkdir(name.as_bytes(), a3 as u32);
                    }
                }
                0
            } else {
                errno(-30)
            }
        }
        90 => {
            // chmod(path, mode). O X faz mkdir("/tmp/.X11-unix",
            // 01777) e depois chmod(..., 01777) p/ garantir o sticky
            // bit; sem o chmod o trans_mkdir (libXtrans) imprimia o
            // erro de modo a cada boot (2026-12-04). Em /tmp/ atualiza
            // o modo do diretorio registrado; fora de /tmp/ o FS e
            // somente-leitura mas o chmod e no-op de sucesso (muitos
            // programas ignoram o erro; o X so precisa de /tmp/).
            let p = match syscall::user_path_str(a1) {
                Some(p) => p,
                None => return errno(-14),
            };
            do_chmod_path(p, a2 as u32)
        }
        91 => {
            // fchmod(fd, mode). /tmp/ e os dispositivos: no-op de
            // sucesso. Arquivo do initramfs: no-op (somente-leitura).
            0
        }
        268 => {
            // fchmodat(dirfd, path, mode). Como o chmod, p/ /tmp/.
            // Caminho relativo: resolve contra o dirfd (como o
            // mkdirat) — o X pode usar fchmodat(fd, ".X11-unix").
            let p = match syscall::user_path_str(a2) {
                Some(p) => p,
                None => return errno(-14),
            };
            // Resolve p/ absoluto num unico buffer (vive ate o fim).
            let mut abs = [0u8; 256];
            let abs_len: usize;
            if p.as_bytes().first() == Some(&b'/') {
                let b = p.as_bytes();
                let n = core::cmp::min(b.len(), 255);
                abs[..n].copy_from_slice(&b[..n]);
                abs_len = n;
            } else if a1 == AT_FDCWD {
                abs_len = make_absolute(p, &mut abs);
                if abs_len == 0 {
                    return errno(-2);
                }
            } else {
                let entry = match unsafe { process::fd_get(a1) } {
                    Some(e) => e,
                    None => return errno(-9),
                };
                if entry.kind as usize != process::FD_DIR {
                    return errno(-20);
                }
                let base = dir_path(entry.sock as u8);
                let b = base.as_bytes();
                let q = p.as_bytes();
                let n = core::cmp::min(b.len() + 1 + q.len(), 255);
                abs[..b.len()].copy_from_slice(b);
                abs[b.len()] = b'/';
                abs[b.len() + 1..n].copy_from_slice(&q[..n - b.len() - 1]);
                abs_len = n;
            }
            let ap = match core::str::from_utf8(&abs[..abs_len]) {
                Ok(s) => s,
                Err(_) => return errno(-2),
            };
            do_chmod_path(ap, a3 as u32)
        }
        86 => {
            // link(oldpath, newpath). Em /tmp/ cria um segundo nome
            // para o mesmo conteudo (copia). Fora de /tmp, EROFS.
            // ATENCAO: user_path_str usa UM buffer estatico; copiar
            // o 1o caminho p/ um buffer local antes de ler o 2o, senao
            // o 2o sobrescreve o 1o (bug 2026-12-04: old virou
            // "/tmp/.X0-lockk" e o link falhava com ENOENT).
            let old_owned: [u8; 256] = {
                let p = match syscall::user_path_str(a1) {
                    Some(p) => p,
                    None => return errno(-14),
                };
                let mut a = [0u8; 256];
                let b = p.as_bytes();
                let n = core::cmp::min(b.len(), 255);
                a[..n].copy_from_slice(&b[..n]);
                a
            };
            let old_len = {
                let mut n = 0;
                while n < 256 && old_owned[n] != 0 {
                    n += 1;
                }
                n
            };
            let old = match core::str::from_utf8(&old_owned[..old_len]) {
                Ok(s) => s,
                Err(_) => return errno(-14),
            };
            let new = match syscall::user_path_str(a2) {
                Some(p) => p,
                None => return errno(-14),
            };
            let oldn = match old.strip_prefix("/tmp/") {
                Some(n) => n,
                None => return errno(-30),
            };
            let newn = match new.strip_prefix("/tmp/") {
                Some(n) => n,
                None => return errno(-30),
            };
            if crate::tmpfs::tmp_link(oldn.as_bytes(), newn.as_bytes()) {
                0
            } else if crate::tmpfs::tmp_lookup(newn.as_bytes()).is_some() {
                errno(-17) // EEXIST
            } else {
                errno(-2) // ENOENT
            }
        }
        87 => {
            // unlink(path). Em /tmp/ remove do tmpfs; fora, EROFS.
            let p = match syscall::user_path_str(a1) {
                Some(p) => p,
                None => return errno(-14),
            };
            if let Some(name) = p.strip_prefix("/tmp/") {
                if crate::tmpfs::tmp_unlink(name.as_bytes()) {
                    0
                } else {
                    errno(-2)
                }
            } else {
                errno(-30)
            }
        }
        263 => {
            // unlinkat(dirfd, path, flags). So /tmp/ e gravavel.
            let p = match syscall::user_path_str(a2) {
                Some(p) => p,
                None => return errno(-14),
            };
            if let Some(name) = p.strip_prefix("/tmp/") {
                if crate::tmpfs::tmp_unlink(name.as_bytes()) {
                    0
                } else {
                    errno(-2)
                }
            } else if a1 == AT_FDCWD {
                if let Some(name) = p.strip_prefix("tmp/") {
                    if crate::tmpfs::tmp_unlink(name.as_bytes()) {
                        0
                    } else {
                        errno(-2)
                    }
                } else {
                    errno(-30)
                }
            } else {
                errno(-30)
            }
        }
        _ => {
            // Syscalls sem implementacao: sem choro, so ENOSYS.
            // O musl tolera ENOSYS para a maioria delas.
            errno(-38)
        }
    }
}


/// reboot(2) com os números mágicos do Linux (2026-12-12, Toca Desktop).
/// POWER_OFF: ACPI soft-off nas portas do QEMU (0x604), Bochs/QEMU antigo
/// (0xB004) e VirtualBox (0x4004). RESTART: pulso de reset pelo
/// controlador de teclado (0x64 <- 0xFE); se não reiniciar, triple fault.
/// O TipOS é monousuário: não há CAP_SYS_BOOT para conferir.
fn linux_reboot(magic1: usize, magic2: usize, cmd: usize) -> u64 {
    const MAGIC1: usize = 0xfee1dead;
    const MAGIC2: [usize; 4] = [672274793, 85072278, 369367448, 537993216];
    const CMD_RESTART: usize = 0x01234567;
    const CMD_POWER_OFF: usize = 0x4321FEDC;
    const CMD_HALT: usize = 0xCDEF0123;
    if (magic1 & 0xffff_ffff) != MAGIC1 || !MAGIC2.contains(&(magic2 & 0xffff_ffff)) {
        return errno(-22);
    }
    let cmd = cmd & 0xffff_ffff;
    unsafe {
        match cmd {
            CMD_POWER_OFF | CMD_HALT => {
                crate::serial_write_str("reboot(2): desligando, tchau~ <3\n");
                core::arch::asm!("out dx, ax", in("dx") 0x604u16, in("ax") 0x2000u16, options(nomem, nostack));
                core::arch::asm!("out dx, ax", in("dx") 0xB004u16, in("ax") 0x2000u16, options(nomem, nostack));
                core::arch::asm!("out dx, ax", in("dx") 0x4004u16, in("ax") 0x3400u16, options(nomem, nostack));
                loop {
                    core::arch::asm!("cli", "hlt", options(nomem, nostack));
                }
            }
            CMD_RESTART => {
                crate::serial_write_str("reboot(2): reiniciando, kyun~\n");
                core::arch::asm!("out dx, al", in("dx") 0x64u16, in("al") 0xFEu8, options(nomem, nostack));
                // sem reset do 8042: IDT vazia + interrupção = triple fault
                let idt_vazia: [u16; 5] = [0; 5];
                core::arch::asm!("lidt [{0}]", "int3", in(reg) idt_vazia.as_ptr(), options(nostack));
                loop {
                    core::arch::asm!("cli", "hlt", options(nomem, nostack));
                }
            }
            _ => errno(-22),
        }
    }
}

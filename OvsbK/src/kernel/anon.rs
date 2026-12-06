// OvsbOS ORRA - Arena anonima + memfd (Fase 5).
//
// O heap do kernel tem so 1 MB (linker.ld) e nao serve para buffers
// de userland. Esta arena e uma regiao de RAM identity-mapped
// (0x05000000, 48 MB) com um bump allocator + tabela de blocos livres
// (256 entradas, sem coalescencia — suficiente para mmap anonimo,
// memfd e stacks de kernel/user sao arenas separadas em process.rs).
//
// 48 MB (era 32 MB): o desktop precisa de ~38 MB — 7 processos x 4 MB
// de brk (o do_brk reserva o teto inteiro de uma vez) + pixmap do
// wallpaper (mmap de 4 MB no heap do X) + mmaps de fontes. Com 32 MB
// o proximo cliente X apos o wallpaper morria com BadAlloc. A arena
// vai ate 0x08000000 (o kernel comeca ai); as stacks de kernel foram
// p/ 0x0E000000 p/ abrir espaco (ver process.rs).
//
// Tudo aqui e VA==PA e ja esta mapeado pelas paginas de 2 MB do
// bootstrap (0..1 GB, RW, user). Nenhuma syscall daqui toca em
// paginacao.
//
// **Caminho do Codigo:** `src/kernel/anon.rs`
// **Depende de:** nada (RAM identity-mapped)
// **E dependencia de:** [syscall.rs](syscall.rs.md) (mmap anonimo,
//   memfd_create, munmap, brk), [socket.rs](socket.rs.md) (buffers)

use spin::Mutex;

pub const ARENA_BASE: usize = 0x0500_0000;
pub const ARENA_SIZE: usize = 48 * 1024 * 1024;
// 256 entradas (era 64): o scan de fontes do fontconfig/pango faz
// dezenas de mmaps simultaneos; com 64 a tabela lotava cedo e todo
// alloc posterior virava bump sem registro (vazamento de 1 entrada
// por alloc — ~27 MB sem reuso no crash do X, 2026-12-04). 256
// entradas cabem no .bss e dao folga p/ o churn de fontes/threads.
const MAX_BLOCKS: usize = 256;
const PAGE: usize = 4096;

#[derive(Clone, Copy)]
struct Block {
    addr: usize,
    size: usize,
    used: bool,
}

struct Inner {
    bump: usize,
    blocks: [Block; MAX_BLOCKS],
}

static INNER: Mutex<Inner> = Mutex::new(Inner {
    bump: ARENA_BASE,
    blocks: [Block {
        addr: 0,
        size: 0,
        used: false,
    }; MAX_BLOCKS],
});

fn align_up(v: usize, a: usize) -> usize {
    (v + a - 1) & !(a - 1)
}

/// Guarda de depuracao (crash xstart 2026-12-04): se um `write_bytes`
/// de zeramento alcancar a arena de stacks de kernel (0x0E000000..),
/// o frame de retorno da syscall de algum processo e destruido e o
/// `iretq` pula p/ 0. Imprime o site e para — nao e para acontecer.
fn zero_overlap_guard(site: &str, addr: usize, size: usize) {
    const KSTACK_ARENA: usize = 0x0E00_0000;
    const KSTACK_END: usize = 0x0E08_0000;
    // Overflow no `addr + size` tambem e tratado como overlap (um
    // tamanho gigante vindo do userland zeraria a RAM inteira).
    let end = match addr.checked_add(size) {
        Some(e) => e,
        None => usize::MAX,
    };
    if size != 0 && addr < KSTACK_END && end > KSTACK_ARENA {
        crate::serial_write_str("ZERO-OVERLAP ");
        crate::serial_write_str(site);
        crate::serial_write_str(" addr=0x");
        crate::serial_write_hex(addr);
        crate::serial_write_str(" size=0x");
        crate::serial_write_hex(size);
        crate::serial_write_str(" pid=");
        crate::serial_write_num(crate::process::current_pid());
        crate::serial_write_str("\n");
        loop {
            unsafe {
                core::arch::asm!("cli; hlt", options(nomem, nostack, preserves_flags));
            }
        }
    }
}

/// Aloca `size` bytes (arredondado para pagina) na arena.
/// Retorna 0 em falha (sem memoria ou sem entrada na tabela).
pub fn alloc(size: usize) -> usize {
    if size == 0 {
        return 0;
    }
    let size = align_up(size, PAGE);
    let mut inner = INNER.lock();
    // Reuso: primeiro bloco livre grande o bastante.
    for b in inner.blocks.iter_mut() {
        if !b.used && b.size >= size && b.addr != 0 {
            b.used = true;
            // O Linux garante mmap anonimo ZERADO; sem isso, structs
            // alocadas via mmap/brk chegam com lixo e o X (e o musl)
            // batem em asserts que compilam para `hlt` (bug 2026-12-04:
            // EXC vec=13 rip=0x6a80c8 no Xfbdev).
            unsafe {
                zero_overlap_guard("anon-reuso", b.addr, size);
                core::ptr::write_bytes(b.addr as *mut u8, 0, size);
            }
            return b.addr;
        }
    }
    // Bump.
    if inner.bump + size > ARENA_BASE + ARENA_SIZE {
        // Sem memoria: devolve 0 e o chamador (do_mmap) vira ENOMEM
        // (nunca 0 como "sucesso" — o musl trataria 0 como mapeamento
        // valido no endereco 0; causa raiz 8, 2026-12-04).
        return 0;
    }
    let addr = inner.bump;
    inner.bump += size;
    // A arena e BSS (zerada no boot), mas zera de qualquer forma por
    // seguranca (o bump pode avancar sobre area ja usada e liberada).
    unsafe {
        zero_overlap_guard("anon-bump", addr, size);
        core::ptr::write_bytes(addr as *mut u8, 0, size);
    }
    for b in inner.blocks.iter_mut() {
        if b.addr == 0 && !b.used {
            b.addr = addr;
            b.size = size;
            b.used = true;
            return addr;
        }
    }
    // Sem entrada na tabela: o bump ja avancou, mas o bloco nao e
    // rastreavel (vazamento de 1 entrada — munmap dele vira no-op).
    addr
}

/// Libera um bloco alocado por `alloc` (marca como livre para reuso).
/// Retorna false se o endereco nao for um bloco conhecido.
pub fn free(addr: usize) -> bool {
    let mut inner = INNER.lock();
    for b in inner.blocks.iter_mut() {
        if b.used && b.addr == addr {
            b.used = false;
            return true;
        }
    }
    false
}

// --- memfd: pools de memoria compartilhada (zero-copy, Reboot §2.7) ---

const MAX_POOLS: usize = 8;

#[derive(Clone, Copy)]
struct Pool {
    base: usize,
    size: usize,
    used: bool,
}

static POOLS: Mutex<[Pool; MAX_POOLS]> = Mutex::new([Pool {
    base: 0,
    size: 0,
    used: false,
}; MAX_POOLS]);

/// Cria um pool memfd vazio. Retorna o indice do pool ou None.
pub fn memfd_create() -> Option<usize> {
    let mut pools = POOLS.lock();
    for (i, p) in pools.iter_mut().enumerate() {
        if !p.used {
            p.used = true;
            p.base = 0;
            p.size = 0;
            return Some(i);
        }
    }
    None
}

/// Define/redimensiona um pool (ftruncate): aloca `size` bytes.
/// Retorna false se nao houver memoria.
pub fn memfd_resize(idx: usize, size: usize) -> bool {
    let mut pools = POOLS.lock();
    if idx >= MAX_POOLS || !pools[idx].used {
        return false;
    }
    if pools[idx].base != 0 && pools[idx].size >= size {
        pools[idx].size = size;
        return true;
    }
    let base = alloc(size);
    if base == 0 {
        return false;
    }
    if pools[idx].base != 0 {
        let old = pools[idx].base;
        let old_size = pools[idx].size;
        let copy = core::cmp::min(old_size, size);
        unsafe {
            core::ptr::copy_nonoverlapping(old as *const u8, base as *mut u8, copy);
        }
        free(old);
    }
    pools[idx].base = base;
    pools[idx].size = size;
    true
}

/// Endereco base + tamanho de um pool, ou None.
pub fn memfd_info(idx: usize) -> Option<(usize, usize)> {
    let pools = POOLS.lock();
    if idx >= MAX_POOLS || !pools[idx].used {
        return None;
    }
    Some((pools[idx].base, pools[idx].size))
}

/// Garante que o pool tenha pelo menos `size` bytes (aloca na 1a mmap).
pub fn memfd_ensure(idx: usize, size: usize) -> Option<usize> {
    if !memfd_resize(idx, size) {
        return None;
    }
    memfd_info(idx).map(|(base, _)| base)
}

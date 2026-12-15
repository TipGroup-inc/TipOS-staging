// OvsbOS ORRA - Arena anonima + memfd (Fase 5).
//
// O heap do kernel tem so 1 MB (linker.ld) e nao serve para buffers
// de userland. Esta arena e uma regiao de RAM identity-mapped
// (0x04400000, 36 MB) com um bump allocator + tabela de blocos livres
// (256 entradas, sem coalescencia — suficiente para mmap anonimo,
// memfd e stacks de kernel/user sao arenas separadas em process.rs).
//
// 256 MB (2026-12-12, pra JVM): o desktop usa ~20 MB, mas o HotSpot
// reserva heap + code cache + metaspace de uma vez. A arena vai de
// 0x06000000 (logo após os 32 MB de stacks de usuário) até 0x16000000, onde
// começa o kernel (linker.ld). Os slots ET_DYN foram pra 0x36000000 pra
// abrir esse espaço (limite pretendido do kernel: 512 MB).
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

pub const ARENA_BASE: usize = 0x0600_0000;
// 416 MB (2026-12-15): o kernel subiu para 0x20000000 (linker.ld) e o
// javac (heap + metaspace + code cache) nao cabia nos 256 MB antigos.
// A arena vai de 0x06000000 ate a base do kernel em 0x20000000.
pub const ARENA_SIZE: usize = 0x1A00_0000;
// 256 entradas (era 64): o scan de fontes do fontconfig/pango faz
// dezenas de mmaps simultaneos; com 64 a tabela lotava cedo e todo
// alloc posterior virava bump sem registro (vazamento de 1 entrada
// por alloc — ~27 MB sem reuso no crash do X, 2026-12-04). 256
// entradas cabem no .bss e dao folga p/ o churn de fontes/threads.
// 2048 entradas (era 256): o desktop inteiro (X + fvwm + módulos + st)
// mantém ~256 mapeamentos VIVOS ao mesmo tempo e a tabela enchia no boot
// (medido 2026-12-12: entries=256/256 e a arena indo até o fim do bump em
// 48 MB). Com a tabela cheia, todo alloc novo vira bump sem registro e o
// munmap dele não libera nada. 2048 × 32 B = 64 KB de .bss, barato.
pub const MAX_BLOCKS: usize = 2048;
const PAGE: usize = 4096;

#[derive(Clone, Copy)]
struct Block {
    addr: usize,
    size: usize,
    used: bool,
    /// Tamanho pedido no último alloc (o bloco reusado pode ser maior):
    /// é com ele que o munmap decide se cobriu tudo.
    req: usize,
    /// Quantos donos usam o bloco. O brk e herdado no fork: pai e filho
    /// apontam pro MESMO bloco, e so libera quando o ultimo sair.
    refs: u16,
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
        req: 0,
        refs: 0,
    }; MAX_BLOCKS],
});

fn align_up(v: usize, a: usize) -> usize {
    (v + a - 1) & !(a - 1)
}

/// Guarda de depuracao (crash xstart 2026-12-04): se um `write_bytes`
/// de zeramento alcancar a arena de stacks de kernel (0x0A000000..),
/// o frame de retorno da syscall de algum processo e destruido e o
/// `iretq` pula p/ 0. Imprime o site e para — nao e para acontecer.
fn zero_overlap_guard(site: &str, addr: usize, size: usize) {
    let KSTACK_ARENA: usize = crate::process::kstack_base();
    let KSTACK_END: usize = KSTACK_ARENA + crate::process::KERNEL_STACK_ARENA_USED;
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

/// Aloca `size` bytes (arredondado para pagina) na arena, ZERADO.
/// Retorna 0 em falha (sem memoria ou sem entrada na tabela).
pub fn alloc(size: usize) -> usize {
    alloc_inner(size, true)
}

/// Igual a `alloc`, mas sem zerar: para quem zera o que usa por conta
/// própria (o brk zera só a faixa que o processo expõe). Reduz o custo
/// de zerar 4 MB inteiros a cada processo, kyun~
pub fn alloc_uninit(size: usize) -> usize {
    alloc_inner(size, false)
}

fn alloc_inner(size: usize, zero: bool) -> usize {
    if size == 0 {
        return 0;
    }
    let size = align_up(size, PAGE);
    let mut inner = INNER.lock();
    // Reuso: primeiro bloco livre grande o bastante.
    for b in inner.blocks.iter_mut() {
        if !b.used && b.size >= size && b.addr != 0 {
            b.used = true;
            b.refs = 1;
            b.req = size;
            // O Linux garante mmap anonimo ZERADO; sem isso, structs
            // alocadas via mmap/brk chegam com lixo e o X (e o musl)
            // batem em asserts que compilam para `hlt` (bug 2026-12-04:
            // EXC vec=13 rip=0x6a80c8 no Xfbdev).
            if zero {
                unsafe {
                    zero_overlap_guard("anon-reuso", b.addr, size);
                    core::ptr::write_bytes(b.addr as *mut u8, 0, size);
                }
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
    if zero {
        unsafe {
            zero_overlap_guard("anon-bump", addr, size);
            core::ptr::write_bytes(addr as *mut u8, 0, size);
        }
    }
    for b in inner.blocks.iter_mut() {
        if b.addr == 0 && !b.used {
            b.addr = addr;
            b.size = size;
            b.req = size;
            b.used = true;
            b.refs = 1;
            return addr;
        }
    }
    // Sem entrada na tabela: o bump ja avancou, mas o bloco nao e
    // rastreavel (vazamento de 1 entrada — munmap dele vira no-op).
    addr
}

/// Índice do bloco que começa em `addr` (mesmo livre: as entradas nunca
/// saem da tabela). Usado pelo bitset de donos no PCB.
pub fn index_of(addr: usize) -> Option<usize> {
    let inner = INNER.lock();
    inner.blocks.iter().position(|b| b.addr == addr && b.addr != 0)
}

/// Para cada bit ligado em `bits`, marca mais um dono do bloco
/// correspondente (fork: o filho herda os mapeamentos do pai). Um lock
/// só para a tabela inteira, kyun~
pub fn retain_bits(bits: &[u64]) -> usize {
    let mut inner = INNER.lock();
    let mut n = 0;
    for (i, b) in inner.blocks.iter_mut().enumerate() {
        let word = i / 64;
        if word < bits.len() && bits[word] & (1u64 << (i % 64)) != 0 && b.used {
            b.refs = b.refs.saturating_add(1);
            n += 1;
        }
    }
    n
}

/// O inverso de `retain_bits`: solta um dono de cada bloco marcado
/// (exit/execve). Só volta a ser livre quando o último dono sai.
pub fn free_bits(bits: &[u64]) -> usize {
    let mut inner = INNER.lock();
    let mut n = 0;
    for (i, b) in inner.blocks.iter_mut().enumerate() {
        let word = i / 64;
        if word < bits.len() && bits[word] & (1u64 << (i % 64)) != 0 && b.used {
            b.refs = b.refs.saturating_sub(1);
            if b.refs == 0 {
                b.used = false;
            }
            n += 1;
        }
    }
    // Sem nenhum bloco vivo o bump pode voltar ao inicio: sem isso o
    // churn de cada processo (JVM, X, fvwm) so avanca e a arena de
    // 256 MB esgota mesmo com poucos MB vivos (medido 2026-12-15:
    // bump em 0xF023000 com used=16 MB, e o heap de 128 MB do javac
    // nao reservou). Bloco alocado sem entrada na tabela so existe se
    // a tabela encheu, e nesse caso ha entradas usadas.
    if !inner.blocks.iter().any(|b| b.used) {
        inner.bump = ARENA_BASE;
    }
    n
}

/// Marca mais um dono do bloco (fork herda o brk do pai). Sem isso o
/// exit de um dos dois liberaria a memoria do outro, baka~ >_<
pub fn retain(addr: usize) -> bool {
    if addr == 0 {
        return false;
    }
    let mut inner = INNER.lock();
    for b in inner.blocks.iter_mut() {
        if b.used && b.addr == addr {
            b.refs = b.refs.saturating_add(1);
            return true;
        }
    }
    false
}

/// Libera um dono de um bloco alocado por `alloc`. O bloco só volta a
/// ser livre quando o último dono sai (refcount). Retorna false se o
/// endereço não for um bloco conhecido.
pub fn free(addr: usize) -> bool {
    if addr == 0 {
        return false;
    }
    let mut inner = INNER.lock();
    for b in inner.blocks.iter_mut() {
        if b.used && b.addr == addr {
            b.refs = b.refs.saturating_sub(1);
            if b.refs == 0 {
                b.used = false;
            }
            // Mesma ideia do free_bits: sem bloco vivo, volta o bump.
            if !inner.blocks.iter().any(|b| b.used) {
                inner.bump = ARENA_BASE;
            }
            return true;
        }
    }
    false
}

/// munmap(addr, len): só libera se a faixa cobre o bloco INTEIRO.
/// Um munmap parcial que começa no início do bloco (alocadores que
/// mapeiam a mais e devolvem pedaços para alinhar — o malloc do Zig faz
/// isso) liberava o bloco todo: a parte ainda em uso voltava para a arena
/// e era entregue a outra alocação (memória sobreposta, GPF no Toca
/// Desktop, 2026-12-12). Parcial agora é ignorado (vaza até o exit, que
/// devolve tudo pelo bitset). Retorna true se liberou.
pub fn free_range(addr: usize, len: usize) -> bool {
    if addr == 0 {
        return false;
    }
    let len = align_up(len, PAGE);
    let mut inner = INNER.lock();
    for b in inner.blocks.iter_mut() {
        if b.used && b.addr == addr {
            if len < b.req {
                return false;
            }
            b.refs = b.refs.saturating_sub(1);
            if b.refs == 0 {
                b.used = false;
            }
            return true;
        }
    }
    false
}

/// true se `len` cobre o bloco usado que começa em `addr` (ou se não há
/// bloco usado ali).
pub fn block_covered(addr: usize, len: usize) -> bool {
    let len = align_up(len, PAGE);
    let inner = INNER.lock();
    for b in inner.blocks.iter() {
        if b.used && b.addr == addr {
            return len >= b.req;
        }
    }
    true
}

/// Estatísticas da arena: (bump usado, bytes em blocos usados,
/// entradas de tabela usadas). Para diagnóstico de ENOMEM.
pub fn stats() -> (usize, usize, usize) {
    let inner = INNER.lock();
    let mut used_bytes = 0;
    let mut entries = 0;
    for b in inner.blocks.iter() {
        if b.used {
            used_bytes += b.size;
            entries += 1;
        }
    }
    (inner.bump - ARENA_BASE, used_bytes, entries)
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

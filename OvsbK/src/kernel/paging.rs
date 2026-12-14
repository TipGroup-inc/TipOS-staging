// OvsbOS ORRA - Kernel Rust - Paging (paginação).
//
// As tabelas de paginação 4 níveis são montadas pelo `boot.asm` na seção
// `.paging` (PML4 -> PDP -> PD, identidade de 1 GB com páginas de 2 MB) e a
// paginação já vem ativa (`CR0.PG = 1`, `CR3` = PML4). Este módulo verifica
// a cadeia montada pelo bootstrap, responde se um endereço está coberto
// pelo mapeamento identidade e, desde o espaço de endereço por processo,
// cria/clona/destrói árvores de tabelas por PCB e troca o CR3.
//
// **Caminho do Código:** `src/kernel/paging.rs`
// **Depende de:** [main.rs](main.rs), `boot.asm` (símbolos `pml4_table` etc.),
// [frames.rs](frames.rs) (frames p/ tabelas novas)
// **É dependência de:** [memory.rs](memory.rs) (o heap precisa estar mapeado),
// [process.rs](process.rs) (CR3 no escalonador)

use core::arch::asm;
use spin::Mutex;

/// Tamanho de uma entrada de tabela de página (8 bytes).
pub const ENTRY_SIZE: usize = 8;

/// Tamanho de uma tabela de página completa (512 entradas × 8 bytes).
pub const TABLE_SIZE: usize = 512 * ENTRY_SIZE;

/// Tamanho de uma página / tabela (4 KiB).
pub const PAGE_SIZE: usize = 4096;

/// Flags de uma entrada de página 2 MB:
/// `present | read/write | user | page-size (PS)`.
pub const PTE_PRESENT: u64 = 0x0001;
pub const PTE_RW: u64 = 0x0002;
pub const PTE_USER: u64 = 0x0004;
/// Bit PS de uma **PDE** que mapeia página de 2 MB: é o bit 7 (0x80), não o
/// bit 11 — o `boot.asm` monta as entradas da PD com `0x87`.
pub const PTE_PS: u64 = 0x0080;

/// Tamanho do mapeamento identidade (1 GB, 512 páginas de 2 MB).
pub const IDENTITY_SIZE: usize = 0x4000_0000;

// Tabelas montadas pelo `boot.asm` (seção `.paging`). Os endereços NÃO são
// fixos: o linker posiciona `.paging` conforme o layout, então são lidos dos
// símbolos exportados pelo assembly em vez de constantes hardcoded.
extern "C" {
    pub static pml4_table: u64;
    pub static pdp_table: u64;
    pub static pd_table: u64;
}

/// Endereço da PML4 (símbolo do `boot.asm`).
pub fn pml4_table_addr() -> usize {
    core::ptr::addr_of!(pml4_table) as usize
}

/// Endereço da PDP (símbolo do `boot.asm`).
pub fn pdp_table_addr() -> usize {
    core::ptr::addr_of!(pdp_table) as usize
}

/// Endereço da PD (símbolo do `boot.asm`).
pub fn pd_table_addr() -> usize {
    core::ptr::addr_of!(pd_table) as usize
}

/// Lê o endereço físico da PML4 ativa (CR3).
pub fn pml4_address() -> u64 {
    let value: u64;
    unsafe {
        asm!("mov {0}, cr3", out(reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

/// Troca o espaço de endereço ativo (CR3). Só escreve se mudou.
///
/// IRQs ficam desligadas só na janela da escrita: entre trocar o CR3 e
/// trocar a stack/TSS de fato, uma IRQ rodaria com a stack do processo
/// antigo mas o rsp0 do novo. Os RFLAGS são restaurados logo em seguida
/// (o `switch_to_user_first` salva os flags AO VIVO no PCB do processo
/// atual; deixar IF=0 ali desligaria o timer quando ele voltasse).
pub fn switch_to(pml4: usize) {
    if pml4 == 0 || pml4 as u64 == pml4_address() {
        return;
    }
    unsafe {
        asm!(
            "pushfq",
            "cli",
            "mov cr3, {}",
            "popfq",
            in(reg) pml4 as u64,
            options(nostack),
        );
    }
}

/// Verifica se um endereço está alinhado a página de 4 KB.
pub fn is_page_aligned(addr: usize) -> bool {
    addr & 0xFFF == 0
}

/// Verifica se um endereço está dentro do mapeamento identidade (1 GB).
pub fn is_in_identity_map(addr: usize) -> bool {
    addr < IDENTITY_SIZE
}

/// Confere a cadeia PML4 -> PDP -> PD montada pelo `boot.asm`.
///
/// Retorna `false` se o CR3 não apontar para a PML4 esperada, se alguma
/// entrada de topo estiver ausente/incorreta, ou se a PD não cobrir a
/// identidade com páginas de 2 MB e flags `0x87`. Só leitura.
pub fn verify_page_tables() -> bool {
    if pml4_address() as usize != pml4_table_addr() {
        return false;
    }

    // Entradas de topo da cadeia (identity map cobre os primeiros 512 blocos
    // de 2 MB, indexados a partir da entrada 0 de cada tabela).
    let pml4 = pml4_table_addr() as *const u64;
    let pdp_entry = unsafe { *pml4 };
    if pdp_entry & PTE_PRESENT == 0 || (pdp_entry & !0xFFF) as usize != pdp_table_addr() {
        return false;
    }

    let pdp = pdp_table_addr() as *const u64;
    let pd_entry = unsafe { *pdp };
    if pd_entry & PTE_PRESENT == 0 || (pd_entry & !0xFFF) as usize != pd_table_addr() {
        return false;
    }

    // PD: 512 entradas de 2 MB cobrindo 0..IDENTITY_SIZE com flags 0x87
    // (Present | R/W | User | PS). A CPU seta Accessed (0x20) e Dirty (0x40)
    // nas entradas já usadas — mascarar esses dois bits na comparação.
    let pd = pd_table_addr() as *const u64;
    for i in 0..TABLE_SIZE / ENTRY_SIZE {
        let entry = unsafe { *pd.add(i) };
        let expected = (i as u64) * 0x20_0000 | PTE_PRESENT | PTE_RW | PTE_USER | PTE_PS;
        if entry & !0x60 != expected {
            return false;
        }
    }
    true
}

/// Verifica se o intervalo `start..end` está integralmente coberto pelo
/// mapeamento identidade. É a checagem que garante que o alocador de heap
/// pode escrever na região `.heap`.
pub fn range_is_mapped(start: usize, end: usize) -> bool {
    start < end && is_page_aligned(start) && is_in_identity_map(end)
}

// --- espaço de endereço por processo (CR3) ---
//
// Cada processo user tem a sua PML4. O mapa identidade do kernel é
// COPIADO para cada árvore (PDP/PD e, quando um bloco de 2 MB é dividido,
// uma PT própria), então qualquer troca de CR3 mantém kernel, heap,
// arenas e stacks visíveis; a diferença entre processos fica nas entradas
// que cada um altera (split de 2 MB, map_4k de ELF acima da RAM...).
//
// Threads (clone CLONE_VM) COMPARTILHAM a mesma PML4: o refcount abaixo
// decide quando a árvore pode ser liberada.

const MAX_AS: usize = 256;

#[derive(Clone, Copy)]
struct AsRef {
    pml4: usize,
    refs: u32,
}

static AS_REFS: Mutex<[AsRef; MAX_AS]> = Mutex::new([AsRef { pml4: 0, refs: 0 }; MAX_AS]);

fn rd64(addr: usize) -> u64 {
    unsafe { *(addr as *const u64) }
}

fn wr64(addr: usize, v: u64) {
    unsafe { *(addr as *mut u64) = v; }
}

fn alloc_table() -> Option<usize> {
    let f = crate::frames::alloc()?;
    unsafe { core::ptr::write_bytes(f as *mut u8, 0, PAGE_SIZE) };
    Some(f)
}

fn clone_table(src: usize) -> Option<usize> {
    let f = alloc_table()?;
    unsafe { core::ptr::copy_nonoverlapping(src as *const u8, f as *mut u8, PAGE_SIZE) };
    Some(f)
}

fn as_register(pml4: usize) {
    let mut t = AS_REFS.lock();
    for e in t.iter_mut() {
        if e.pml4 == 0 {
            e.pml4 = pml4;
            e.refs = 1;
            return;
        }
    }
    // Tabela cheia: sem refcount, a árvore nunca é liberada (vazamento,
    // mas nunca use-after-free).
}

/// Mais um dono da PML4 (thread nova).
pub fn as_retain(pml4: usize) {
    if pml4 == 0 {
        return;
    }
    let mut t = AS_REFS.lock();
    for e in t.iter_mut() {
        if e.pml4 == pml4 {
            e.refs = e.refs.saturating_add(1);
            return;
        }
    }
}

/// Solta um dono da PML4; no último, destrói a árvore.
pub fn as_release(pml4: usize) {
    if pml4 == 0 {
        return;
    }
    let last = {
        let mut t = AS_REFS.lock();
        let mut last = false;
        for e in t.iter_mut() {
            if e.pml4 == pml4 {
                e.refs = e.refs.saturating_sub(1);
                if e.refs == 0 {
                    e.pml4 = 0;
                    last = true;
                }
                break;
            }
        }
        last
    };
    if last {
        destroy_address_space(pml4);
    }
}

/// Espaço de endereço "limpo": cópia das tabelas do bootstrap (identidade +
/// o que o boot mapeou). Usado por quem quer começar do zero (execve).
pub fn new_address_space() -> usize {
    clone_from(pml4_table_addr(), pdp_table_addr(), pd_table_addr())
}

/// Cópia profunda do espaço de endereço ATIVO (fork). As PTs são clonadas;
/// os frames mapeados por elas continuam compartilhados (COW vem depois).
pub fn clone_address_space() -> usize {
    let pml4 = pml4_address() as usize;
    if pml4 == 0 {
        return 0;
    }
    let pdp = (rd64(pml4) & !0xFFF) as usize;
    if pdp == 0 {
        return 0;
    }
    let pd = (rd64(pdp) & !0xFFF) as usize;
    clone_from(pml4, pdp, pd)
}

fn clone_from(pml4: usize, pdp: usize, pd: usize) -> usize {
    let (npml4, npdp, npd) = match (alloc_table(), alloc_table(), alloc_table()) {
        (Some(a), Some(b), Some(c)) => (a, b, c),
        (a, b, c) => {
            for f in [a, b, c] {
                if let Some(f) = f {
                    crate::frames::free(f);
                }
            }
            return 0;
        }
    };
    unsafe {
        core::ptr::copy_nonoverlapping(pml4 as *const u8, npml4 as *mut u8, PAGE_SIZE);
        core::ptr::copy_nonoverlapping(pdp as *const u8, npdp as *mut u8, PAGE_SIZE);
        for i in 0..512 {
            let e = *((pd as *const u64).add(i));
            if e & PTE_PRESENT != 0 && e & PTE_PS == 0 {
                match clone_table((e & !0xFFF) as usize) {
                    Some(npt) => *((npd as *mut u64).add(i)) = (npt as u64) | (e & 0xFFF),
                    None => {
                        // Sem frame p/ a PT: desfaz o que já foi clonado e
                        // falha (melhor que compartilhar uma PT que a
                        // destruição tentaria liberar duas vezes).
                        for j in 0..i {
                            let ej = *((npd as *const u64).add(j));
                            if ej & PTE_PRESENT != 0 && ej & PTE_PS == 0 {
                                crate::frames::free((ej & !0xFFF) as usize);
                            }
                        }
                        crate::frames::free(npd);
                        crate::frames::free(npdp);
                        crate::frames::free(npml4);
                        return 0;
                    }
                }
            } else {
                *((npd as *mut u64).add(i)) = e;
            }
        }
        wr64(npdp, npd as u64 | (rd64(pdp) & 0xFFF));
        wr64(npml4, npdp as u64 | (rd64(pml4) & 0xFFF));
    }
    as_register(npml4);
    npml4
}

/// Libera a árvore de tabelas de um espaço de endereço (só as tabelas; os
/// frames mapeados pertencem aos blocos da arena anônima / ELF).
pub fn destroy_address_space(pml4: usize) {
    if pml4 == 0 || pml4 == pml4_address() as usize {
        return; // nunca libera a árvore ativa
    }
    let pdp = (rd64(pml4) & !0xFFF) as usize;
    if pdp == 0 {
        return;
    }
    let pd = (rd64(pdp) & !0xFFF) as usize;
    if pd != 0 {
        for i in 0..512 {
            let e = rd64(pd + i * 8);
            // Só PTs privadas (PS=0). Entradas de 2 MB e PDPs extras
            // (ex.: PD_HIGH do framebuffer) são compartilhadas.
            if e & PTE_PRESENT != 0 && e & PTE_PS == 0 {
                crate::frames::free((e & !0xFFF) as usize);
            }
        }
        crate::frames::free(pd);
    }
    crate::frames::free(pdp);
    crate::frames::free(pml4);
}

// --- mapeamento dinamico (ELF em vaddr acima da RAM fisica) ---
//
// Abaixo do limite de RAM o mapeamento identidade do bootstrap ja cobre
// tudo; acima, as paginas de 4 KB entram na tabela do processo sob demanda.

/// Limite de RAM fisica real (bytes). Default: o mapa identidade inteiro
/// (1 GB) ate o kmain ler o mapa do Multiboot2. Nao e o mesmo que a
/// quantidade de memoria "mapeada": acima deste limite o hardware nao
/// tem RAM.
static mut RAM_LIMIT: usize = IDENTITY_SIZE;

pub fn set_ram_limit(bytes: usize) {
    if bytes != 0 && bytes <= IDENTITY_SIZE {
        unsafe { RAM_LIMIT = bytes };
    }
}

pub fn ram_limit() -> usize {
    unsafe { RAM_LIMIT }
}

fn invlpg(va: usize) {
    unsafe {
        asm!("invlpg [{}]", in(reg) va, options(nostack, preserves_flags));
    }
}

fn reload_cr3() {
    unsafe {
        let cr3: u64;
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        asm!("mov cr3, {}", in(reg) cr3, options(nostack, preserves_flags));
    }
}

/// PD da tabela ATIVA que cobre `va` (PML4 -> PDP -> PD), ou nulo se a
/// cadeia não existir. Antes do CR3 por processo era sempre `pd_table`.
fn active_pd(va: usize) -> *mut u64 {
    let pml4 = pml4_address() as usize;
    if pml4 == 0 {
        return core::ptr::null_mut();
    }
    let pdp_e = rd64(pml4 + 8 * ((va >> 39) & 0x1FF));
    if pdp_e & PTE_PRESENT == 0 {
        return core::ptr::null_mut();
    }
    let pd_e = rd64(((pdp_e & !0xFFF) as usize) + 8 * ((va >> 30) & 0x1FF));
    if pd_e & PTE_PRESENT == 0 {
        return core::ptr::null_mut();
    }
    (pd_e & !0xFFF) as *mut u64
}

/// Garante que a faixa de 2 MB que contém `va` use uma PT (página de
/// 4 KB). Se a PDE ainda é uma página de 2 MB, divide: a PT nasce com o
/// mapeamento identidade dos 512 pedaços e a PDE passa a apontar pra ela
/// — o resto da faixa continua funcionando igual, kyun~
fn ensure_pt(va: usize) -> *mut u64 {
    let pd = active_pd(va);
    if pd.is_null() {
        return core::ptr::null_mut();
    }
    let idx = (va >> 21) & 0x1FF;
    let entry = unsafe { *pd.add(idx) };
    if entry & PTE_PRESENT != 0 && entry & PTE_PS == 0 {
        return (entry & !0xFFF) as *mut u64;
    }
    let pt_addr = match crate::frames::alloc() {
        Some(a) => a,
        None => return core::ptr::null_mut(),
    };
    // Base fisica do bloco de 2 MB que a PDE cobre (identidade).
    let base = if entry & PTE_PRESENT != 0 {
        entry & !0x1F_FFFF
    } else {
        (idx as u64) << 21
    };
    let pt = pt_addr as *mut u64;
    for i in 0..512 {
        unsafe {
            *pt.add(i) = (base + (i as u64) * 0x1000) | PTE_PRESENT | PTE_RW | PTE_USER;
        }
    }
    unsafe {
        *pd.add(idx) = (pt_addr as u64) | PTE_PRESENT | PTE_RW | PTE_USER;
    }
    invlpg(va & !0x1F_FFFF);
    reload_cr3();
    pt
}

/// Mapeia uma página de 4 KB `va` → `pa` (Present|User, RW como o resto
/// do espaço user). Retorna false se não houver frame p/ a PT.
pub fn map_4k(va: usize, pa: usize) -> bool {
    let pt = ensure_pt(va);
    if pt.is_null() {
        return false;
    }
    unsafe {
        *pt.add((va >> 12) & 0x1FF) = (pa as u64 & !0xFFF) | PTE_PRESENT | PTE_RW | PTE_USER;
    }
    invlpg(va);
    true
}

/// Desmapeia uma página de 4 KB (Present=0). Divide o bloco de 2 MB se
/// preciso (o resto continua identidade). Usado p/ fechar a página 0:
/// o identity map do bootstrap cobre 0..1 GB, então deref de NULL não
/// faultava — o null check do HotSpot (e qualquer bug de ponteiro nulo)
/// precisa de SIGSEGV, não de escrever no IVT da BIOS, baka~ >_<
pub fn unmap_4k(va: usize) {
    let pt = ensure_pt(va);
    if pt.is_null() {
        return;
    }
    unsafe {
        *pt.add((va >> 12) & 0x1FF) = 0;
    }
    invlpg(va);
}

/// Garante que `[va, va+len)` seja acessível. Abaixo do limite de RAM o
/// mapeamento identidade já cobre; acima, aloca frames físicos e mapeia.
/// É o que permite carregar ELF em `0x35000000` com 230 MB de RAM.
pub fn ensure_dynamic_range(va: usize, len: usize) -> bool {
    let limit = ram_limit();
    let start = va & !0xFFF;
    let end = match va.checked_add(len) {
        Some(e) => (e + 0xFFF) & !0xFFF,
        None => return false,
    };
    if end <= limit {
        return true; // identidade cobre
    }
    let mut a = start;
    while a < end {
        // Página inteiramente abaixo do limite: identidade, pula.
        if a + 0x1000 <= limit {
            a += 0x1000;
            continue;
        }
        let pa = match crate::frames::alloc() {
            Some(p) => p,
            None => {
                crate::serial_write_str("MAP-ENOMEM va=0x");
                crate::serial_write_hex(a);
                crate::serial_write_str(" limit=0x");
                crate::serial_write_hex(limit);
                crate::serial_write_str("\n");
                return false;
            }
        };
        if !map_4k(a, pa) {
            crate::frames::free(pa);
            return false;
        }
        a += 0x1000;
    }
    true
}

/// Mapeia `len` bytes a partir de `va_start` (identidade, VA==PA), em
/// paginas de 2 MB com flags Present|RW|User|PS (0x87). Usado para o
/// framebuffer VBE, que vive acima de 1 GB. Retorna false se o intervalo
/// nao estiver alinhado a 2 MB ou precisar de um bloco de 1 GB sem PD
/// (so o PDP indice 3 tem PD_HIGH; o indice 0 ja existe no bootstrap).
pub fn map_2mb_range(va_start: usize, len: usize) -> bool {
    const PAGE_2MB: usize = 0x20_0000;
    if va_start & (PAGE_2MB - 1) != 0 || len == 0 || len & (PAGE_2MB - 1) != 0 {
        return false;
    }
    let pdp_idx = (va_start >> 30) & 0x1FF;
    if pdp_idx != 0 && pdp_idx != 3 {
        return false;
    }
    let pml4 = pml4_address() as usize;
    if pml4 == 0 {
        return false;
    }
    let pdp_e = rd64(pml4);
    if pdp_e & PTE_PRESENT == 0 {
        return false;
    }
    let pdp = (pdp_e & !0xFFF) as usize;
    if pdp_idx == 3 {
        let pd_high = core::ptr::addr_of!(PD_HIGH) as usize;
        unsafe {
            if rd64(pdp + 3 * 8) == 0 {
                wr64(pdp + 3 * 8, (pd_high as u64) | 0x07);
            }
        }
    }
    let mut va = va_start;
    let end = va_start + len;
    while va < end {
        let pd_idx = (va >> 21) & 0x1FF;
        let entry = (va as u64) | PTE_PRESENT | PTE_RW | PTE_USER | PTE_PS;
        unsafe {
            if pdp_idx == 0 {
                let pd_e = rd64(pdp);
                if pd_e & PTE_PRESENT == 0 {
                    return false;
                }
                wr64(((pd_e & !0xFFF) as usize) + pd_idx * 8, entry);
            } else {
                PD_HIGH.0[pd_idx] = entry;
            }
        }
        invlpg(va);
        va += PAGE_2MB;
    }
    reload_cr3();
    true
}

/// Tabela PD extra (4 KiB, alinhada) para mapear um segundo bloco de 1 GB
/// alem do mapa identidade do bootstrap (ex.: framebuffer VBE em
/// 0xE0000000, PDP indice 3). Uma unica tabela extra: so um bloco de
/// 1 GB alem do primeiro e suportado por vez (suficiente para o fb).
#[repr(C, align(4096))]
struct AlignedTable([u64; 512]);

static mut PD_HIGH: AlignedTable = AlignedTable([0; 512]);

/// Janela MMIO do Redondo (virtio_gpu.c `map_mmio`): mapeia 4 MB de MMIO
/// fisico (ex.: BAR do virtio-gpu, acima de 1 GB) nas entradas 510/511 da
/// PD do primeiro GB, VA 0x3FC00000. Retorna a VA correspondente a `phys`,
/// ou `phys` direto se ele ja estiver abaixo de 1 GB (identidade).
pub fn map_mmio_window(phys: u64) -> u64 {
    const MMIO_WINDOW_VA: u64 = 0x3FC0_0000;
    if phys == 0 {
        return 0;
    }
    if phys < 0x4000_0000 {
        return phys;
    }
    let base = phys & !0x1F_FFFFu64;
    let pd = active_pd(MMIO_WINDOW_VA as usize);
    if pd.is_null() {
        return phys;
    }
    unsafe {
        *pd.add(510) = base | 0x83; // Present|RW|PS, kernel-only
        *pd.add(511) = (base + 0x20_0000) | 0x83;
    }
    invlpg((MMIO_WINDOW_VA + (phys - base)) as usize);
    MMIO_WINDOW_VA + (phys & 0x1F_FFFF)
}

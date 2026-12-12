// TipOS OvsbK - Alocador de frames fisicos (4 KB).
//
// Usado pelo mapeamento dinamico de ELF (paging::ensure_dynamic_range):
// quando um segmento cai num endereco virtual que nao existe em RAM, o
// loader mapeia o vaddr para um frame fisico baixo alocado daqui.
//
// **Caminho do Codigo:** `src/kernel/frames.rs`
// **Depende de:** nada (RAM identity-mapped)
// **E dependencia de:** [paging.rs](paging.rs) (ensure_dynamic_range)

use spin::Mutex;

const PAGE: usize = 4096;
const MAX_REGIONS: usize = 4;
const MAX_FREE: usize = 2048;

struct Inner {
    /// Regiões livres: (próximo frame, fim).
    regions: [(usize, usize); MAX_REGIONS],
    nregions: usize,
    /// Região corrente do bump.
    cur: usize,
    /// Frames devolvidos por free (LIFO, reuso imediato).
    free: [usize; MAX_FREE],
    nfree: usize,
    /// Frames entregues e pool total (diagnóstico).
    used: usize,
    total: usize,
}

static INNER: Mutex<Inner> = Mutex::new(Inner {
    regions: [(0, 0); MAX_REGIONS],
    nregions: 0,
    cur: 0,
    free: [0; MAX_FREE],
    nfree: 0,
    used: 0,
    total: 0,
});

/// Registra uma região de RAM livre (page-aligned por dentro) como pool.
/// O chamador (kmain) só passa regiões que nenhum outro subsistema usa.
pub fn add_region(start: usize, end: usize) {
    let start = (start + PAGE - 1) & !(PAGE - 1);
    let end = end & !(PAGE - 1);
    if start >= end {
        return;
    }
    let mut i = INNER.lock();
    let n = i.nregions;
    if n < MAX_REGIONS {
        i.regions[n] = (start, end);
        i.nregions = n + 1;
        i.total += (end - start) / PAGE;
    }
}

/// Pega um frame físico livre. None = pool esgotado.
pub fn alloc() -> Option<usize> {
    let mut i = INNER.lock();
    if i.nfree > 0 {
        i.nfree -= 1;
        let a = i.free[i.nfree];
        i.used += 1;
        return Some(a);
    }
    while i.cur < i.nregions {
        let c = i.cur;
        let (next, end) = i.regions[c];
        if next + PAGE <= end {
            i.regions[c].0 = next + PAGE;
            i.used += 1;
            return Some(next);
        }
        i.cur = c + 1;
    }
    None
}

/// Devolve um frame ao pool (só o frame; o PTE de quem usava precisa
/// ser desfeito por quem chamou).
pub fn free(addr: usize) {
    if addr == 0 {
        return;
    }
    let mut i = INNER.lock();
    if i.used > 0 {
        i.used -= 1;
    }
    let n = i.nfree;
    if n < MAX_FREE {
        i.free[n] = addr;
        i.nfree = n + 1;
    }
}

/// (frames usados, frames do pool). Diagnóstico.
pub fn stats() -> (usize, usize) {
    let i = INNER.lock();
    (i.used, i.total)
}

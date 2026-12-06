// OvsbOS ORRA - Kernel Rust - Memory (alocador de heap).
//
// Alocador free-list (lista encadeada de blocos livres) sobre a região `.heap`
// definida por linker.ld (`__heap_start` / `__heap_end`). O kernel é `#![no_std]`
// e usa o crate `alloc` para `Box`, `Vec`, etc. — o `GlobalAlloc` abaixo é o
// alocador global.
//
// **Caminho do Código:** `src/kernel/memory.rs`
// **Depende de:** [paging.rs](paging.rs) (paginação), [main.rs](main.rs)
// **É dependência de:** `src/kernel/main.rs` (kmain usa `Box`/`Vec`)
//
// ### Estrutura do bloco (boundary-tag inline)
//
// ```text
//   [ size: usize | next: *mut Block ]   <- cabeçalho do bloco (16 bytes)
//   [ payload ... ]
// ```
// `size` é o tamanho total do bloco (cabeçalho + payload + espaçamento).
// `next` aponta para o próximo bloco livre (`null` = fim da lista).
//
// ### Inicialização
// O heap é alocado pelo linker (`.heap` section, 1 MB) e encadeado no `kmain`
// via `KernelHeap::init(__heap_start, __heap_end)`.

use core::alloc::{GlobalAlloc, Layout};
use core::mem::size_of;
use core::ptr;

use spin::Mutex;

// Endereços da região `.heap` (definidos pelo linker.ld), lidos via
// `addr_of!` no `kmain`. São `static` globais importadas do linker.
extern "C" {
    pub static __heap_start: u8;
    pub static __heap_end: u8;
}

// Tamanho do heap: definido pelo linker (`.heap` em linker.ld), não por uma
// constante do módulo. O `kmain` lê `__heap_start`/`__heap_end` e passa os
// limites a `KernelHeap::init`. Não há `HEAP_SIZE`/`HEAP_ALIGN` aqui de
// propósito: a fonte única da verdade é o linker script.

pub struct KernelHeap {
    inner: Mutex<Inner>,
}

struct Inner {
    heap_bottom: usize,
    heap_top: usize,
    /// Cabeçalho do primeiro bloco livre, armazenado como *endereço* (usize)
    /// para manter `Inner: Send` (necessário para o `static`).
    free_list: usize,
    /// Bytes de payload atualmente alocados (espelha `used_bytes` do Zig).
    used_bytes: usize,
}

/// Bloco do heap (boundary-tag inline).
///
/// O layout é 16 bytes em x86_64 — igual ao `FreeBlock` do Zig original
/// (`size: usize` + `?*FreeBlock`). **Não usar `Option<*mut Block>`**: o
/// `Option` de ponteiro tem 24 bytes neste alvo (niche optimization), o que
/// desalinha o payload e o cabeçalho seguinte.
///
/// `payload` é o tamanho **pedido** (alinhado a 8), guardado no cabeçalho.
/// É obrigatório: o `GlobalAlloc::dealloc` do Rust recebe o `Layout` de quem
/// desaloca, que **não** é o mesmo `Layout` do `alloc` original (um `Box<T>`
/// perde o `Layout` no `drop`), então o tamanho tem de viajar no próprio bloco.
struct Block {
    /// Tamanho total do bloco (cabeçalho + payload + espaçamento).
    size: usize,
    /// Próximo bloco livre (`null` = fim da lista).
    next: *mut Block,
    /// Tamanho do payload pedido (alinhado a 8), para o `dealloc`.
    payload: usize,
}

/// O alocador global do kernel (registrado via `#[global_allocator]`).
#[global_allocator]
pub static GLOBAL_ALLOCATOR: KernelHeap = KernelHeap::empty();

impl KernelHeap {
    pub const fn empty() -> Self {
        KernelHeap {
            inner: Mutex::new(Inner::empty()),
        }
    }

    /// Inicializa o heap com a região `__heap_start`..`__heap_end`.
    pub fn init(&self, bottom: usize, top: usize) {
        self.inner.lock().init(bottom, top);
    }
}

impl Inner {
    const fn empty() -> Self {
        Inner {
            heap_bottom: 0,
            heap_top: 0,
            free_list: 0,
            used_bytes: 0,
        }
    }

    fn init(&mut self, bottom: usize, top: usize) {
        self.heap_bottom = bottom;
        self.heap_top = top;
        self.used_bytes = 0;
        // Cria um único bloco livre cobrindo todo o heap.
        let hdr = bottom as *mut Block;
        unsafe {
            (*hdr).size = top - bottom;
            (*hdr).next = ptr::null_mut();
            (*hdr).payload = 0;
        }
        self.free_list = hdr as usize;
    }

    /// Insere um bloco na free-list mantendo-a **ordenada por endereço** —
    /// igual ao `free_list_insert_sorted` do Zig, e pré-requisito da
    /// coalescência (vizinhos ficam adjacentes na lista).
    fn free_list_insert_sorted(&mut self, block: *mut Block) {
        if self.free_list == 0 || self.free_list >= block as usize {
            unsafe {
                (*block).next = self.free_list as *mut Block;
            }
            self.free_list = block as usize;
            return;
        }
        let mut cur = self.free_list;
        loop {
            let nxt = unsafe { (*(cur as *mut Block)).next };
            let insert = nxt.is_null() || (nxt as usize) >= block as usize;
            if insert {
                unsafe {
                    (*block).next = nxt;
                    (*(cur as *mut Block)).next = block;
                }
                return;
            }
            cur = nxt as usize;
        }
    }

    /// Mescla blocos livres adjacentes em memória (coalescência), como o
    /// `free` do Zig. A lista está ordenada por endereço, então vizinhos
    /// físicos são consecutivos na lista.
    fn coalesce(&mut self) {
        let mut prev: *mut Block = ptr::null_mut();
        let mut cur = self.free_list as *mut Block;
        while !cur.is_null() {
            if !prev.is_null() {
                // `size` inclui o próprio cabeçalho, então o fim do bloco é
                // simplesmente `prev + prev.size` (sem somar `hdr_size` de
                // novo — isso abria um buraco de um cabeçalho entre vizinhos).
                let prev_end = (prev as usize) + unsafe { (*prev).size };
                if prev_end == cur as usize {
                    unsafe {
                        (*prev).size += (*cur).size;
                        (*prev).next = (*cur).next;
                    }
                    // `cur` era o bloco absorvido por `prev`: a lista agora se
                    //gue em `prev.next`. Avançar para lá (e nao recuar para o
                    // proprio `prev`) e o loop re-verifica o proximo vizinho.
                    cur = unsafe { (*prev).next };
                    continue;
                }
            }
            prev = cur;
            cur = unsafe { (*cur).next };
        }
    }

    fn alloc(&mut self, layout: Layout) -> *mut u8 {
        let needed = layout.size();
        let align = layout.align();

        // O heap começa alinhado a 4096 e o cabeçalho tem 16 bytes, logo todo
        // payload fica pelo menos 16-alinhado. Alocações com `align` maior
        // que isso não são suportadas.
        if align > 16 {
            return ptr::null_mut();
        }
        // Igual ao Zig: `malloc(0)` retorna null.
        if needed == 0 {
            return ptr::null_mut();
        }

        let hdr_size = size_of::<Block>();
        // O Zig alinha o *payload* a 8 e só divide o bloco se sobrar espaço
        // para outro bloco livre.
        let aligned = (needed + 7) & !7;

        let mut prev: *mut Block = ptr::null_mut();
        let mut cur = self.free_list as *mut Block;
        while !cur.is_null() {
            let sz = unsafe { (*cur).size };
            if sz >= aligned + hdr_size {
                // Remove o bloco da lista (funciona em qualquer posição).
                let next = unsafe { (*cur).next };
                if prev.is_null() {
                    self.free_list = if next.is_null() { 0 } else { next as usize };
                } else {
                    unsafe {
                        (*prev).next = next;
                    }
                }

                // Divide o bloco se sobrar espaço para outro bloco livre.
                let remaining = sz - aligned - hdr_size;
                if remaining > hdr_size {
                    let split = (cur as usize) + aligned + hdr_size;
                    let rf = split as *mut Block;
                    unsafe {
                        (*rf).size = remaining;
                        (*rf).next = ptr::null_mut();
                        (*rf).payload = 0;
                    }
                    self.free_list_insert_sorted(rf);
                }

                self.used_bytes += aligned;
                unsafe {
                    (*cur).payload = aligned;
                }
                // O payload começa DEPOIS do cabeçalho (o Zig retorna o
                // payload, não o ponteiro do bloco).
                return (cur as *mut u8).wrapping_add(hdr_size);
            }
            prev = cur;
            cur = unsafe { (*cur).next };
        }
        ptr::null_mut()
    }

    fn dealloc(&mut self, ptr: *mut u8, _layout: Layout) {
        if ptr.is_null() {
            return;
        }
        let hdr_size = size_of::<Block>();
        let block_start = ptr.wrapping_sub(hdr_size) as *mut Block;
        // O tamanho do payload está no próprio bloco (o `GlobalAlloc::dealloc`
        // recebe um `Layout` que não é necessariamente o do `alloc`).
        let aligned = unsafe { (*block_start).payload };
        unsafe {
            (*block_start).size = aligned + hdr_size;
        }
        self.free_list_insert_sorted(block_start);
        self.coalesce();
        self.used_bytes = self.used_bytes.saturating_sub(aligned);
    }
}

unsafe impl GlobalAlloc for KernelHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut inner = self.inner.lock();
        inner.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let mut inner = self.inner.lock();
        inner.dealloc(ptr, layout);
    }
}

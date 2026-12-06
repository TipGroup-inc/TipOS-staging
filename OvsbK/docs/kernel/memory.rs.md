# memory.rs - Alocador de heap (free-list)

**Caminho do Código:** `[src/kernel/memory.rs]`
**Linguagem:** Rust
**Depende de:** [paging.rs](paging.rs) (o heap precisa estar no mapeamento identidade), [main.rs](main.rs)
**É dependência de:** [main.rs](main.rs) (kmain usa `Box`/`Vec` via `GlobalAlloc`)

## 📌 Responsabilidade
- Implementar o **alocador de heap (free-list)** do kernel ORRA.
- Fornecer o `GlobalAlloc` global (`#[global_allocator]`) para o crate `alloc`
  (tipos `Box`, `Vec`, `String`, etc. dependem dele).
- Servir a região `.heap` definida por linker.ld (`__heap_start` / `__heap_end`).

## ⚙️ Detalhes de Implementação
- Cabeçalho de bloco inline com **16 bytes** em x86_64: `size: usize` +
  `next: *mut Block` + `payload: usize` → **24 bytes**. `payload` guarda o
  tamanho pedido (alinhado a 8) porque o `GlobalAlloc::dealloc` recebe um
  `Layout` que **não** é o do `alloc` original.
- `Block.next` é `*mut Block` (com `null` como fim) e **não**
  `Option<*mut Block>`: o `Option` de ponteiro tem 24 bytes neste alvo (niche
  optimization), o que desalinharia o payload e o cabeçalho seguinte.
- `alloc()`: first-fit, alinha o pedido a 8, divide o bloco se sobrar espaço
  para outro cabeçalho, insere o resto na lista **ordenada por endereço** e
  retorna o payload (`bloco + hdr`).
- `dealloc()`: reinsere o bloco na lista ordenada e roda **coalescência**
  (mescla vizinhos físicos adjacentes). O `size` inclui o cabeçalho, então o
  fim de um bloco é `bloco + size` — somar `hdr_size` de novo abriria um
  buraco entre vizinhos e impediria o merge.
- O heap é inicializado em `kmain` via `KernelHeap::init(__heap_start, __heap_end)`.

## 🔗 Interligações
- **Conexão com Kernel:** `main.rs` chama `memory::GLOBAL_ALLOCATOR.init(...)`;
  `memory::GLOBAL_ALLOCATOR` é o `GlobalAlloc`.
- **Conexão com Userland:** não interage diretamente; só fornece memória ao kernel.

## 💡 Notas e Débitos Técnicos
- Alocador single-thread (kernel executa em 1 CPU); protegido por `spin::Mutex`.
- O tamanho do heap vem do **linker** (`__heap_start`/`__heap_end`), não de
  constante do módulo. Para expandir, aumentar `.heap` em `linker.ld`.
- Validado em host contra o `memory.zig` do Redondo: os offsets de payload
  coincidem para todos os tamanhos testados (1, 8, 9, 16, 17, 24, 100, 128,
  256, 257, 512, 4096, 8192). A coalescência foi verificada com 15 blocos de
  65535 liberados em ordem inversa (1 bloco de 1048576).
- O mapeamento identidade (paging.rs) cobre 1 GB, suficiente para o heap.

# anon.rs - Arena de mmap anônimo + pools memfd (Fase 5)

**Caminho do Código:** `src/kernel/anon.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [syscall.rs](syscall.rs.md) (`do_mmap`/`do_munmap`/`do_memfd_create`/`do_ftruncate`), [process.rs](process.rs.md) (PCB, arenas de memória)
**É dependência de:** [syscall.rs](syscall.rs.md) (mmap anônimo e memfd)

## 📌 Responsabilidade
- Arena de memória anônima do userland (RAM, identity-mapped) para `mmap` anônimo e `memfd_create` — o zero-copy da diretriz de ultra-estabilidade (Reboot.md §2.7): shell/compositor compartilham buffers de imagem via `memfd`+`mmap`, nunca via socket.

## ⚙️ Detalhes de Implementação
- **Arena anônima 0x05000000 / 32 MB**: bump + tabela de 64 blocos, reuso, sem coalescência. **Zeroing (Fase 6, 2026-12-04):** o `alloc` zera o bloco com `core::ptr::write_bytes` nos dois caminhos (reuso e bump) — o Linux garante mmap anônimo zerado. Sem isso, o Xfbdev/musl batia em asserts que compilam para `hlt` → `EXC vec=13 rip=0x6a80c8` (o padrão `cmp $0,X; je; hlt` é assert do compilador: "isso nunca deveria ser não-zero"). `do_brk` só aloca uma vez (a base), então o zeroing é seguro para o heap.
- **Pools memfd**: max 8.
- **Arenas do userland** (RAM, identity-mapped): stacks de usuário 0x04000000 (64 KB/processo), arena de `mmap` anônimo 0x05000000 (32 MB), stacks de kernel 0x07000000 (8 KB/processo). Heap do kernel continua 1 MB (`linker.ld`).

## 🔗 Interligações
- **Conexão com Kernel:** `do_mmap`/`do_munmap`/`do_memfd_create`/`do_ftruncate` usam esta arena.
- **Conexão com Userland:** é por aqui que o BusyBox faz `mmap` anônimo (o `ls` usa `mmap` p/ o `DIR`) e que o X11 (Fase 6) vai compartilhar o framebuffer.

## 💡 Notas e Débitos Técnicos
- Sem coalescência (a arena pode fragmentar com muitos mmap/munmap); sem `MAP_FIXED` de verdade (o endereço fixo é ignorado, documentado em `syscalls.rs`).
- Validado na Fase 5: `ls` faz `mmap` anônimo (o `DIR`) e funciona; `memfd_create` usado pelo shell.

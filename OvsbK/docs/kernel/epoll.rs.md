# epoll.rs - epoll Linux (Fase 6)

**Caminho do Código:** `src/kernel/epoll.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [syscall.rs](syscall.rs.md) (poll interno, fds), [process.rs](process.rs.md) (PCB)
**É dependência de:** [syscalls.rs](../compat/linux/syscalls.rs.md) (`epoll_create`/`epoll_ctl`/`epoll_wait` Linux 213/232/233/291)

## 📌 Responsabilidade
- Implementar o `epoll` Linux (números 213 `epoll_create`, 232 `epoll_wait`, 233 `epoll_ctl`, 291 `epoll_create1`) para o Xfbdev e o userland: level-triggered, EPOLLIN/EPOLLOUT.

## ⚙️ Detalhes de Implementação
- **Limites:** max 8 instâncias × 16 fds.
- **`epoll_event` packed (12 bytes):** events u32 @+0, data u64 @+4.
- **`epoll_wait`:** retorna os fds prontos (level-triggered); timeout 0 = retorno imediato, timeout -1 = espera (com yield).

## 🔗 Interligações
- **Conexão com Kernel:** usa o poll interno de `syscall.rs` para checar a prontidão dos fds (pipes, sockets, TTY).
- **Conexão com Userland:** o Xfbdev e o `epoll-test` usam `epoll_wait` para esperar por eventos de socket/teclado/mouse.

## 💡 Notas e Débitos Técnicos
- Validado no QEMU 2026-12-03 23:22 (`build/serial-epoll.log`): `epoll-test` (pipe + epoll_create1 + epoll_ctl ADD + write + epoll_wait → 1 evento, data=0x42) → `epoll OK`, sem EXC. (`userland/epoll-test.c`, base 0x02700000, `/bin/epoll-test` no initramfs.)
- O Xfbdev **não** usa `poll`/`epoll_wait` no loop principal (ele gira em `writev`, ~85M syscalls em ~40 s) — por isso os flushes periódicos do fb baseados em poll/epoll nunca disparavam; o flush correto é via `FBIOPAN_DISPLAY` (ver `syscalls.rs.md`).

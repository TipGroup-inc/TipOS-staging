# socket.rs - Sockets Unix (AF_UNIX) no kernel (Fase 5)

**Caminho do Código:** `src/kernel/socket.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [process.rs](process.rs.md) (FDs `FD_SOCKET`), [syscall.rs](syscall.rs.md) (`do_socket`/`do_bind`/`do_listen`/`do_accept`/`do_connect`/`do_socketpair`/`do_pipe`)
**É dependência de:** [syscalls.rs](../compat/linux/syscalls.rs.md) (socket/connect/bind/listen/accept/sendto/recvfrom Linux), Fase 6 (servidor X11 fala com os clientes por socket Unix)

## 📌 Responsabilidade
- Transporte AF_UNIX stream simples no kernel (tabela de endpoints, ring buffer, listener por caminho), para o servidor X11 falar com os clientes — e para `pipe` (via endpoints AF_UNIX) e `socketpair`.

## ⚙️ Detalhes de Implementação
- **Tabela de 16 endpoints**, ring buffer 4 KB por endpoint, peer, fila de pending (4) por listener, `peer_alive`, `readable`, `has_pending`.
- **`refs` por endpoint** (`add_ref`/`destroy` com contagem de referências): o endpoint só é destruído quando o último FD que o referencia é fechado.
- **`connect(path)`** retorna o endpoint do SERVIDOR; `finish_connect(client_ep, server_ep)` liga o par. `bind`/`listen`/`accept`/`read`/`write` sobre FDs de socket.
- **Pipe**: sobre endpoints AF_UNIX (na prática bidirecional; o uso como pipe funciona).

## 🔗 Interligações
- **Conexão com Kernel:** `syscall.rs` despacha as syscalls de socket/pipe para cá.
- **Conexão com Userland:** é o transporte que o servidor X11 (Fase 6) vai usar para falar com WM/terminal.

## 💡 Notas e Débitos Técnicos
- Só AF_UNIX (stream); AF_INET etc. → `-EAFNOSUPPORT` (97). Sem `SCM_RIGHTS` ainda (Fase 6, p/ passar o fd do framebuffer).
- Validado indiretamente na Fase 5 (BusyBox `sh` usa pipe p/ os comandos; `socketpair`/`pipe` nativos testados pelo shell).

# tmpfs.rs - tmpfs mínimo em RAM para /tmp/ (Fase 6)

**Caminho do Código:** `src/kernel/tmpfs.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [process.rs](process.rs.md) (`FD_TMP`)
**É dependência de:** [syscalls.rs](../compat/linux/syscalls.rs.md) (`open_tmp`, `link`, `unlink`, `mkdir`, `stat`), [syscall.rs](syscall.rs.md) (`FD_TMP` em read/write/lseek)

## 📌 Responsabilidade
- Um tmpfs mínimo em RAM para `/tmp/`: o initramfs é só de leitura, mas o Xfbdev precisa criar `/tmp/.tX0-lock` e `/tmp/.X11-unix/`. Sem ele o X falha com `Could not create lock file in /tmp/.tX0-lock`.

## ⚙️ Detalhes de Implementação
- **Limites:** até 16 arquivos, 4 KB cada, nome até 64 bytes (tabela estática, `TmpFile` com `#[derive(Copy, Clone)]` — sem isso o array `[TmpFile{...}; N]` não compila).
- **Funções:** `tmp_lookup` / `tmp_create` / `tmp_read` / `tmp_write` / `tmp_len` / `tmp_truncate` / `tmp_unlink` / `tmp_link` / `tmp_list_names`.
- **`tmp_link` copia o conteúdo** (o X usa `link()` para renomear `.tX0-lock` → `.X0-lock`).
- **`FD_TMP = 10`** (`process.rs`); `mod tmpfs;` em `main.rs`; read/write/lseek em `syscall.rs` tratam `FD_TMP` (via `entry.off`); `stat`/`stat_fd` tratam `/tmp` e arquivos tmpfs.
- **`do_openat` (`syscalls.rs`)** intercepta `/tmp/*` → `open_tmp` (cria/abre no tmpfs); `/tmp` sozinho abre como `FD_DIR` da raiz.

## 🔗 Interligações
- **Conexão com Kernel:** é a única área gravável do VFS; o resto do initramfs continua só de leitura.
- **Conexão com Userland:** o Xfbdev usa `/tmp/` para o lock file do display e o diretório de sockets Unix.

## 💡 Notas e Débitos Técnicos
- Validado no QEMU 2026-12-04 01:46: Xfbdev 1.19.6 sobe (lock file criado, sockets em `/tmp/.X11-unix/`).
- Limites fixos (16×4 KB) são suficientes para o X, mas não para uso geral; sem persistência (RAM, some no reboot); sem permissões de verdade (o X reclama `Mode of /tmp/.X11-unix should be set to 1777` — warning não-fatal).

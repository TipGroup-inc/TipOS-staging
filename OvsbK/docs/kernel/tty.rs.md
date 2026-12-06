# tty.rs - Disciplina de linha TTY (Fase 6)

**Caminho do Código:** `src/kernel/tty.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [syscall.rs](syscall.rs.md) (`do_read`/`do_write` do TTY), [process.rs](process.rs.md) (PCB, lflag)
**É dependência de:** [syscalls.rs](../compat/linux/syscalls.rs.md) (TCGETS/TCSETS, DSR), [syscall.rs](syscall.rs.md) (`do_read` raw, `poll`/`epoll`)

## 📌 Responsabilidade
- Disciplina de linha do TTY: modo raw via TCSETS (lflag aplicado; TCGETS devolve o lflag atual), `do_read` raw (bytes imediatos, sem esperar `\n`; ECHO se setado), resposta ao DSR `ESC[6n`.

## ⚙️ Detalhes de Implementação
- **Modo raw:** `do_read` raw devolve os bytes assim que chegam, sem esperar `\n`; ECHO ecoa se o lflag tiver ECHO.
- **DSR `ESC[6n`:** a resposta `ESC[{row};{col}R` é injetada na entrada (cursor rastreado da saída serial); `poll`/`epoll` veem o buffer injetado.
- **TCGETS** devolve o termios falso (60 bytes) com o lflag atual — o ash acha que é TTY interativo. **Não** voltar TCGETS para `-ENOTTY`: testado 2026-12-03, o ash sai 127 + `#PF` user.

## 🔗 Interligações
- **Conexão com Kernel:** o `lflag` vive no PCB; `do_read`/`do_write` do TTY passam por aqui.
- **Conexão com Userland:** o `ash` do BusyBox (e qualquer programa interativo) depende do modo raw + DSR para o line editing.

## 💡 Notas e Débitos Técnicos
- Validado no QEMU 2026-12-03 23:23: o `ash` interativo chega ao prompt, envia o DSR e lê a resposta.
- **Pendência conhecida:** depois de ler a resposta do DSR, o `ash` trava em userspace sem fazer mais syscall. Investigação mais funda do line editing pendente; não usar o atalho TCGETS → `-ENOTTY` (piora).

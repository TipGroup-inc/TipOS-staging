# keyboard.rs - Driver de teclado PS/2 (Fase 3)

**Caminho do Código:** `src/kernel/keyboard.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [main.rs](main.rs.md) (nada — só `core::arch::asm` para `in`/`out`)
**É dependência de:** [syscall.rs](syscall.rs.md) (`do_read` fd 0), [main.rs](main.rs.md) (threads init/child chamam `keyboard_poll`)

## 📌 Responsabilidade
- Ler bytes de teclado no controlador i8042 sem IRQ (polling) e expor caracteres ASCII para o `SYS_read` do kernel.

## ⚙️ Detalhes de Implementação
- **Portas**: comando 0x64, dados 0x60; status bit 0 = há saída, bit 5 = saída do mouse (AUX), bit 1 = input busy.
- **Tabelas**: `NORM`/`SHF` (scancode set 1). Os primeiros 122 valores são idênticos ao `keyboard.zig` do Redondo (verificado por script — as linhas do Zig não têm 16 entradas cada); os 6 últimos são 0 (scancodes 122–127 ignorados, mesmo comportamento do `code >= norm.len` do Zig). O tipo `[u8; 128]` impõe a contagem.
- **Máquina de estado**: `0xE0` (extended), release (bit 0x80), shift (0x2A/0x36), ctrl (0x1D, inclusive E0+0x1D), Ctrl+C → byte 3. Dois ring buffers de 256 bytes (chars + scancodes crus).
- **`keyboard_init()`**: lê o config byte (0x20), seta bits 0–1 (0x60, preservando o resto — o mouse usa 0xA8), habilita a porta (0xAB).
- **`keyboard_poll()`**: drena bytes pendentes; **só lê bytes com bit AUX == 0** — nunca rouba pacotes do mouse.
- **`keyboard_pop()`** / `keyboard_available()` / `keyboard_pop_raw()` / `keyboard_status()`.

## 🔗 Interligações
- **Conexão com Kernel:** `do_read` (fd 0) bloqueia em `keyboard_poll()` + `scheduler()` até haver tecla.
- **Conexão com Userland:** o shell lê o teclado via `read(0, buf, n)` (syscall 3).

## 💡 Notas e Débitos Técnicos
- Polling, sem IRQ (IRQ1 chega na Fase 4 com o PIC). Enquanto o kernel não chama `keyboard_poll()`, as teclas ficam no buffer do controlador.
- Sem suporte a layout (só US), sem Caps Lock/Num Lock, sem LEDs.
- Validado no host? Não — o driver faz I/O de porta, que só existe no QEMU. O `read` de teclado ainda não foi testado com tecla real (o teste da Fase 3 cobre write/EFAULT/yield/exit; o read será exercitado pelo shell na Fase 5).

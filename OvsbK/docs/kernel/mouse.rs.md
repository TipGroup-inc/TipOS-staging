# mouse.rs - Decodificador PS/2 (lógica pura)

**Caminho do Código:** `[src/kernel/mouse.rs]`
**Linguagem:** Rust
**Depende de:** nada (sem I/O, sem alocação) — só `spin::Mutex`
**É dependência de:** [main.rs](main.rs) (`selftest` no boot); futuro driver i8042 (Fase 4)

## 📌 Responsabilidade
- Portar a **lógica pura** do `mouse.zig` do Redondo: máquina de estados do
  pacote PS/2 de 3 bytes, interpretação de flags/botões, clamp de coordenadas
  e o buffer circular de bytes crus.
- Não faz I/O: o controlador i8042 (`inb`/`outb`, comandos AUX) fica fora e
  entra na Fase 4. O módulo recebe bytes prontos via `process_byte()`.

## ⚙️ Detalhes de Implementação
- `Mouse::process_byte(b)` — máquina de 3 estágios: o bit 3 (`SYNC_BIT`) do
  primeiro byte é o sincronizador; sem ele o byte é ignorado (mas vai ao buffer
  cru). Os dois bytes seguintes são sempre aceitos.
- `apply_packet()` — bits 6/7 do primeiro byte indicam overflow: o estado **não**
  muda, `overflow` liga e `overflow_count` incrementa. Caso contrário:
  `dx`/`dy` em complemento de dois (bit 4/5 = sinal), `x += dx`, `y -= dy`,
  com clamp em `[0, SCREEN_WIDTH-1]` / `[0, SCREEN_HEIGHT-1]`.
- `MouseState` expõe `x`, `y`, `buttons`, `overflow`, `present`, `overflow_count`.
- `read_raw()` devolve os bytes crus na ordem de chegada (buffer circular de 256).
- Estado global `MOUSE`, protegido por `spin::Mutex` (kernel single-thread).

## 🔗 Interligações
- **Conexão com Kernel:** `main.rs` roda `mouse::MOUSE.selftest()` no boot, que
  imprime no serial o resultado de pacotes conhecidos.
- **Conexão com Userland:** no futuro, o compositor lê o estado via syscall; o
  driver i8042 (Fase 4) chama `process_byte` com os bytes AUX.

## 💡 Notas e Débitos Técnicos
- Validado em host contra o `mouse.zig` do Redondo: 6 casos (pacote simples,
  overflow `0xC8`, bytes sem sync, dx negativo, dy negativo, clamp) + raw buffer
  reproduzem **exatamente** o estado do Zig.
- Armadilha documentada: o byte de overflow precisa do bit de sync — `0xC0`
  sozinho **não** inicia pacote; usar `0xC8` (sync | overflow).
- Pendente (Fase 4): `mouse_poll()` com `inb`/`outb` no i8042 e o reset AUX
  (`0xFF`, `0xF6`, `0xF4`), e a chamada a `virtio_gpu_cursor_move`.

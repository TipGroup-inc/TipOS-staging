# Mouse PS/2 - I/O do i8042 (Fase 4)

**Caminho do Código:** `src/drivers/ps2_mouse.rs`
**Linguagem:** Rust
**Depende de:** [../kernel/mouse.rs](../kernel/mouse.rs) (decodificador puro), [pic.rs](pic.rs) (flag de IRQ12)
**É dependência de:** [../kernel/main.rs](../kernel/main.rs.md) (`mouse_init` no kmain), [../kernel/syscall.rs](../kernel/syscall.rs.md) (read de /dev/input/mice, Fase 5)

## 📌 Responsabilidade
- Iniciar o mouse PS/2 no controlador i8042 (porta AUX) e drenar seus bytes para o decodificador puro de `mouse.rs`.
- Protocolo: 0xA8 (habilita 2a porta), config byte | 0x02 (IRQ do mouse, preservando o bit do teclado), reset 0xFF (ACK 0xFA + self-test 0xAA + ID), 0xF6 (defaults), 0xF4 (streaming).

## ⚙️ Detalhes de Implementação
- `mouse_init() -> bool`: sequencia do Redondo (`mouse.zig`); false sem dispositivo.
- `poll_hw() -> usize`: drena bytes com bit AUX (0x20) ligado e alimenta `MOUSE.process_byte`; nunca rouba bytes do teclado.
- `status()`: status cru do controlador (0x64).

## 🔗 Interligações
- **Conexão com Kernel:** `kmain` chama `mouse_init()`; as threads do kernel chamam `poll_hw()` a cada ciclo (o IRQ12 so marca a flag, nao drena).
- **Conexão com Userland:** o estado vai para o servidor X e o shell via `read` de `/dev/input/mice` (bytes crus) e via estado do mouse.

## 💡 Notas e Débitos Técnicos
- Validado no QEMU: `mouse_move 100 50` (HMP) move 640,400 -> 740,450 e gera 3 IRQs (um por byte do pacote). Com `-display none` o QEMU descarta o mouse: usar `-display vnc=:1` para testar movimento.

# Drivers - Modulos de hardware (Fase 4)

**Caminho do Código:** `src/drivers/mod.rs`
**Linguagem:** Rust
**Depende de:** [pic.rs](pic.rs), [ps2_mouse.rs](ps2_mouse.rs), [pci.rs](pci.rs), [virtio_gpu.rs](virtio_gpu.rs), [vesa.rs](vesa.rs)
**É dependência de:** [../kernel/main.rs](../kernel/main.rs.md)

## 📌 Responsabilidade
- Agrupar os drivers do kernel (PIC, mouse PS/2, PCI, virtio-gpu, VESA/fb).

## ⚙️ Detalhes de Implementação
- Re-exporta os modulos; `main.rs` usa `#[path = "../drivers/mod.rs"] mod drivers;`.

## 🔗 Interligações
- **Conexão com Kernel:** todos os drivers sao chamados do `kmain` (Fase 4), antes do userland.
- **Conexão com Userland:** via syscalls (fb0, input) — nunca diretamente.

## 💡 Notas e Débitos Técnicos
- `src/drivers/.gitkeep` foi mantido da base (diretorio vazio na `orra`).

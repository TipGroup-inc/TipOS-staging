# PCI - Espaco de configuracao (Fase 4)

**Caminho do Código:** `src/drivers/pci.rs`
**Linguagem:** Rust
**Depende de:** nada (portas 0xCF8/0xCFC)
**É dependência de:** [virtio_gpu.rs](virtio_gpu.rs) (procura o device, le BARs e capabilities), [vesa.rs](vesa.rs) (BAR0 da VGA padrao p/ DISPI)

## 📌 Responsabilidade
- Ler/escrever o espaco de configuracao PCI pelo mecanismo #1 (portas 0xCF8/0xCFC).
- `find(vendor, device)`: varre bus 0..255, dev 0..31, func 0..7.
- `bar_address`: BAR com parte alta se 64-bit.

## ⚙️ Detalhes de Implementação
- `read32/read8/read16/write32`: endereco 0x80000000 | bus<<16 | dev<<11 | func<<8 | (reg & 0xFC).
- `find`: ignora `0xFFFF` (slot vazio).

## 🔗 Interligações
- **Conexão com Kernel:** usado so na inicializacao dos drivers (kmain), antes do userland.
- **Conexão com Userland:** nenhuma.

## 💡 Notas e Débitos Técnicos
- Sem suporte a MSI/MSI-X nem a PCI Express extendido (suficiente para virtio-gpu e VGA no QEMU).

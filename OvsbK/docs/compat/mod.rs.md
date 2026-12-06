# compat/mod.rs - Camada de compatibilidade (Reboot.md §8)

**Caminho do Código:** `src/compat/mod.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [linux/mod.rs](linux/mod.rs.md)
**É dependência de:** [main.rs](../kernel/main.rs.md) (`mod compat`)

## 📌 Responsabilidade
- Raiz da camada de compatibilidade Linux/Unix: traduz interfaces Linux para o kernel nativo ORRA (ver Reboot.md §8).

## ⚙️ Detalhes de Implementação
- Só reexporta o submódulo `linux` (modo `syscall` via STAR/LSTAR).

## 🔗 Interligações
- **Conexão com Kernel:** o dispatch nativo ([syscall.rs](../kernel/syscall.rs.md)) é reutilizado pela tradução.
- **Conexão com Userland:** binários Linux futuros (Xorg, openbox) entram por aqui.

## 💡 Notas e Débitos Técnicos
- VFS, dispositivos e linker dinâmico são Fases 5–6 (ver Reboot.md §8.2).

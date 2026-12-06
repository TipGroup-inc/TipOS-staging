# linux/mod.rs - Compatibilidade Linux (Reboot.md §8)

**Caminho do Código:** `src/compat/linux/mod.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [star.rs](star.rs.md)
**É dependência de:** [mod.rs](../mod.rs.md)

## 📌 Responsabilidade
- Agrupar a compatibilidade Linux: modo `syscall` via STAR/LSTAR (`star.rs`).

## ⚙️ Detalhes de Implementação
- Só reexporta o submódulo `star`.

## 🔗 Interligações
- **Conexão com Kernel:** ver [star.rs](star.rs.md).
- **Conexão com Userland:** ver [star.rs](star.rs.md).

## 💡 Notas e Débitos Técnicos
- O carregador ELF (binfmt), `fork`/`execve` e o VFS são Fases 5–6.

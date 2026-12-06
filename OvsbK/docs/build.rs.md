# build.rs - Build script do kernel Rust

**Caminho do Código:** `build.rs`
**Linguagem:** Rust (host - roda no `cargo build` antes de compilar o kernel)
**Depende de:** `nasm` no PATH, [src/boot/boot.asm](boot/boot.asm.md), [src/boot/linker.ld](boot/linker.ld.md)
**É dependência de:** crate `ovsbos-orra` (injeta `boot.o` na linkagem)

## 📌 Responsabilidade
- Montar o bootstrap assembly (`nasm -f elf64`) e anexá-lo à linkagem do kernel via `cargo:rustc-link-arg`.

## ⚙️ Detalhes de Implementação
- `Command::new("nasm")` → `$OUT_DIR/boot.o`; falha com mensagem clara se o `nasm` faltar.
- `println!("cargo:rustc-link-arg={out}/boot.o")` — o `rust-lld` linka o `.o` junto ao objeto Rust.
- `rerun-if-changed` em `boot.asm` e `linker.ld` (re-monta/religa quando mudam).

## 🔗 Interligações
- O `boot.o` fornece: header Multiboot2, subida ao Long Mode, wipe do `.bss`, `call kmain` e os símbolos `__bss_start`/`__bss_end` (linker script).
- `.cargo/config.toml` define o `rustflags` com `-Tsrc/boot/linker.ld` e `relocation-model=static`.
- Artefatos ficam em `target/` (gitignored); a raiz nunca recebe `.o` solto.

## 💡 Notas e Débitos Técnicos
- Depende do `nasm` do sistema (presente no ambiente de dev).

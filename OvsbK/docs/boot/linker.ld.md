# Linker script — Layout de memória do kernel

**Caminho do Código:** `[src/boot/linker.ld]`
**Linguagem:** Script GNU ld
**Depende de:** [boot.asm](boot.asm.md) (fornece `ENTRY(_start)`)
**É dependência de:** [boot.asm](boot.asm.md) (busca o símbolo `_start`), crate `ovsbos-orra` (aplicado via `.cargo/config.toml`)

## 📌 Responsabilidade
- Definir o **endereço de carregamento** `0x08000000` e o layout das seções do kernel.
- Fixar `ENTRY(_start)` como ponto de entrada.
- Expor `__bss_start`/`__bss_end` para o wipe do `.bss` no `boot.asm`.

## ⚙️ Detalhes de Implementação
- `ENTRY(_start)` -> bootstrap em Assembly.
- `.multiboot`: primeira seção do ELF (header Multiboot2 nos primeiros 32 KiB).
- `.text`, `.rodata`, `.data`, `.got`, `.data.rel.ro`: código e dados do Rust.
- `.paging`: tabelas de paginação (pml4, pdp, pd) do `boot.asm`.
- `.eh_frame*`: frames de exceção (declarados para não virarem órfãs entre `.paging` e `.bss`).
- `.bss` (NOLOAD) entre `__bss_start` e `__bss_end`: stack do bootstrap e estáticas Rust.
- `__heap_start`/`__heap_end`: delimitam o heap de 1 MB usado pelo alocador free-list (Fase 2, `memory.rs`).
- `/DISCARD/`: `.comment`, `.note.*`.

## 🔗 Interligações
- **Conexão com Boot:** `boot.asm` define `_start` que o ld usa como entry; wipe do `.bss` usa `__bss_start`/`__bss_end`.
- **Linkagem:** `-Tsrc/boot/linker.ld` no `.cargo/config.toml` (rustflags do target `x86_64-unknown-none`).

## 💡 Notas e Débitos Técnicos
- **TODAS** as seções devem ser declaradas aqui: seções órfãs seriam inseridas entre `.paging` e `.bss` e fariam `__bss_start` apontar para elas (wipe zeraria strings do kernel).
- `relocation-model=static` é obrigatório: sem ele o rust-lld liga em PIE e rejeita relocações absolutas do `boot.asm`.

# Boot — Bootstrap em Assembly Multiboot2 + Long Mode

**Caminho do Código:** `[src/boot/boot.asm]`
**Linguagem:** NASM Assembly (32-bit -> 64-bit)
**Depende de:** [main.rs](../kernel/main.rs.md) (fornece `kmain` e `serial_putchar`), [linker.ld](linker.ld.md) (`ENTRY(_start)`)
**É dependência de:** [main.rs](../kernel/main.rs.md) (chamada `kmain`)

## 📌 Responsabilidade
- Entregar o kernel ao GRUB2 via **Multiboot2**: cabeçalho (magic, flags, checksum) e tags (framebuffer + fim).
- Configurar o **stack** e salvar `magic` + ponteiro `mb_info` antes de entrar no modo 64-bit.
- Ativar o **Long Mode**: `cr4` (PAE/OSFXSR/OSXMMEXCPT), `cr3` (PML4), `EFER.LME` (rdmsr/wrmsr), `CR0.PG|PE`.
- Carregar o **GDT** e executar um `far jump` para `_start64`.
- Entrar em modo 64-bit: segmentos, limpeza `.bss`, chamada de `kmain` (Rust) com `edi = magic`, `esi = mb_info`.
- Manter o kernel vivo se `kmain` retornar (`cli; hlt`).

## ⚙️ Detalhes de Implementação
- `_start` (bits 32): stack -> markers `serial_putchar` ('B','K') -> `saved_magic`/`saved_mbinfo` -> `cr4` -> `cr3` (PML4) -> `EFER.LME` -> `CR0.PG|PE` -> `lgdt` -> `jmp 0x08:_start64`.
- `_start64` (bits 64): segmentos `ax=0x10` -> limpeza de `.bss` via `rep stosb` -> `call kmain` -> `cli; hlt`.
- Tabela GDT: `gdt64` (`null`, code64 ring0, data64 ring0, **code64 ring3**, **data64 ring3**, **code64 ring3 duplicado em 0x28**) + slot TSS (`0x30`, preenchido por `tss.rs` na Fase 3). O segmento duplicado em 0x28 existe para o SYSRET do modo Linux (ver `star.rs`): o SYSRET deriva CS = base+16 e SS = base+8, então CS=0x18/SS=0x20 não funcionaria — com base 0x18, CS=0x28|3 e SS=0x20|3.
- Tabela de paginação 4 níveis: `pml4_table` -> `pdp_table` -> `pd_table` (2MB pages, flags `0x87` = Present|R/W|User|PS, identity `0x00000000..0x3FFFFFFF`) — o bit **User** permite o acesso do **Ring 3** (userland).
- `.bss`: `stack_bottom`/`stack_top` (16 KB) para o stack do bootstrap.

## 🔗 Interligações
- **Conexão com Kernel:** chama `kmain` (Rust) com `edi = saved_magic`, `rsi = saved_mbinfo`; `main.rs` exporta `kmain`. Também chama `serial_putchar` (exportado em `main.rs`) para markers de debug.
- **Conexão com Userland:** nenhuma direta — é bootstrap; a GDT e o mapa User do PD preparam o **Ring 3** futuro.
- **Linkagem:** `ENTRY(_start)` (linker.ld) aponta para `_start` (Assembly); montado pelo [build.rs](../build.rs.md).

## 💡 Notas e Débitos Técnicos
- Os markers 'B'/'K' são chamados em **modo 32-bit**; `serial_putchar` em Rust usa só `out` (funciona nos dois modos).
- **Bug corrigido em 2026-12-03 (o "boot não estava legal")**: o código era `mov edi, 'B'; call serial_putchar` — em NASM o `;` é comentário até o fim da linha, então o `call` era descartado em silêncio e os markers nunca saíam (o `boot.o` nem referenciava `serial_putchar`). Corrigido separando em linhas próprias; `BK` agora aparece no serial.
- **ISO não-bootável (2026-12-03)**: o `grub-mkrescue` gerou uma ISO sem imagem de boot El Torito porque só `grub2-common` estava instalado — faltava `grub-pc-bin`. O SeaBIOS falhava com `Could not read from CDROM (code 0004)` e caía no iPXE. Com `grub-pc-bin`, a ISO (5,1 MB) boota no QEMU. O Makefile precisa listar `grub-pc-bin` entre os pacotes exigidos.
- O slot TSS (`gdt_tss_slot`, 0x30) é preenchido por `tss.rs` na Fase 3 (`ltr 0x30`).
- Herdado do Redondo — não alterar contratos (magic Multiboot2, ABI `kmain`).

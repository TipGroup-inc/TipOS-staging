# idt.rs - Interrupt Descriptor Table (Fase 3)

**Caminho do Código:** `src/kernel/idt.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [syscall_entry.asm](syscall_entry.asm.md) (stubs `isr_stub_*`, `isr_syscall_stub`), [syscall.rs](syscall.rs.md) (`syscall_dispatch`, `isr_default`), [boot.asm](../boot/boot.asm.md) (seletor 0x08 code64 ring0)
**É dependência de:** [main.rs](main.rs.md) (`kmain` chama `idt::init()` na Fase 3)

## 📌 Responsabilidade
- Definir a IDT de 256 entradas (16 bytes cada, gate 64-bit).
- Mapear os vetores 0..31 (exceções da CPU) para os stubs de `syscall_entry.asm` com DPL=0.
- Mapear o vetor 0x80 (`int 0x80`, syscall nativa) para `isr_syscall_stub` com **DPL=3** (o Ring 3 pode disparar).
- Carregar a IDT com `lidt`.

## ⚙️ Detalhes de Implementação
- **`IdtEntry`**: `offset_low | selector | ist | flags | offset_mid | offset_high | reserved`; flags = `0x80 | (DPL<<5) | 0x0F` (present + trap gate 64-bit, como no Redondo).
- **`Idtr`**: `limit` (u16) + `base` (u64), `repr(C, packed)`.
- **`init()`** (`unsafe`, chamar uma vez em Ring 0): preenche as 256 entradas (as 32 primeiras com os stubs, 0x80 com DPL=3, resto zero), monta o `Idtr` e executa `lidt`.
- Os stubs são `extern "C"` declarados em Rust e definidos em NASM; o endereço vai para `usize` via `as *const () as usize` (o lint proíbe cast direto de função para inteiro).

## 🔗 Interligações
- **Conexão com Kernel:** a CPU usa esta IDT em toda interrupção/exceção; o vetor 0x80 é a porta de entrada das syscalls nativas.
- **Conexão com Userland:** sem o DPL=3 no vetor 0x80, `int 0x80` em Ring 3 daria #GP.

## 💡 Notas e Débitos Técnicos
- Vetores 32..127 e 129..255 estão zerados (sem handler): uma IRQ de hardware neles dá #GP/#DF até a Fase 4 (quando houver PIC/APIC e handlers). O RFLAGS do frame usa IF=0, então IRQs não chegam por ora.
- `isr_default` (em syscall.rs) só loga e para — não há recuperação de exceção.

## Fase 4 — IRQs
- Vetores 0x20 (IRQ0 timer, mascarado), 0x21 (IRQ1 teclado) e 0x2C (IRQ12 mouse) registrados como **interrupt gates** (0x0E, DPL=0) em `init()`, com stubs `isr_irq_32/33/44` em `syscall_entry.asm`.
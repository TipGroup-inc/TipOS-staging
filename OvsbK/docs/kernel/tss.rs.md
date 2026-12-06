# tss.rs - Task State Segment (Fase 3)

**Caminho do Código:** `src/kernel/tss.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [boot.asm](../boot/boot.asm.md) (slot `gdt_tss_slot` em 0x30, segmento code3 duplicado em 0x28), [main.rs](main.rs.md) (`serial_putchar` — não, só `asm!`)
**É dependência de:** [main.rs](main.rs.md) (`kmain` chama `tss::init()`), [star.rs](../compat/linux/star.rs.md) (`irq_stack_top()` — stack do stub `syscall`)

## 📌 Responsabilidade
- Definir a TSS de 104 bytes no layout x86-64.
- Preencher o descritor de 16 bytes no slot `gdt_tss_slot` (**0x30**) da GDT e carregar com `ltr 0x30`.
- Prover a stack de IRQ (`irq_stack`, 8 KB): sem TSS carregada, uma interrupção vinda do Ring 3 (`int 0x80`) não tem para onde trocar a stack — a CPU usa `TSS.rsp0` ao entrar em Ring 0.

## ⚙️ Detalhes de Implementação
- **`Tss`** (`repr(C, packed)`): `reserved0: u32` em 0, **`rsp0: u64` em 4** (não 0 — o QEMU lê rsp0 em `tr.base + 8*level + 4`; com rsp0 no offset 0 ele lia a metade alta zero e o push caía em CR2=-8, bug do Redondo), `rsp1/rsp2`, `reserved1`, `ist1..7`, `reserved2/3`, `iomap_base` = 104 (sem bitmap de I/O).
- **`TSS_SELECTOR = 0x30`**: a GDT ganhou um segmento de código Ring 3 duplicado em 0x28 (para o SYSRET do modo Linux — ver star.rs), então o slot do TSS é 0x30, não 0x28 como no Redondo.
- **`init()`** (`unsafe`): `rsp0` = topo da `irq_stack` (16-alinhado), descritor montado byte a byte com `write_volatile` (o hardware lê o descritor; o compilador não pode eliminar as escritas como dead-store — no Zig o mesmo problema exigia `var` + barreira), depois `ltr 0x30`.
- **`irq_stack_top()`**: topo da stack de IRQ; usado também pelo stub `syscall` do modo Linux.
- **`set_kernel_stack(top)`**: atualiza `rsp0` (futuro: stack por processo).

## 🔗 Interligações
- **Conexão com Kernel:** `int 0x80` e exceções vindas do Ring 3 trocam a stack para `rsp0`; sem isso o kernel não receberia syscalls.
- **Conexão com Userland:** nenhuma direta — a TSS é invisível ao Ring 3.

## 💡 Notas e Débitos Técnicos
- Uma única TSS/stack de IRQ para todos os processos (single-core, cooperativo). Com preempção (Fase 4) cada CPU/processo pode precisar da sua.
- ISTs (ist1..7) estão zerados — nenhum gate usa IST por ora.

# PIC 8259 - Remap e despacho de IRQ (Fase 4)

**Caminho do Código:** `src/drivers/pic.rs`
**Linguagem:** Rust
**Depende de:** [syscall_entry.asm](../kernel/syscall_entry.asm.md) (stub `irq_common`)
**É dependência de:** [syscall.rs](../kernel/syscall.rs.md) (`irq_dispatch`), [main.rs](../kernel/main.rs.md) (`kmain` chama `pic::init()`)

## 📌 Responsabilidade
- Remapear o PIC 8259 para os vetores 0x20 (master) e 0x28 (slave), porque 0..31 sao excecoes da CPU.
- Fazer EOI e despachar IRQ0 (timer), IRQ1 (teclado) e IRQ12 (mouse).
- Expor contadores e flags atomicas de IRQ para diagnostico.

## ⚙️ Detalhes de Implementação
- `init()`: ICW1..ICW4, mascaras master 0xF9 (so IRQ1 + cascata) e slave 0xEF (so IRQ12). IRQ0 (timer) fica mascarado: sem preempcao ate a Fase 4.5.
- `irq_dispatch(vector)`: incrementa contadores (`IRQ_KBD_COUNT`, `IRQ_MOUSE_COUNT`, `IRQ_TICKS`, `IRQ_SPURIOUS_COUNT`), marca `KBD_IRQ_PENDING`/`MOUSE_IRQ_PENDING` (AtomicBool) e chama `eoi`.
- `eoi(irq)`: IRQ>=8 precisa de EOI no slave e no master.

## 🔗 Interligações
- **Conexão com Kernel:** o stub `irq_common` chama `irq_dispatch` (syscall.rs) com o frame; o PIC e programado antes de qualquer processo user rodar com IF=1.
- **Conexão com Userland:** nenhuma direta — o userland sente as IRQs via `read(0)` (teclado) e `/dev/input/mice` (mouse).

## 💡 Notas e Débitos Técnicos
- O handler de IRQ NAO toca em serial, buffers nem locks: so atomicos. Quem drena o hardware sao as funcoes de polling em contexto de thread (sem isso, um IRQ interrompendo uma thread com o `spin::Mutex` do mouse travava o kernel).
- IRQ0 (timer) mascarado: o escalonador continua cooperativo; a preempcao por timer e debito futuro.

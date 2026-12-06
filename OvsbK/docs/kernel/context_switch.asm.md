# context_switch.asm - Context switch + entrada no Ring 3 (Fase 3)

**Caminho do Código:** `src/kernel/context_switch.asm`
**Linguagem:** NASM (x86-64)
**Depende de:** [process.rs](process.rs.md) (layout de `Regs`, offsets)
**É dependência de:** [build.rs](../build.rs.md) (monta com NASM e linka), [process.rs](process.rs.md) (`scheduler`, `enter_userland`)

## 📌 Responsabilidade
- `context_switch(cur, next)`: troca de contexto entre dois processos de kernel (System V: `rdi` = `*mut Regs` atual, `rsi` = `*const Regs` próximo).
- `enter_userland_asm(regs)`: entrada no Ring 3 via `iretq` (nunca retorna).

## ⚙️ Detalhes de Implementação
- **Semântica push+ret** (corrige o vazamento de pilha da Fase 2 do Redondo): salva `rip` = endereço de retorno do `call` (em `[rsp]`) e `rsp` = `rsp+8` no PCB atual; restaura o próximo PCB e faz push do `rip` salvo + `ret` — o próximo processo "retorna" do `context_switch` para o epílogo do `scheduler`, exatamente como se o `call` tivesse voltado. Processos recém-criados têm `rip` = entrada e `rsp` = topo: o push+ret entra na thread com `rsp` = topo na primeira vez, sem vazar pilha depois.
- Salva o `rbx` real do chamador antes de usá-lo como base do próximo PCB (rbx é callee-saved; sem isso o contador da thread virava lixo após o primeiro switch).
- Restaura `rflags` via `push`/`popfq` e **limpa o bit IF (0x200)**: sem suporte a IRQ até a Fase 4, IF=1 entregaria IRQs pendentes em gates 32+ zerados.
- **Offsets de `Regs`**: rax 0, rbx 8, rcx 16, rdx 24, rdi 32, rsi 40, rbp 48, rsp 56, r8 64, r9 72, r10 80, r11 88, r12 96, r13 104, r14 112, r15 120, rip 128, rflags 136, cs 144, ss 152, ds 160, es 168, fs 176, gs 184 — devem casar exatamente com `process.rs`.
- **`enter_userland_asm`**: `mov rsp, [rdi+56]` (regs.rsp aponta para o frame de `iretq` montado por `create_user_process`: `[RIP, CS 0x1B, RFLAGS, RSP, SS 0x23]`) e `iretq`.

## 🔗 Interligações
- **Conexão com Kernel:** é o coração do escalonador cooperativo (`scheduler()` → este arquivo → thread seguinte).
- **Conexão com Userland:** `enter_userland_asm` é o único caminho de Ring 0 para Ring 3.

## 💡 Notas e Débitos Técnicos
- `cs`/`ss`/`ds`/`es`/`fs`/`gs` de `Regs` nunca são restaurados aqui (só `rip`/`rsp`/`rflags` + regs de uso geral) — os valores de `cs`/`ss` só importam no frame de `iretq` do `create_user_process`.
- Validado no QEMU: I1/C2 alternando (round-robin) após o `exit` do processo de teste.

## Fase 4 — IF preservado
- O `and r15, 0xfffffffffffffbff` (limpar IF na restauracao dos rflags) foi removido: com o PIC remapeado e os vetores 0x20/0x21/0x2C validos, o IF e preservado no context switch.
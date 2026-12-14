<!-- moe moe kyun <3 -->
# Plano: organizar a ABI de syscall (int 0x80 hoje, `syscall` quando precisar)

> **Status:** plano. Nenhuma mudança de comportamento feita por este doc.
> Complementa `docs/SYSCALL-FRAME-LAYOUT.md` (que descreve o frame de return
> ao ring 3) e o plano do espaço de endereço por processo
> (`CR3-COW-PLANO.md`).

## Por que

O `int 0x80` é uma ABI boa o suficiente hoje, mas a implementação está
**espalhada** e amarrada ao número do vetor. Trocar de instrução (para
`syscall`/`sysret`) mais tarde vira uma caçada em vez de uma tarde de
trabalho. Este plano centraliza o contrato e desacopla entrada, dispatch e
retorno para a troca ser mecânica.

## Estado atual (verificado no código)

### Caminho nativo (`int 0x80`)

- `syscall_entry.asm:152` `isr_syscall_stub` só empurra `0x80` e cai no
  `isr_common`.
- `syscall_entry.asm:182` o `isr_common` compara `frame.vector == 0x80` e
  desvia para `.Lsyscall`; todo o resto vira `isr_default`.
- `syscall.rs:1947` `syscall_dispatch(frame)` faz `match f.rax` e escreve o
  retorno em `f.rax`; o `iretq` é feito pelo asm.
- Números em constantes `SYS_*`, argumentos em `rdi/rsi/rdx/r10/r8/r9`,
  erro como `-errno` (ex.: `errno(-38)` = ENOSYS).

### Caminho Linux (`syscall`)

- `syscall_entry.asm:269` `linux_syscall_entry` salva o estado em
  `linux_frame` + `linux_user_rip/rflags/rsp`, reordena os args Linux →
  System V e chama `linux_syscall_dispatch`.
- O retorno é `sysretq`, com alvos pendentes para `execve`
  (`linux_execve_pending`) e `sigreturn` (`linux_sigreturn_pending`).
- Estado por processo (`linux_frame`, `linux_user_*`) vive no PCB e é
  salvo/restaurado no escalonador.

### Wrappers no userland (duplicados)

| arquivo | o que tem |
|---|---|
| `userland-tipos/shell/main.c:55` | `syscall3`/`syscall6` inline |
| `userland-tipos/hotspot/os_tipos/tipos_abi.hpp:43` | `syscall3`/`syscall6` inline (a JVM usa estes) |
| `userland-tipos/tests/sigtest.c:18` | inline próprio |
| `userland-tipos/tests/futextest.c:24` | inline próprio |

### Acoplamentos que importam na transição

- **Frame de retorno**: `int 0x80` entrega um frame de iretq completo;
  `syscall` não troca stack nem entrega `RSP/SS`. A entrega de sinais
  (`process::deliver_signal`) lê o error code e o RIP do frame.
- **Retorno de sinal**: `sigreturn` reescreve o frame; com `sysret` o
  retorno de sinal precisa forçar iretq (o Linux faz isso).
- **Estado por-CPU**: `syscall` exige `swapgs`/estado por-CPU num SMP;
  `int 0x80` não.
- **Vetor como identidade**: hoje `0x80` é ao mesmo tempo instrução e
  discriminador no asm.

## Contrato da ABI (o que NÃO pode mudar)

1. Número da syscall em `rax`; args 1..6 em `rdi/rsi/rdx/r10/r8/r9`.
2. Retorno em `rax`; erro é `-errno` (nunca misturado com sucesso).
3. O kernel pode clobberar `rcx`/`r11` (reservados pela ABI).
4. Todo ponteiro do user é validado (`user_range_ok`) antes do acesso.
5. **O número do vetor não faz parte do contrato.** O userland não deve
   saber se é `int 0x80` ou `syscall`.

## Fases

### Fase 0 — congelar o contrato num header único

- Criar `userland-tipos/include/tipos_syscall.h` (C) com:
  - os `SYS_*` num só lugar;
  - protótipos (`sys_write`, `sys_read`, ...);
  - `static inline long __tipos_syscall3/6(...)` com o `int $0x80` (ou o
    que vier depois);
  - variante C++ (`tipos_abi.hpp` passa a incluir/derivar daqui).
- **Aceite:** shell, testes e JVM compilam usando o header; nenhum
  `int $0x80` inline fora dele.

### Fase 1 — kernel: entrada separada do dispatch

- Criar `native_syscall_entry` próprio (sem `push 0x80` nem `cmp` no
  `isr_common`); `isr_common` volta a ser só exceção/IRQ.
- O dispatch em Rust passa a ser chamado direto pelo novo stub, com o
  frame que ele mesmo monta.
- **Aceite:** mesma saída de serial, `desktop=1 EXC=0`, JVM `Hello=1`.
  Nenhuma regressão funcional; só menos acoplamento.

### Fase 2 — abstrair o retorno

- Uma função/asm `syscall_return(frame)` que hoje só faz `iretq`, mas
  concentra a decisão (iretq vs sysret; sinal pendente força iretq).
- **Aceite:** um lugar só decide o caminho de volta; testes verdes.

### Fase 3 (quando valer) — entry `syscall` nativo

- Um segundo stub nativo via `syscall` usando o mesmo dispatch e o mesmo
  contrato, atrás de flag de build.
- O `int 0x80` continua existindo como compatibilidade.
- **Aceite:** rodar a matriz de testes pelos DOIS caminhos (nativo
  int/syscall × Linux) sem diferença de comportamento observável.

### Fase 4 — regressão automatizada

- O harness de boot headless (qemu + grep no serial) roda um caso por
  caminho de entrada. Sem isso, a abstração apodrece.

## Riscos e armadilhas

- **Sinal**: não migrar o retorno de sinal para `sysret`; sempre iretq
  quando há sigframe (é o que o Linux faz).
- **execve/sigreturn pendentes**: o caminho Linux já tem alvos próprios;
  o nativo precisa do equivalente quando ganhar `syscall`.
- **SMP**: `swapgs` e estado por-CPU têm que existir antes do `syscall`
  nativo em vários CPUs.
- **Não fazer no meio de outra mudança grande** (COW, GC): uma mudança de
  cada vez, com a árvore verde entre elas.
- **Não reescrever o caminho Linux**: ele funciona e é a prova de que o
  `syscall` é viável; o nativo deve se inspirar nele, não duplicá-lo.

## Ordem recomendada

1. Fase 0 + 1 (baratas, sem risco de comportamento) agora.
2. Fase 2 quando o cidadão mexer em sinal/fork de novo.
3. Fase 3 só quando houver hardware real ou SMP para justificar a
   complexidade.

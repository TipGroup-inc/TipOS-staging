# syscall_entry.asm - Stubs de interrupcao + entradas de syscall (Fase 3)

**Caminho do Código:** `src/kernel/syscall_entry.asm`
**Linguagem:** NASM (x86-64)
**Depende de:** [syscall.rs](syscall.rs.md) (`syscall_dispatch`, `isr_default`), [star.rs](../compat/linux/star.rs.md) (`linux_syscall_dispatch`, `linux_kernel_stack_top`), [idt.rs](idt.rs.md) (enderecos dos stubs)
**É dependência de:** [build.rs](../build.rs.md) (monta com NASM e linka), [idt.rs](idt.rs.md), [tss.rs](tss.rs.md) (a CPU troca a stack para `TSS.rsp0` na entrada)

## 📌 Responsabilidade
- Stubs 0..31 (exceções da CPU) e stub do vetor 0x80 (`int 0x80`).
- `isr_common` / `isr_common_err`: salvam os 15 registradores, montam o `Frame`, despacham para o Rust, restauram e fazem `iretq`.
- `linux_syscall_entry`: entrada da instrução `syscall` (modo Linux, STAR/LSTAR).

## ⚙️ Detalhes de Implementação
- **Frame** (a partir de rsp, crescente): r15, r14, r13, r12, r11, r10, r9, r8, rdi, rsi, rbp, rbx, rdx, rcx, rax, vector (vector em +120). `isr_common_err` descarta também o error code da CPU antes do `iretq`.
- **Desvio deliberado do Redondo — alinhamento de pilha (o conserto da Fase 3)**: o `isr_common` do Redondo empilha vetor + 15 regs = 128 bytes; vindo do Ring 3 (TSS.rsp0 16-alinhado), após o frame de 40 bytes da CPU o rsp fica 8 (mod 16) no `call` do handler — viola a System V ABI (rsp 0 mod 16 antes do call) e pode dar #GP em `movaps` dentro do Rust. Aqui, depois dos pushes e de `mov rdi, rsp`, faz-se `and rsp, -16` antes do call (e `mov rsp, rdi` depois, para restaurar o rsp exato antes dos pops). O frame (apontado por rdi) não muda: só a pilha temporária do call fica alinhada. Funciona para entrada vinda do Ring 3 e do Ring 0, com ou sem error code.
- **`linux_syscall_entry`**: na entrada, `rcx` = RIP do usuário, `r11` = RFLAGS, `rsp` = RSP DO USUÁRIO (a instrução `syscall` **não** troca de stack). O stub guarda o rsp do usuário num slot estático (`.bss`, single-core, sem preempção), troca para a stack do kernel (`linux_kernel_stack_top` = topo da irq_stack), empilha RIP/RFLAGS/RSP do usuário, traduz a ABI Linux (arg4 em `r10`) para System V (arg4 em `rcx`) e chama `linux_syscall_dispatch(num, a1..a6)` — a6 vai pela pilha. Depois restaura tudo e faz `sysretq`. Salva os registradores do usuário em `linux_frame` (estático) antes de reordenar os args — o dispatcher/fork/execve os lê de lá.
- **Bug real corrigido (2026-12-03): ponteiro do frame em `rdi` (caller-saved) era sobrescrito pelo handler Rust** — em `isr_common`/`isr_common_err`/`irq_common`, o ponteiro do frame agora fica em `rbx` (callee-saved, preservado pelo handler por ABI): `mov rbx, rsp` antes do call, `mov rsp, rbx` depois. Antes, com a expansão da Fase 5 o compilador passou a sobrescrever `rdi` e o `iretq` recebia `rsp=0x9a` (triple fault).
- **Bug real corrigido (2026-12-03): `sysretl` em vez de `sysretq`** — o NASM monta `sysret` como `0f 07` (32-bit, `sysretl`); os dois retornos do stub Linux agora usam `db 0x48, 0x0f, 0x07` (`sysretq`, 64-bit). O NASM não aceita o mnemônico `sysretq` (trata como label e o build falha). O `sysretl` voltava em modo compatibilidade (32-bit) e o userland 64-bit decodificava lixo (`EXC vec=14 rip=0x1` no BusyBox).
- **Bug real corrigido (2026-12-03): `.Lnoexec` restaura os registradores do usuário** — após os pops (`rdx`=RSP, `r11`=RFLAGS, `rcx`=RIP), restaura do `linux_frame` (r15@0x00, r14@0x08, r13@0x10, r12@0x18, r10@0x28, r9@0x30, r8@0x38, rdi@0x40, rsi@0x48, rbp@0x50, rbx@0x58), depois `mov rsp, rdx`, depois `mov rdx, [rel linux_frame+0x60]` (rdx por último porque segurava o RSP); `rax` (retorno) e `rcx`/`r11` (sysret) não são tocados. Sem isso o `ls` perdia o fd no `mmap` e o `getdents64(0)` dava `-ENOTDIR`. O caminho execve não restaura (o programa novo começa do zero).
- **Bug real corrigido (2026-12-03): `switch_to_user_first` como `->!` punha `int3` após o call** — o ponto de retomada do processo caía no `int3` (`EXC vec=3` #BP). Agora é função normal com `return;` após o call no scheduler.

## 🔗 Interligações
- **Conexão com Kernel:** é a fronteira ASM→Rust de toda interrupção e syscall.
- **Conexão com Userland:** `int 0x80` (DPL=3) e `syscall` (STAR/LSTAR) são as duas portas de entrada do Ring 3.

## 💡 Notas e Débitos Técnicos
- O slot `saved_user_rsp` é seguro só porque o kernel é single-core e cooperativo (sem preempção/IRQs). Com preempção, cada CPU precisa do seu (GS base).
- O stub `syscall` confia que `linux_kernel_stack_top` foi programado por `star::init()` antes do primeiro uso.

## Fase 4 — stubs de IRQ
- `isr_irq_32/33/44` + `irq_common`: empurram o vetor, chamam `irq_dispatch` (Rust, syscall.rs) com o frame em `rdi` e voltam com `iretq`. Mesma disciplina de alinhamento de pilha da Fase 3.
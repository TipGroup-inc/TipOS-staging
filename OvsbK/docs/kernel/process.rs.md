# process.rs - Process Manager (Fase 3)

**Caminho do Código:** `src/kernel/process.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [memory.rs](memory.rs.md) (alocador global — PCBs via `alloc_zeroed`), [context_switch.asm](context_switch.asm.md) (`context_switch`, `enter_userland_asm`)
**É dependência de:** [main.rs](main.rs.md) (threads init/child, `enter_userland`), [syscall.rs](syscall.rs.md) (FDs, `scheduler` em read/yield/exit)

## 📌 Responsabilidade
- Estado de processo, PCB e escalonador round-robin cooperativo com context switch real.
- Tabela de file descriptors por processo (compartilhada com as syscalls).
- Criação de processos de kernel e de userland (Ring 3, com frame de `iretq`).
- Entrada no Ring 3 via `iretq`.

## ⚙️ Detalhes de Implementação
- **`ProcState`**: `Running`/`Ready`/`Zombie` (mesmo que o Redondo).
- **FDs**: consts `FD_STDIN 0`, `FD_STDOUT 1`, `FD_STDERR 2`, `FD_FIRST 3`, `FD_TABLE_SIZE 64`; kinds `NONE 0`, `FB0 1`, `INPUT_EVENT0 2`, `INPUT_EVENT1 3`, `SOCKET 4`, `MEMPOOL 5`, `FD_FILE=6`, `FD_EPOLL=7`, `FD_NULL=8`, `FD_DIR=9`; `FdEntry` com campo `off: u32` (offset p/ `lseek`/`getdents64`).
- **`Regs`** (`repr(C)`, 24×8 = 192 bytes): rax, rbx, rcx, rdx, rdi, rsi, rbp, rsp, r8–r15, rip, rflags, cs, ss, ds, es, fs, gs — mesma ordem do Redondo (casa com `context_switch.asm`).
- **`PCB`**: pid, ppid, state, is_user, regs, heap, fds[64], next/parent/children, name[64], exit_code, stack[4096]. Alocado com `alloc_zeroed` (não `Box::new` — o PCB tem ~4,8 KB e o `init` por campo evita um frame de stack gigante). Fase 5: ganhou `entry`, `entered`, `user_stack_base`, `user_stack_size`, `kernel_stack_top`, `brk_base`, `brk_end`, `fs_base` (TLS, `arch_prctl` SET_FS), `cwd: [u8; 64]`, `cwd_len`.
- **`create_process()`**: PID sequencial, `regs.rsp` = topo da stack do PCB 16-alinhado, `rflags` = 0x002, insere na cabeça da lista.
- **`create_user_process(entry, name)`**: monta o frame de `iretq` em `top-40`: `[entry, CS 0x1B, RFLAGS 0x002 (IF=0), user_rsp = frame+40, SS 0x23]`.
- **`scheduler()`**: primeiro `RUNNING` com pid != atual; sem outro, retorna (idle). Atualiza `CURRENT_PID` e chama `context_switch(&cur.regs, &next.regs)`. Semântica push+ret (ver context_switch.asm.md): quando o processo volta, `scheduler()` retorna normalmente, sem vazar pilha. Fase 5: atualiza TSS rsp0 + `star::set_linux_stack` + `star::set_fs_base` e usa `switch_to_user_first` na primeira entrada de processo user.
- **`enter_userland(pcb)`**: `enter_userland_asm(&regs)` — `iretq`, nunca retorna. Fase 5: `enter_userland_regs` (asm) restaura todos os registradores do PCB e faz `iretq`; `switch_to_user_first` salva o processo atual e entra no próximo processo user via `iretq` (nunca `ret` para código user). O antigo `enter_userland_asm` foi removido.
- **`fork_current(frame, ret_ctx)`** (Fase 5): clona o PCB; filho recebe cópia da stack do usuário (arena nova 64 KB), frame de iretq próprio apontando para o retorno da syscall, rax=0; pai recebe o pid do filho. **`reap_child()` / `has_child()`**: reap de filho zombie (waitpid). **`fd_dup`, `fd_dup2`, `fd_dup_min`**: dup/dup2/dup_min. **`alloc_user_stack()` / `alloc_kernel_stack()`**: arenas 0x04000000 (64 KB/processo) e 0x07000000 (8 KB/processo).
- **Concorrência**: `static mut` sem lock — single-core, cooperativo, sem IRQs até a Fase 4. Com preempção, vira `spin::Mutex`.

## 🔗 Interligações
- **Conexão com Kernel:** `syscall.rs` usa `fd_*`, `scheduler()`, `find_pid()`; `main.rs` cria init (PID 1), child (PID 2) e o processo de teste.
- **Conexão com Userland:** todo processo Ring 3 nasce aqui; `exit` marca ZOMBIE e o scheduler o ignora depois.

## 💡 Notas e Débitos Técnicos
- `remove_process` não devolve o PCB ao heap (vazamento conhecido — o Redondo também não liberava). Liberação de PCBs ZOMBIE é débito da Fase 4.
- `heap`/`heap_size` do PCB existem mas não são usados (o heap do processo é o global por ora).
- `Ready` nunca é usado: processos nascem `Running` (o Redondo fazia o mesmo).

## Fase 4 — IF habilitado
- `create_process` e `create_user_process` passam a usar RFLAGS 0x202 (IF=1): as IRQs do PIC chegam em Ring 3 e nas threads do kernel. Na Fase 3 era 0x002 (IF=0) porque os vetores 32+ estavam zerados.

## Fase 5 — fork/execve, stacks por processo, TLS, cwd
- Ver "Detalhes de Implementação" acima (`fork_current`, `alloc_user_stack`/`alloc_kernel_stack`, `fs_base`, `cwd`, `fd_dup`/`fd_dup2`).
- **Bug real corrigido (2026-12-03): `switch_to_user_first` como `->!` punha `int3` após o call** — o ponto de retomada do processo caía no `int3` (`EXC vec=3` #BP). Agora é função normal com `return;` após o call no scheduler.
- Validado no QEMU 2026-12-03 23:12: `fork` (shell `ovsb` e `sh` do BusyBox), `execve` (shell, hello, linux-hello, BusyBox), `waitpid` (exit codes 0/42 encontrados).
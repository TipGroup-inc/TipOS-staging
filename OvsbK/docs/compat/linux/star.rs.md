# star.rs - Modo Linux de syscall: STAR/LSTAR (Fase 3)

**Caminho do Código:** `src/compat/linux/star.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [syscall.rs](../../kernel/syscall.rs.md) (`do_read`/`do_write`/`do_mmap`/`do_exit`), [tss.rs](../../kernel/tss.rs.md) (`irq_stack_top()`), [syscall_entry.asm](../../kernel/syscall_entry.asm.md) (stub `linux_syscall_entry`)
**É dependência de:** [main.rs](../../kernel/main.rs.md) (`kmain` chama `star::init()`), [user_test.rs](../../kernel/user_test.rs.md) (testa o `syscall` Linux)

## 📌 Responsabilidade
- Configurar o modo Linux de syscall (Reboot.md §8): programar os MSRs `STAR`/`LSTAR`/`FMASK` e o bit SCE do `EFER` para a instrução `syscall` (não `int 0x80`).
- Traduzir números Linux (x86-64) para as funções nativas do kernel. É daí que vem o nome `star.rs`.

## ⚙️ Detalhes de Implementação
- **`init()`** (`unsafe`, uma vez em Ring 0, depois de `tss::init()`): `linux_kernel_stack_top` = topo da irq_stack; `LSTAR` = endereço do stub; `STAR` = syscall CS 0x08 (bits 47:32) + sysret CS base 0x18 (bits 63:48); `FMASK` = 0x200 (mascara IF na entrada); `EFER |= 1` (SCE).
- **Por que a base do sysret é 0x18**: o SYSRET deriva CS = base+16 (= 0x28|3) e SS = base+8 (= 0x20|3) — por isso a GDT tem um segmento de código Ring 3 duplicado em 0x28 (boot.asm). Com CS=0x18/SS=0x20 o SYSRET não funcionaria (ele exige CS = SS+8).
- **`linux_syscall_dispatch(num, a1..a6)`** (`#[no_mangle] extern "C"`, assinatura System V — o stub reordena arg4 de `r10` para `rcx`): delega para `syscalls::linux_syscall_dispatch` (ver [syscalls.rs](syscalls.rs.md)) — tradutor Linux→nativo completo (read/write/openat/stat/mmap/brk/fork/execve/getdents64/ioctl/arch_prctl/set_tid_address/epoll→-ENOSYS etc.) + VFS mínimo sobre o initramfs. Retorno em `rax` (negativo = −errno), igual ao modo nativo.
- **Estáticos do stub** (`linux_frame: [usize; 16]`, `linux_user_rip`, `linux_user_rflags`, `linux_execve_pending`/`linux_execve_rip`/`linux_execve_rsp`): o stub salva os registradores do usuário em `linux_frame` na entrada (não há Frame de interrupção no caminho `syscall`); `user_frame()` e `user_ret_ctx()` (`[RIP, 0x1B, RFLAGS, RSP, 0x23]`) servem ao fork/execve Linux. `set_execve_target(rip, rsp)` registra o alvo para o stub fazer sysret para o programa novo.
- **TLS (`arch_prctl` SET_FS)**: `set_fs_base()` programa o MSR_FS_BASE (0xC0000100); `fs_base()` lê de volta. O `execve_load` zera o `fs_base` do PCB e chama `set_fs_base(0)` imediatamente (o sysret para a imagem nova não passa pelo scheduler). O scheduler também atualiza `star::set_fs_base` a cada troca para um processo user.
- **Sem prints DEBUG**: os prints `LX...` e o trace `SC num a1->ret` (temporários, usados p/ diagnosticar o `ls` vazio e o `sh -c` 127) foram removidos. O código atual não tem nenhum print DEBUG temporário.

## 🔗 Interligações
- **Conexão com Kernel:** reutiliza o dispatch nativo — a tradução é fina; o modo Linux não duplica a lógica de cada syscall.
- **Conexão com Userland:** é por aqui que binários Linux (Xorg, openbox — Reboot.md §8.3) vão falar com o kernel no futuro.

## 💡 Notas e Débitos Técnicos
- Validado no QEMU: `Fase 3 - linux syscall OK` (write Linux num 1 a partir do Ring 3); Fase 5 (2026-12-03 23:12): `linux-hello` (dois writes + exit_group), `linux-tls-test` (`arch_prctl` SET_FS + `set_tid_address`), BusyBox (`echo`/`ls`/`cat`/`pwd`/`uname`/`sh -c`) — todos OK, sem EXC.
- **Bug real corrigido (2026-12-03): `sysretl` em vez de `sysretq`** — o stub em `syscall_entry.asm` usava `sysret` (o NASM monta como `0f 07`, 32-bit); o retorno caía em modo compatibilidade e o userland decodificava lixo (`EXC vec=14 rip=0x1`). Corrigido com `db 0x48, 0x0f, 0x07` (`sysretq`, 64-bit) nos dois retornos do stub Linux. O NASM não aceita o mnemônico `sysretq` (trata como label).
- **Bug real corrigido (2026-12-03): stub não restaurava os registradores do usuário antes do `sysret`** — o dispatcher sobrescrevia os caller-saved (`rdi/rsi/rdx/r8/r9/r10`); o `ls` perdia o fd no `mmap` e o `getdents64(0)` dava `-ENOTDIR` (ls vazio). O `.Lnoexec` agora restaura r15..rbx do `linux_frame` antes do `sysretq` (o caminho execve não precisa — o programa novo começa do zero). A ABI Linux exige preservar todos os registradores exceto `rax` (retorno), `rcx` e `r11` (sobrescritos pelo `syscall`).
- epoll, timerfd, memfd_create, SCM_RIGHTS e o carregador ELF são a Fase 5/6 (ver Reboot.md §8.2) — o carregador ELF e o memfd já existem; o epoll é a Fase 6.

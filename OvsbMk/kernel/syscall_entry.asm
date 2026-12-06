; moe moe kyun <3
; syscall_entry.asm — handler da instrução 'syscall' (Linux x86_64 ABI)
;
; Configurado via MSR LSTAR. Retorna pro userspace via IRETQ (sysretq
; não fecha com a GDT do TipOS — ver nota no fim do arquivo)~
; STAR configurado: SYSCALL_CS=0x08 (entrada), SYSRET_CS=0x18 (não usado)
;
; Convenção Linux x86_64 syscall:
;   rax = syscall number
;   rdi = arg1, rsi = arg2, rdx = arg3, r10 = arg4, r8 = arg5, r9 = arg6
;   rcx = return RIP (salvo pela CPU), r11 = return RFLAGS (salvo pela CPU)
;   rsp = user stack pointer
;
; Clobbers: rcx, r11 (salvos pela CPU em return RIP/RFLAGS)

bits 64

section .data
global current_rsp0
current_rsp0: dq 0          ; kernel stack top do processo atual
                             ; setado pelo context_switch
saved_kernel_rsp0: dq 0     ; topo do kernel stack salvo no retorno do execve

section .text
global syscall_entry
extern syscall_handler_zig
extern g_exec_return
extern g_exec_rip
extern g_exec_rsp

syscall_entry:
    ; rcx = return RIP do userspace (syscall clobbered)
    ; r11 = return RFLAGS do userspace (syscall clobbered)
    ; rsp = user stack pointer
    ; rax = syscall number
    ; rdi = arg1, rsi = arg2, rdx = arg3, r10 = arg4, r8 = arg5, r9 = arg6

    ; Troca stack: salva user RSP em current_rsp0, carrega kernel stack
    xchg rsp, [current_rsp0]    ; rsp=kernel_stack, mem=user_rsp
                                 ; IF já tá limpo pelo FMASK, sem IRQ aninhada~ ☆

    ; ~~ Frame iretq completo (5 qwords) imediatamente apos os 15 regs,
    ; no mesmo layout que fork/clone/setup_user_stack constroem.
    ; O context_switch desempilha 15 regs e faz iretq direto: sem
    ; estes 5 qwords o resume lia RFLAGS como CS e RIP errado.
    sub rsp, 40
    push rax
    mov rax, [current_rsp0]     ; user RSP salvo pelo xchg
    mov [rsp + 32], rax         ; frame[18] = user RSP
    mov qword [rsp + 40], 0x23  ; frame[19] = SS
    pop rax
    mov [rsp], rcx              ; frame[15] = RIP
    mov qword [rsp + 8], 0x1B   ; frame[16] = CS
    mov [rsp + 16], r11         ; frame[17] = RFLAGS

    ; Salva registradores que a C espera preservados (callee-saved)
    ; + registradores voláteis que precisamos passar pro handler
    push r15
    push r14
    push r13
    push r12
    push rbp
    push rbx
    push r11                    ; RFLAGS do userspace (salvo pela CPU)
    push r10                    ; arg4 original
    push r9                     ; arg6
    push r8                     ; arg5
    push rdi                    ; arg1
    push rsi                    ; arg2
    push rdx                    ; arg3
    push rcx                    ; RIP return (salvo pela CPU)
    push rax                    ; syscall number

    ; ~~ RBX = ponteiro do frame de 15 regs (igual idt.asm faz pro
    ; int 0x80)! Se essa syscall BLOQUEAR (wait4/read pipe), o
    ; context_switch salva KRNL_RSP=RBX — sem isso o processo
    ; acordava com pilha de kernel LIXO e corrompia tudo~ rssrsrs
    mov rbx, rsp

    mov rdi, rsp                ; rdi = struct registers* pra C
    call syscall_handler_zig

    ; Restaura registradores (ordem inversa)
    pop rax
    pop rcx
    pop rdx
    pop rsi
    pop rdi
    pop r8
    pop r9
    pop r10
    pop r11                     ; restaura RFLAGS do userspace
    pop rbx
    pop rbp
    pop r12
    pop r13
    pop r14
    pop r15

    ; ~~ Restaura return RIP/RFLAGS originais (ignora rcx do frame) ~~
    ; O rcx popado acima pode ter sido corrompido pelo handler (arg4 fix)~
    ; Aqui pegamos o valor original salvo ANTES do frame~
    ; (tipo guardar a senha num cofre antes de sair de casa~)
    ; rsp aponta para o frame iretq completo (15 regs ja desempilhados).
    lea r10, [rsp + 40]
    mov [current_rsp0], r10

    cmp dword [g_exec_return], 0
    je .no_exec_swap
    mov r10, [g_exec_rip]
    mov [rsp], r10
    mov r10, [g_exec_rsp]
    mov [rsp + 24], r10
    mov dword [g_exec_return], 0
.no_exec_swap:

    iretq


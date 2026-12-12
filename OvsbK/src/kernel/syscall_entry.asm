; OvsbOS ORRA - Stubs de interrupcao + entradas de syscall (Fase 3, NASM).
; Porte de isr_entry.S do Redondo (GAS) para NASM.
;
; Vetores 0..31 (excecoes da CPU) -> isr_common -> isr_default (Rust)
; Vetor 0x80 (int 0x80, syscall nativa) -> isr_syscall_stub -> syscall_dispatch (Rust)
; Instrucao `syscall` (modo Linux, STAR/LSTAR) -> linux_syscall_entry -> linux_syscall_dispatch (Rust)
;
; Layout do frame visto pelo Rust (a partir de rsp, crescente):
;   r15, r14, r13, r12, r11, r10, r9, r8, rdi, rsi, rbp, rbx, rdx, rcx, rax, vector
; Excecoes com codigo de erro da CPU (8, 10..14, 17) usam isr_common_err,
; que descarta a palavra de erro antes do iretq.
; O frame de interrupcao da CPU (RIP/CS/RFLAGS/[SS/RSP]) fica acima dos
; registradores salvos e e consumido pelo iretq.
;
; DESVIO DELIBERADO DO REDONDO — alinhamento de pilha (o "conserto" da Fase 3):
; o isr_common do Redondo empilha vetor + 15 regs = 128 bytes; vindo do Ring 3
; (TSS.rsp0 16-alinhado), apos o frame de 40 bytes da CPU o rsp fica 8 (mod 16)
; no `call` do handler — viola a System V ABI (rsp 0 mod 16 antes do call) e
; pode dar #GP em `movaps` dentro do Rust. Aqui, depois dos pushes e de
; `mov rdi, rsp`, faz-se `and rsp, -16` antes do call (e `mov rsp, rbx` depois,
; para restaurar o rsp exato antes dos pops). O frame (apontado por rdi) nao
; muda: so a pilha temporaria do call fica alinhada. Funciona para entrada
; vinda do Ring 3 e do Ring 0, com ou sem error code da CPU.
; O ponteiro do frame fica em rbx (callee-saved, preservado pelo handler),
; NUNCA em rdi atraves do call: rdi e caller-saved e o handler Rust o
; sobrescreve — a Fase 5 mostrou isso como rsp=0x9a no iretq, #GP -> #PF
; -> #DF -> triple fault e reset (ver docs/kernel/syscall_entry.asm.md).

bits 64
section .text

extern syscall_dispatch
extern isr_default
extern linux_syscall_dispatch
extern linux_kernel_stack_top
extern linux_frame
extern linux_user_rip
extern linux_user_rflags
extern linux_execve_pending
extern linux_execve_rip
extern linux_execve_rsp
extern linux_sigreturn_pending
extern linux_sig_rip
extern linux_sig_rsp
extern linux_sig_rflags
extern irq_dispatch

; --- stubs por vetor (0..31) ---
%macro ISR 1
global isr_stub_%1
isr_stub_%1:
    push qword %1
    jmp isr_common
%endmacro

%macro ISR_ERR 1
global isr_stub_%1
isr_stub_%1:
    push qword %1
    jmp isr_common_err
%endmacro

ISR 0
ISR 1
ISR 2
ISR 3
ISR 4
ISR 5
ISR 6
ISR 7
ISR_ERR 8
ISR 9
ISR_ERR 10
ISR_ERR 11
ISR_ERR 12
ISR_ERR 13
ISR_ERR 14
ISR 15
ISR 16
ISR_ERR 17
ISR 18
ISR 19
ISR 20
ISR 21
ISR 22
ISR 23
ISR 24
ISR 25
ISR 26
ISR 27
ISR 28
ISR 29
ISR 30
ISR 31

; --- stubs de IRQ do PIC (Fase 4, vetores 0x20/0x21/0x2C) ---
; Empurram o numero do vetor e caem em irq_common, que chama
; irq_dispatch (Rust, em syscall.rs) com o frame em rdi.
%macro IRQSTUB 1
global isr_irq_%1
isr_irq_%1:
    push qword %1
    jmp irq_common
%endmacro

IRQSTUB 32
IRQSTUB 33
IRQSTUB 44

global irq_common
irq_common:
    push rax
    push rcx
    push rdx
    push rbx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov rdi, rsp
    mov rbx, rsp    ; frame em rbx (callee-saved): irq_dispatch pode
                    ; sobrescrever rdi (caller-saved) — ver isr_common
    and rsp, -16
    call irq_dispatch
    mov rsp, rbx
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    pop rdx
    pop rcx
    pop rax
    add rsp, 8                   ; descarta frame.vector
    iretq

; --- stub da syscall nativa (vetor 0x80) ---
global isr_syscall_stub
isr_syscall_stub:
    push qword 0x80
    ; cai em isr_common, que despacha por frame.vector
    jmp isr_common

; --- caminho comum: salva regs, chama o handler Rust, restaura, iretq ---
global isr_common
isr_common:
    push rax
    push rcx
    push rdx
    push rbx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15

    mov rdi, rsp
    mov rbx, rsp    ; frame em rbx (callee-saved): o handler Rust pode
                    ; sobrescrever rdi (caller-saved) — `mov rsp, rdi`
                    ; apos o call restaurava lixo (Fase 5: rsp=0x9a ->
                    ; #GP no iretq -> #PF -> #DF -> triple fault/reset)
    cmp qword [rdi+120], 0x80    ; frame.vector (offset 15*8)
    je .Lsyscall
    and rsp, -16                 ; alinha p/ o call (ver cabecalho)
    call isr_default
    mov rsp, rbx                 ; restaura o rsp exato do frame
    jmp .Lrestore
.Lsyscall:
    and rsp, -16
    call syscall_dispatch
    mov rsp, rbx
.Lrestore:
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    pop rdx
    pop rcx
    pop rax
    add rsp, 8                   ; descarta frame.vector
    iretq

; --- variante p/ excecoes com codigo de erro da CPU ---
global isr_common_err
isr_common_err:
    push rax
    push rcx
    push rdx
    push rbx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15

    mov rdi, rsp
    mov rbx, rsp    ; frame em rbx (callee-saved) — ver isr_common
    and rsp, -16
    call isr_default
    mov rsp, rbx
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    pop rdx
    pop rcx
    pop rax
    add rsp, 8                   ; descarta frame.vector
    add rsp, 8                   ; descarta o codigo de erro da CPU
    iretq

; --- entrada Linux `syscall` (STAR/LSTAR, ver src/compat/linux/star.rs) ---
; Estado na entrada (instrucao `syscall`): RIP do usuario em rcx, RFLAGS do
; usuario em r11, CPL=0, rsp = RSP DO USUARIO (a instrucao NAO troca de stack).
;   rax = numero Linux, rdi/rsi/rdx/r10/r8/r9 = args 1..6
; Este stub troca para a stack do kernel (topo guardado em
; linux_kernel_stack_top), salva o estado do usuario, traduz a ABI Linux
; (arg4 em r10) para System V (arg4 em rcx) e chama linux_syscall_dispatch
; (num, a1..a6) -> retorno em rax. Depois restaura tudo e faz sysret.
; Single-core, sem preempcao: o slot estatico saved_user_rsp e seguro aqui.
section .bss
global saved_user_rsp
saved_user_rsp: resq 1

section .text
global linux_syscall_entry
linux_syscall_entry:
    mov [rel saved_user_rsp], rsp   ; guarda rsp do usuario
    ; Salva os registradores do usuario em linux_frame (layout Frame:
    ; r15@0 r14@8 r13@16 r12@24 r11@32 r10@40 r9@48 r8@56 rdi@64
    ; rsi@72 rbp@80 rbx@88 rdx@96 rcx@104 rax@112 vector@120) e o
    ; contexto de retorno em linux_user_rip/rflags — fork/clone e
    ; execve precisam deles (nao ha Frame no caminho `syscall`).
    ; Feito ANTES de reordenar os args p/ o dispatcher.
    mov [rel linux_user_rip], rcx
    mov [rel linux_user_rflags], r11
    mov [rel linux_frame+112], rax
    mov [rel linux_frame+64], rdi
    mov [rel linux_frame+72], rsi
    mov [rel linux_frame+96], rdx
    mov [rel linux_frame+40], r10
    mov [rel linux_frame+56], r8
    mov [rel linux_frame+48], r9
    mov [rel linux_frame+104], rcx
    mov [rel linux_frame+32], r11
    mov [rel linux_frame+88], rbx
    mov [rel linux_frame+80], rbp
    mov [rel linux_frame+24], r12
    mov [rel linux_frame+16], r13
    mov [rel linux_frame+8], r14
    mov [rel linux_frame+0], r15
    mov qword [rel linux_frame+120], 0x100 ; vector: marcador "linux"
    mov rsp, [rel linux_kernel_stack_top]
    push rcx                        ; RIP do usuario
    push r11                        ; RFLAGS do usuario
    push qword [rel saved_user_rsp] ; RSP do usuario
    ; Linux -> System V: a6 vai p/ a pilha (7o argumento), resto reordenado
    push r9                         ; a6
    mov r9, r8                      ; a5 -> r9
    mov r8, r10                     ; a4 -> r8
    mov rcx, rdx                    ; a3 -> rcx
    mov rdx, rsi                    ; a2 -> rdx
    mov rsi, rdi                    ; a1 -> rsi
    mov rdi, rax                    ; num -> rdi
    call linux_syscall_dispatch     ; (num, a1, a2, a3, a4, a5, a6) -> rax
    ; execve (Linux): o dispatcher registrou o alvo novo em
    ; linux_execve_rip/rsp — o sysret usa ele (e RFLAGS 0x202) em
    ; vez do estado salvo na entrada (ver star.rs).
    cmp qword [rel linux_execve_pending], 0
    je .Lnoexec
    mov qword [rel linux_execve_pending], 0
    mov rcx, [rel linux_execve_rip] ; RIP do programa novo
    mov rdx, [rel linux_execve_rsp] ; RSP do programa novo
    mov r11, 0x202                  ; RFLAGS: IF=1
    add rsp, 32                     ; descarta a6, rsp, rflags, rip
    mov rsp, rdx
    ; SYSRET 64-bit (48 0F 07): o `sysret` sozinho o NASM monta
    ; como 0F 07 (sysretl, 32-bit), que volta em modo compatibilidade
    ; e quebra o userland 64-bit (o 2o syscall Linux faultava com
    ; RIP=0x400ff82). O 64-bit carrega RIP=rcx (64 bits) e CS 64-bit.
    db 0x48, 0x0f, 0x07             ; sysretq
.Lnoexec:
    add rsp, 8                      ; descarta a6
    pop rdx                         ; RSP do usuario (temporario)
    pop r11                         ; RFLAGS do usuario
    pop rcx                         ; RIP do usuario
    ; sigreturn (Linux): o rt_sigreturn restaurou os GPRs em linux_frame
    ; e deixou o alvo em linux_sig_*; usa ele no lugar do contexto salvo
    ; na entrada (mesma ideia do execve acima).
    cmp qword [rel linux_sigreturn_pending], 0
    je .Lnosig
    mov qword [rel linux_sigreturn_pending], 0
    mov rcx, [rel linux_sig_rip]
    mov rdx, [rel linux_sig_rsp]
    mov r11, [rel linux_sig_rflags]
.Lnosig:
    ; Restaura os registradores do usuario salvos no linux_frame.
    ; A ABI Linux exige que o kernel preserve todos os regs exceto
    ; rax (retorno), rcx e r11 (sobrescritos pelo `syscall`). O
    ; dispatcher Rust (System V) pode sobrescrever os caller-saved
    ; (rdi/rsi/rdx/r8/r9/r10) — sem restaurar, o userland perde
    ; valores entre syscalls (ex.: o `ls` guardava o fd e o `mmap`
    ; o zerava -> getdents64(0) -> -ENOTDIR, `ls` vazio).
    ; rdx segura o RSP ate o `mov rsp, rdx`, por isso e restaurado
    ; por ultimo. rax (retorno) e rcx/r11 (sysret) nao sao tocados.
    mov r15, [rel linux_frame+0x00]
    mov r14, [rel linux_frame+0x08]
    mov r13, [rel linux_frame+0x10]
    mov r12, [rel linux_frame+0x18]
    mov r10, [rel linux_frame+0x28]
    mov r9,  [rel linux_frame+0x30]
    mov r8,  [rel linux_frame+0x38]
    mov rdi, [rel linux_frame+0x40]
    mov rsi, [rel linux_frame+0x48]
    mov rbp, [rel linux_frame+0x50]
    mov rbx, [rel linux_frame+0x58]
    mov rsp, rdx
    mov rdx, [rel linux_frame+0x60]
    db 0x48, 0x0f, 0x07             ; sysretq

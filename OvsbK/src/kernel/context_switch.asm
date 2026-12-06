; OvsbOS ORRA - Context switch + entrada no Ring 3 (Fase 3, NASM).
; Porte de context_switch.S do Redondo (GAS) para NASM.
;
; Chamada System V AMD64 (via `call`, a partir de process::scheduler):
;   rdi = *mut Regs do processo ATUAL
;   rsi = *const Regs do PROXIMO processo
;
; Semantica push+ret (corrige o vazamento de pilha da Fase 2 do Redondo):
;   - Salva `rip` = endereco de retorno do `call` (em [rsp]) e
;     `rsp` = rsp+8 (acima do slot de retorno) no PCB atual.
;   - Restaura o proximo PCB e faz push do `rip` salvo + `ret`: o proximo
;     processo "retorna" do context_switch para o epilogo do scheduler,
;     exatamente como se o `call` tivesse voltado.
;   - Processos recem-criados tem `rip` = entrada e `rsp` = topo: o push+ret
;     entra na thread com rsp = topo na primeira vez, sem vazar pilha depois.
;   - Fase 4: os rflags sao restaurados com o IF preservado (o PIC esta
;     remapeado e os vetores 0x20/0x21/0x2C tem gates validos).
;
; Offsets (Regs, `extern struct` em process.rs — mesma ordem do Redondo):
;   rax 0, rbx 8, rcx 16, rdx 24, rdi 32, rsi 40, rbp 48, rsp 56,
;   r8 64, r9 72, r10 80, r11 88, r12 96, r13 104, r14 112, r15 120,
;   rip 128, rflags 136, cs 144, ss 152, ds 160, es 168, fs 176, gs 184

bits 64
section .text

global context_switch
context_switch:
    ; Salva o rbx REAL do chamador antes de usa-lo como base do proximo
    ; PCB (rbx e callee-saved: o scheduler/thread contam com ele
    ; preservado — sem isso, o `i` da thread virava lixo apos o switch).
    mov [rdi+8], rbx
    ; Salva ptr do proximo PCB em rbx (preservado ate o fim)
    mov rbx, rsi

    ; --- Salva estado atual no PCB cur (rdi) ---
    mov [rdi+0], rax
    mov [rdi+16], rcx
    mov [rdi+24], rdx
    mov [rdi+32], rdi
    mov [rdi+40], rsi
    mov [rdi+48], rbp
    mov rax, [rsp]        ; endereco de retorno do `call`
    mov [rdi+128], rax    ; cur.rip = ponto de retomada
    lea rax, [rsp+8]
    mov [rdi+56], rax     ; cur.rsp (acima do slot de retorno)
    mov [rdi+64], r8
    mov [rdi+72], r9
    mov [rdi+80], r10
    mov [rdi+88], r11
    mov [rdi+96], r12
    mov [rdi+104], r13
    mov [rdi+112], r14
    mov [rdi+120], r15
    pushfq
    pop qword [rdi+136]

    ; --- Restaura estado do proximo PCB (rbx = ptr regs) ---
    ; Carrega rip/rsp em r10/r11 (temporarios, nao restaurados do PCB
    ; para preservar os valores carregados)
    mov r10, [rbx+128]    ; rip
    mov r11, [rbx+56]     ; rsp

    ; Restaura registros (r10/r11/rbx preservados)
    mov rax, [rbx+0]
    mov rcx, [rbx+16]
    mov rdx, [rbx+24]
    mov rdi, [rbx+32]
    mov rsi, [rbx+40]
    mov rbp, [rbx+48]
    mov r8, [rbx+64]
    mov r9, [rbx+72]
    ; r10 em 80: SKIP (guarda rip)
    ; r11 em 88: SKIP (guarda rsp)
    ; Restaura rflags via push/popfq (usa r15 como temporario ANTES de
    ; restaurar r12-r15, senao clobbera o r15 salvo). Fase 4: o IF e
    ; preservado (era limpo na Fase 3, quando nao havia IRQ) — sem isso
    ; as IRQs do PIC nunca chegariam as threads do kernel.
    mov r15, [rbx+136]
    push r15
    popfq

    mov r12, [rbx+96]
    mov r13, [rbx+104]
    mov r14, [rbx+112]
    mov r15, [rbx+120]

    ; Restaura rbx do proximo processo
    mov rbx, [rbx+8]

    ; Troca stack e "retorna" do context_switch no proximo processo:
    ; push do rip salvo + ret => rsp final = rsp salvo (como se o
    ; `call` tivesse voltado normalmente).
    mov rsp, r11
    push r10
    ret

; --- Entrada no Ring 3 (Fase 3, refeita na Fase 5) ---
; enter_userland_regs(regs: *Regs) — restaura TODOS os registradores
; do PCB e faz iretq com o frame apontado por regs.rsp:
;   [rsp+0]=RIP  [rsp+8]=CS(0x1B)  [rsp+16]=RFLAGS  [rsp+24]=RSP  [rsp+32]=SS(0x23)
; O frame de iretq e empilhado na stack do kernel antes de restaurar
; os registradores (push [rdi+56] / pop rsp), para nao perder o
; endereco do frame ao restaurar rdi/rsp. Nunca retorna.
global enter_userland_regs
enter_userland_regs:
    push qword [rdi+56]    ; frame de iretq (stack do kernel)
    mov rax, [rdi+0]
    mov rbx, [rdi+8]
    mov rcx, [rdi+16]
    mov rdx, [rdi+24]
    mov rsi, [rdi+40]
    mov rbp, [rdi+48]
    mov r8, [rdi+64]
    mov r9, [rdi+72]
    mov r10, [rdi+80]
    mov r11, [rdi+88]
    mov r12, [rdi+96]
    mov r13, [rdi+104]
    mov r14, [rdi+112]
    mov r15, [rdi+120]
    mov rdi, [rdi+32]
    pop rsp
    iretq

; --- Primeira troca para um processo user (Fase 5) ---
; switch_to_user_first(cur: *mut Regs, next: *const Regs) — salva o
; processo atual (mesma primeira metade do context_switch) e entra no
; proximo processo user via iretq (nunca `ret`: `ret` executaria codigo
; user em Ring 0). Nunca retorna para o chamador.
global switch_to_user_first
switch_to_user_first:
    mov [rdi+8], rbx
    mov rbx, rsi
    mov [rdi+0], rax
    mov [rdi+16], rcx
    mov [rdi+24], rdx
    mov [rdi+32], rdi
    mov [rdi+40], rsi
    mov [rdi+48], rbp
    mov rax, [rsp]
    mov [rdi+128], rax
    lea rax, [rsp+8]
    mov [rdi+56], rax
    mov [rdi+64], r8
    mov [rdi+72], r9
    mov [rdi+80], r10
    mov [rdi+88], r11
    mov [rdi+96], r12
    mov [rdi+104], r13
    mov [rdi+112], r14
    mov [rdi+120], r15
    pushfq
    pop qword [rdi+136]
    ; rbx = regs do proximo processo user: entra via iretq.
    mov rdi, rbx
    jmp enter_userland_regs

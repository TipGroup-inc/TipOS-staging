/* moe moe kyun <3 */
/* moe moe kyun <3 */
/* ♥ kernel stuff ~ aqui é onde o bicho pega de verdade! kyun~
 * arquivo: process.c ~ funcoes anotadas: 17
 */
/* ♥ process.c ~ feito com carinho (e gambiarras) pela equipe TipOS! ♥
 * Se quebrar, a culpa é sua~ <3
 *~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*~*/

/* ♥ PROCESS ~ gerenciamento de processos lindo! */
/* ♥ PROCESS ~ Gerenciamento de processos fofinho!
 * Agora com scheduler round-robin! PID 0 = idle, PID 1+ = processos!
 * Estados: EMPTY, READY, RUNNING, BLOCKED, ZOMBIE~
 * Cada processo tem sua propria PML4 (isolamento de memoria)!
 * O timer IRQ0 chama schedule() pra dar vez pros outros~ kyun! */

#include "process.h"
#include "tss.h"
#include "memory.h"
#include "serial.h"
#include "console.h"
#include "syscall.h"
#include "vm_map.h"

extern void fds_cleanup(void);

pcb_t pcb_table[MAX_PROC];
int current_pid = 0;
static int pcb_count = 0;
uint32_t dbg_setup_count = 0;
int next_pid = 1;

extern void context_switch(pcb_t *current, pcb_t *next);

/* ~ cuidado que essa aqui morde ~ */
static void idle_entry(void) {
    serial_puts("[PROCESS] Idle rodando~ kyun!\r\n");
    for (;;) {
        __asm__ volatile("hlt");
    }
}

/* ~ essa demorou pra debugar, respeita ~ */
static pcb_t *alloc_pcb(void) {
    if (pcb_count >= MAX_PROC) return 0;
    return &pcb_table[pcb_count++];
}

/* ~ cuidado que essa aqui morde ~ */
static int find_pid(int pid) {
    for (int i = 0; i < MAX_PROC; i++)
        if (pcb_table[i].pid == pid) return i;
    return -1;
}

/* ~~ Inicializando~~ torce pra não dar panic! */
/* ~ simples mas essencial, n mexe sem saber oq ta fazendo */
void process_init(void) {
    serial_puts("[PROC] init~\r\n");
    fds_cleanup();
    for (int i = 0; i < MAX_PROC; i++) {
        for (int j = 0; j < (int)sizeof(pcb_t); j++)
            ((uint8_t *)&pcb_table[i])[j] = 0;
        pcb_table[i].pid = -1;
        pcb_table[i].th_parent_pid = -1;
        pcb_table[i].clear_tid = 0;
        pcb_table[i].state = PROC_EMPTY;
        /* MXCSR padrao (excecoes SSE mascaradas) no area FXSAVE.
         * Sem isso um fxrstor de estado zerado liga #XM no primeiro
         * memcpy SSE2 da musl e corrompe o mallocng~ */
        *(uint32_t *)(pcb_table[i].fpu_state + 24) = 0x1F80;
    }
    pcb_count = 0;
    current_pid = 0;
    next_pid = 1;

    /* Processo idle PID 0 */
    pcb_t *idle = alloc_pcb();
    if (!idle) return;

    void *kstack = kmalloc(STACK_SIZE);
    if (!kstack) return;

    idle->pid = 0;
    idle->state = PROC_READY;
    idle->is_user = 0;
    for (int i = 0; "idle"[i]; i++) idle->name[i] = "idle"[i];

    uint64_t *sp = (uint64_t *)((uint8_t *)kstack + STACK_SIZE);
    *--sp = (uint64_t)idle_entry;
    idle->kernel_rsp = (uint64_t)sp;
    idle->rsp0 = (uint64_t)sp;
    idle->pml4 = pml4_get_current();
    idle->parent_pid = 0;
    idle->exit_code = 0;
}

/* ~ simples mas essencial, n mexe sem saber oq ta fazendo */
static void setup_user_stack(pcb_t *pcb, void *entry, void *ustack, uint64_t ustack_size) {
    uint64_t *sp = (uint64_t *)pcb->kernel_rsp;
    /* iretq frame — pushed first, at highest addresses */
    *--sp = 0x23;                          /* SS (user data) */
    *--sp = (uint64_t)ustack + ustack_size; /* RSP (topo da pilha user) */
    *--sp = 0x202;                          /* RFLAGS (IF=1) */
    *--sp = 0x1B;                           /* CS (user code 64-bit) */
    *--sp = (uint64_t)entry;                /* RIP (entry point) */
    /* 15 registradores — pop order: r15,r14,...,rbp,rbx,r11,...,rax
     * push in reverse so rax is at highest address, r15 at lowest */
    *--sp = 0; /* rax */  *--sp = 0; /* rcx */
    *--sp = 0; /* rdx */  *--sp = 0; /* rsi */
    *--sp = 0; /* rdi */  *--sp = 0; /* r8 */
    *--sp = 0; /* r9 */   *--sp = 0; /* r10 */
    *--sp = 0; /* r11 */  *--sp = 0; /* rbx */
    *--sp = 0; /* rbp */  *--sp = 0; /* r12 */
    *--sp = 0; /* r13 */  *--sp = 0; /* r14 */
    *--sp = 0; /* r15 */
    pcb->kernel_rsp = (uint64_t)sp;
}

/* ♥ process_create_user ~ API antiga, mantida pra compatibilidade!
 * Usa a PML4 atual (compartilhada) ~ sem isolamento total! */
/* ~ simples mas essencial, n mexe sem saber oq ta fazendo */
int process_create_user(const char *name, void *entry, void *user_stack, uint64_t user_stack_size) {
    pcb_t *pcb = alloc_pcb();
    if (!pcb) return -1;

    void *kstack = kmalloc(STACK_SIZE);
    if (!kstack) return -1;

    pcb->pid = next_pid++;
    pcb->state = PROC_READY;
    pcb->is_user = 1;
    for (int i = 0; name[i] && i < PROC_NAME_MAX - 1; i++) pcb->name[i] = name[i];

    uint64_t *ksp = (uint64_t *)((uint8_t *)kstack + STACK_SIZE);
    pcb->kernel_rsp = (uint64_t)ksp;
    pcb->rsp0 = (uint64_t)ksp;
    pcb->pml4 = pml4_get_current();
    pcb->parent_pid = current_pid;
    pcb->exit_code = 0;
    pcb->program_break = 0x201000;
    pcb->heap_start = 0x201000;
    pcb->vm_map = (struct vm_map *)kmalloc(sizeof(struct vm_map));
    if (pcb->vm_map) vm_map_init((vm_map_t *)pcb->vm_map, 0x10000, 0x7FFFF000ULL);
    pcb->fs_base = 0;
    pcb->th_parent_pid = -1;
    pcb->clear_tid = 0;

    pcb->cwd[0] = '/'; pcb->cwd[1] = '\0';
    setup_user_stack(pcb, entry, user_stack, user_stack_size);
    return pcb->pid;
}

/* ♥ proc_spawn ~ API nova do TipOS! Cria processo com PML4 propria!
 * entry = endereco virtual do codigo, user_stack_top = topo da pilha user */
/* ~ essa funcao aqui e a mais importante, presta atencao baka! */
int proc_spawn(const char *name, void *entry, void *user_stack_top) {
    int slot = -1;
    for (int i = 0; i < MAX_PROC; i++)
        if (pcb_table[i].state == PROC_EMPTY) { slot = i; break; }
    if (slot < 0) return -1;

    void *kstack = mmap_user(0, STACK_SIZE, 3, 0);
    if (!kstack) return -1;

    uint64_t my_pml4 = pml4_create();
    if (!my_pml4) { munmap_user(kstack, STACK_SIZE); return -1; }

    pcb_t *p = &pcb_table[slot];
    p->pid = next_pid++;
    p->state = PROC_READY;
    p->is_user = 1;

    int ni = 0;
    while (name[ni] && ni < PROC_NAME_MAX - 1) { p->name[ni] = name[ni]; ni++; }
    p->name[ni] = '\0';

    p->rsp0 = (uint64_t)kstack + STACK_SIZE;
    p->pml4 = my_pml4;
    p->parent_pid = current_pid;
    p->exit_code = 0;
    p->program_break = 0x201000;
    p->heap_start = 0x201000;
    p->vm_map = (struct vm_map *)kmalloc(sizeof(struct vm_map));
    if (p->vm_map) vm_map_init((vm_map_t *)p->vm_map, 0x10000, 0x7FFFF000ULL);
    p->fs_base = 0;
    p->th_parent_pid = -1;
    p->clear_tid = 0;
    p->cwd[0] = '/'; p->cwd[1] = '\0';

    // proc_spawn nao usa alloc_pcb(), entao precisamos
    // atualizar pcb_count manualmente senao process_current()
    // nao encontra o processo filho (e syscalls como mmap
    // sao chamadas pelo filho via libc). affs 2 horas de debug
    // por causa disso, mas agora ta certo~ rssrsrs
    if (slot >= pcb_count) pcb_count = slot + 1;

    uint64_t *sp = (uint64_t *)p->rsp0;
    *(--sp) = 0x23;
    *(--sp) = (uint64_t)user_stack_top;
    *(--sp) = 0x202;
    *(--sp) = 0x1B;
    *(--sp) = (uint64_t)entry;
    /* 15 registers: push reverse of context_switch pop order */
    *(--sp) = 0; *(--sp) = 0; *(--sp) = 0; *(--sp) = 0;  /* rax,rcx,rdx,rsi */
    *(--sp) = 0; *(--sp) = 0; *(--sp) = 0; *(--sp) = 0;  /* rdi,r8,r9,r10 */
    *(--sp) = 0; *(--sp) = 0; *(--sp) = 0;                /* r11,rbx,rbp */
    *(--sp) = 0; *(--sp) = 0; *(--sp) = 0; *(--sp) = 0;  /* r12,r13,r14,r15 */

    p->kernel_rsp = (uint64_t)sp;
    p->s_rbx = 0; p->s_rbp = 0; p->s_r12 = 0;
    p->s_r13 = 0; p->s_r14 = 0; p->s_r15 = 0;

    return p->pid;
}

/* ♥ process_switch_to ~ API antiga, compatibilidade */
/* ~ kyun~ mais uma funcao pra fazer o kernel n morrer */
void process_switch_to(int pid) {
    serial_puts("[PROC] switch_to ");
    serial_puthex((uint32_t)pid);
    serial_puts("\r\n");
    pcb_t *current = process_current();
    if (!current) { serial_puts("[PROC] no current!\r\n"); return; }

    pcb_t *next = 0;
    for (int i = 0; i < MAX_PROC; i++) {
        if (pcb_table[i].state != PROC_EMPTY && pcb_table[i].pid == pid) {
            next = &pcb_table[i]; break;
        }
    }
    if (!next) { serial_puts("[PROC] no next!\r\n"); return; }

    pcb_table[current_pid].state = PROC_BLOCKED;
    current_pid = pid;
    next->state = PROC_RUNNING;
    tss_set_rsp0(next->rsp0);

    // Debug: print iretq frame from kernel stack
    if (next->is_user) {
        uint64_t *sp = (uint64_t *)next->kernel_rsp;
        // After 15 pops, the iretq frame is at sp+15
        uint64_t *iretq = sp + 15;
        serial_puts("[PROC] iretq: RIP=");
        serial_puthex((uint32_t)(uint64_t)iretq[0]);
        serial_puts(" CS=");
        serial_puthex((uint32_t)iretq[1]);
        serial_puts(" RFL=");
        serial_puthex((uint32_t)iretq[2]);
        serial_puts(" RSP=");
        serial_puthex((uint32_t)(uint64_t)iretq[3]);
        serial_puts(" SS=");
        serial_puthex((uint32_t)iretq[4]);
        serial_puts("\r\n");
    }

    serial_puts("[PROC] context_switch now\r\n");
    context_switch(current, next);
}

/* ♥ process_exit_current ~ API antiga, usada pela syscall SYS_exit */
/* ~ kyun~ mais uma funcao pra fazer o kernel n morrer */
void process_exit_current(int code) {
    serial_puts("[PROC] exit pid=");
    serial_puthex((uint32_t)current_pid);
    serial_puts(" code=");
    serial_puthex((uint32_t)code);
    serial_puts("\r\n");
    pcb_t *p = process_current();
    if (!p) return;
    {
        extern void fds_close_exec(void *);
        fds_close_exec(p->fds_tab);
    }
    p->exit_code = code;
    p->state = PROC_ZOMBIE;

    proc_wake_parent(p->pid);

    /* Volta pro pai */
    int parent = p->parent_pid;
    if (parent < 0 || parent >= MAX_PROC) parent = 0;
    if (pcb_table[parent].state == PROC_BLOCKED || pcb_table[parent].state == PROC_READY)
        pcb_table[parent].state = PROC_READY;
    current_pid = parent;
    pcb_t *next = &pcb_table[parent];
    tss_set_rsp0(next->rsp0);
    serial_puts("[exit] parent=");
    serial_puthex((uint32_t)parent);
    serial_puts(" in_kern=");
    serial_puthex((uint32_t)next->in_kern);
    serial_puts("\r\n");
    context_switch(p, next);
}

/* ♥ proc_exit ~ API nova do TipOS! Exit com schedule */
/* ~ essa demorou pra debugar, respeita ~ */
void proc_exit(int code) {
    if (current_pid < 0 || current_pid >= MAX_PROC) return;
    fds_cleanup();
    pcb_t *p = &pcb_table[current_pid];
    p->exit_code = code;
    p->state = PROC_ZOMBIE;
    proc_wake_parent(p->pid);
    schedule();
    for (;;) __asm__ volatile("hlt");
}

/* ~~ Processando~~ ufaaa que trabalhão! */
/* ~ kyun~ mais uma funcao pra fazer o kernel n morrer */
void proc_wake_parent(int child_pid) {
    for (int i = 0; i < MAX_PROC; i++) {
        if (pcb_table[i].state == PROC_BLOCKED) {
            for (int j = 0; j < MAX_PROC; j++) {
                if (pcb_table[j].pid == child_pid &&
                    pcb_table[j].parent_pid == pcb_table[i].pid) {
                    pcb_table[i].state = PROC_READY;
                    return;
                }
            }
        }
    }
}

/* ~~ Processando~~ ufaaa que trabalhão! */
/* ~ cuidado que essa aqui morde ~ */
int proc_waitpid(int pid, int *exit_code) {
    for (;;) {
        int found = 0;
        for (int i = 0; i < MAX_PROC; i++) {
            if (pcb_table[i].pid == pid) {
                found = 1;
                if (pcb_table[i].state == PROC_ZOMBIE) {
                    if (exit_code) *exit_code = pcb_table[i].exit_code;
                    munmap_user((void *)(pcb_table[i].rsp0 - STACK_SIZE), STACK_SIZE);
                    pml4_destroy(pcb_table[i].pml4);
                    pcb_table[i].state = PROC_EMPTY;
                    return pid;
                }
                /* ~~ poll-yield cooperativo (sem BLOCKED!): o
                 * context_switch sempre iretqa pra USERSPACE, então
                 * bloquear dentro da syscall quebraria o retorno~
                 * Continuamos READY e cedemos a CPU até o filho virar
                 * zumbi~ simples e funciona~ */
                schedule();
                break;
            }
        }
        if (!found) return -1;
    }
}

/* ~ simples mas essencial, n mexe sem saber oq ta fazendo */
pcb_t *process_current(void) {
    for (int i = 0; i < MAX_PROC; i++)
        if (pcb_table[i].state != PROC_EMPTY && pcb_table[i].pid == current_pid)
            return &pcb_table[i];
    return 0;
}

/* ~~ Processando~~ ufaaa que trabalhão! */
/* ~ essa funcao aqui e a mais importante, presta atencao baka! */
int process_current_pid(void) {
    return current_pid;
}

/* ~ cuidado que essa aqui morde ~ */
static int find_next_ready(void) {
    int start = current_pid;
    /* ~~ Comeca em i=1: NAO se auto-encontre!~~
     * O shell fica READY eterno (o exit acorda ele e ninguem
     * re-marca RUNNING), entao i=0 retornava ele mesmo e o
     * schedule() saia sem trocar — nada em background rodava~ */
    for (int i = 1; i <= MAX_PROC; i++) {
        int idx = (start + i) % MAX_PROC;
        if (pcb_table[idx].state == PROC_READY)
            return idx;
    }
    return -1;
}

/* ♥ schedule ~ Round-robin scheduler chamado pelo timer! */
/* ~ essa funcao aqui e a mais importante, presta atencao baka! */
void schedule(void) {
    int next_idx = find_next_ready();
    {
        static int dbg_sch = 0;
        if (dbg_sch < 6 && pcb_table[3].state != PROC_EMPTY) {
            dbg_sch++;
            serial_puts("[sch] nxt=");
            serial_puthex((uint32_t)next_idx);
            serial_puts(" cur=");
            serial_puthex((uint32_t)current_pid);
            serial_puts(" s3=");
            serial_puthex((uint32_t)pcb_table[3].state);
            serial_puts("\r\n");
        }
    }
    if (next_idx == -1 || next_idx == current_pid) return;
    int prev = current_pid;

    if (pcb_table[prev].in_kern) {
        serial_puts("[!] limpando in_kern de pid=");
        serial_puthex((uint32_t)prev);
        serial_puts("\r\n");
    }
    pcb_table[prev].in_kern = 0;   /* caminho normal: sem resume C */

    // [SCHD] debug removed — context switch is stable

    if (pcb_table[prev].state == PROC_RUNNING)
        pcb_table[prev].state = PROC_READY;

    pcb_table[next_idx].state = PROC_RUNNING;
    current_pid = next_idx;
    tss_set_rsp0(pcb_table[next_idx].rsp0);

    /* ~~ bloqueio dentro de syscall → troca que PRESERVA o fluxo C~~
     * O ret do context_switch_kern devolve AQUI quando o processo
     * for re-escalado (loop de waitpid/read continua de onde parou!) */
    {
        extern volatile int g_in_syscall;
        extern void context_switch_kern(pcb_t *cur, pcb_t *next);
        if (g_in_syscall && pcb_table[prev].is_user) {
            uint64_t *nf = (uint64_t *)pcb_table[next_idx].kernel_rsp;
            serial_puts("[nkf] slot=");
            serial_puthex((uint32_t)next_idx);
            serial_puts(" ik=");
            serial_puthex((uint32_t)pcb_table[next_idx].in_kern);
            serial_puts(" cr3next=");
            serial_puthex((uint32_t)(pcb_table[next_idx].pml4 & 0xFFFFFFFF));
            serial_puts(" cr3cur=");
            serial_puthex((uint32_t)(pcb_table[prev].pml4 & 0xFFFFFFFF));
            serial_puts(" rax=");
            serial_puthex((uint32_t)nf[14]);
            serial_puts("\r\n");
            context_switch_kern(&pcb_table[prev], &pcb_table[next_idx]);
            return;
        }
    }
    {
        /* ~~ debug: frame do proximo processo antes do switch ~~ */
        static int dbg_cs = 0;
        if (dbg_cs < 4 && pcb_table[next_idx].pid >= 3) {
            dbg_cs++;
            uint64_t *fr = (uint64_t *)pcb_table[next_idx].kernel_rsp;
            serial_puts("[cs] krsp=");
            serial_puthex((uint32_t)pcb_table[next_idx].kernel_rsp);
            serial_puts(" pml4=");
            serial_puthex((uint32_t)pcb_table[next_idx].pml4);
            serial_puts("\r\n[fr] rip=");
            serial_puthex((uint32_t)fr[15]);
            serial_puts(" cs=");
            serial_puthex((uint32_t)fr[16]);
            serial_puts(" rsp=");
            serial_puthex((uint32_t)fr[18]);
            serial_puts("\r\n");
        }
    }
    context_switch(&pcb_table[prev], &pcb_table[next_idx]);
}

/* ~~ setup_linux_user_stack_dyn ~ wrapper pro ELF dinâmico (#71) ~~
 * AT_BASE aponta pro INTERPRETADOR (ld-musl); musl ld.so usa AT_PHDR
 * pra achar o Ehdr/e_entry do binário principal (não precisa AT_ENTRY)~ */
uint64_t setup_linux_user_stack_dyn(pcb_t *pcb, uint64_t user_stack_top,
                                    uint64_t phdr, uint64_t phent, uint64_t phnum,
                                    uint64_t elf_base, char **argv, int argc,
                                    char **envp, int envc,
                                    uint64_t interp_base, uint64_t main_entry,
                                    int is_dynamic) {
    (void)main_entry;
    uint64_t at_base = is_dynamic ? interp_base : elf_base;
    return setup_linux_user_stack(pcb, user_stack_top,
                                  phdr, phent, phnum,
                                  at_base, argv, argc, envp, envc);
}

/* ♥ proc_yield ~ "Me da a vez, CPU! >_<" */
/* ~ essa funcao aqui e a mais importante, presta atencao baka! */
void proc_yield(void) {
    schedule();
}






/* ~~ setup_linux_user_stack ~~
 * Monta a pilha do usuário no formato Linux x86_64:
 *   argc, argv[NULL], envp[NULL], auxv[], strings
 * Tudo no estilo que o musl espera~ escreve no topo da pilha
 * (user_stack_top) e devolve o novo RSP apontando pro argc.
 * Se phdr/phent/phnum = 0, omite AT_PHDR/PHENT/PHNUM (ninguém
 *  sente falta mesmo~ mas o musl chora sem AT_PHDR as vezes)
 * ~~ kyun! ~~ */
uint64_t setup_linux_user_stack(pcb_t *pcb, uint64_t user_stack_top,
                                uint64_t phdr, uint64_t phent, uint64_t phnum,
                                uint64_t elf_base,
                                char **argv, int argc,
                                char **envp, int envc) {
    uint64_t *sp = (uint64_t *)user_stack_top;
    (void)pcb;

    /* ~~ debug: quantas vezes e com que topo~ ~~ */
    extern uint32_t dbg_setup_count;
    dbg_setup_count++;
    serial_puts("[setup] top=");
    serial_puthex((uint32_t)user_stack_top);
    serial_puts(" n=");
    serial_puthex(dbg_setup_count);
    serial_puts("\r\n");

    /* ~~ Strings dos argumentos ficam no TOPO da pilha ~~
     * Layout Linux x86_64 (de baixo pra cima):
     *   argc, argv[], NULL, envp[], NULL, auxv[], strings
     * Antes a gente intercalava as strings entre o argv e o
     * environ — e o musl via os bytes de "XORG" como primeiro
     * entry do environ! getenv("PIXMAN_DISABLE") do pixman
     * lia "XORG\0XOR" como ponteiro (não-canônico) e o XORG
     * tomava #GP no strncmp~ rssrsrs */
    uint64_t str_ptrs[8];
    for (int i = argc - 1; i >= 0; i--) {
        const char *s = (argv && argv[i]) ? argv[i] : "";
        size_t len = 0;
        while (s[len]) len++;
        sp = (uint64_t *)((uint8_t *)sp - (len + 1));
        for (size_t j = 0; j <= len; j++) ((uint8_t *)sp)[j] = (uint8_t)s[j];
        str_ptrs[i] = (uint64_t)sp;
    }

    /* ~~ Strings do ambiente (mesma danca do argv) ~~
     * O FVWM precisa do DISPLAY=:0 pra achar o servidor!~ */
    uint64_t env_ptrs[8];
    for (int i = envc - 1; i >= 0; i--) {
        const char *s = (envp && envp[i]) ? envp[i] : "";
        size_t len = 0;
        while (s[len]) len++;
        sp = (uint64_t *)((uint8_t *)sp - (len + 1));
        for (size_t j = 0; j <= len; j++) ((uint8_t *)sp)[j] = (uint8_t)s[j];
        env_ptrs[i] = (uint64_t)sp;
    }

    /* ~~ 16 bytes pseudo-aleatórios pro AT_RANDOM ~~
     * O kernel Linux de verdade pega do /dev/random~
     * A gente pega do /dev/memes — igualmente seguro! */
    sp -= 2;
    sp[0] = 0xBAADF00DBEEFCACEULL;
    sp[1] = 0xDEADBEEFCAFEBABEULL;
    uint64_t random_addr = (uint64_t)sp;

    /* ~~ Vetor auxiliar ~~
     * Layout Linux: cada par é [type][value] na memória (type no
     * endereço MENOR), e o AT_NULL fica no TOPO (último lido).
     * A gente escreve de trás pra frente: AT_NULL primeiro, e
     * cada par com value antes do type (quem manda é o *--sp)~
     * O musl static-pie usa AT_BASE pra se auto-relocar, então
     * sem AT_BASE (ou com ele no lugar errado) ele reloca em 0~
     * e o mundo desaba. Confia na ordem! kyun! */
    *--sp = 0;  *--sp = 0;             /* AT_NULL — topo da pilha de pares */
    if (phnum) {
        *--sp = phdr;  *--sp = 3;     /* AT_PHDR — onde tao os headers~ */
        *--sp = phent; *--sp = 4;     /* AT_PHENT — tamanho de cada um~ */
        *--sp = phnum; *--sp = 5;     /* AT_PHNUM — quantos program headers~ */
    }
    *--sp = 0;      *--sp = 23;        /* AT_SECURE — "to suave, sem seccomp" */
    *--sp = 0x1000; *--sp = 6;         /* AT_PAGESZ — 4KB, padrao~ */
    *--sp = elf_base; *--sp = 7;       /* AT_BASE — base do PIE pro self-reloc~ */
    *--sp = random_addr; *--sp = 15;   /* AT_RANDOM — "sorteia um numero ai!" */

    /* ~~ Ambiente: ponteiros + NULL terminador ~~
     * AGORA com variaveis de verdade! O musl procura o environ
     * logo apos o argv — e o FVWM le o DISPLAY daqui~ kyun~
     * Ordem Linux (baixo→alto): argc, argv[], 0, envp[], 0, auxv[].
     * Escrevendo de tras pra frente: auxv, 0 (env), envp, 0 (argv),
     * argv, argc. Antes had 2 zeros antes do env e nenhum depois,
     * o que deixava environ vazio e o AT_PHDR/AT_BASE fora do alcance. */
    *--sp = 0;   /* termina o envp[] */
    for (int i = envc - 1; i >= 0; i--) *--sp = env_ptrs[i];
    *--sp = 0;   /* termina o argv[] */

    /* ~~ Argumentos: o array de ponteiros + argc ~~ */
    if (argc > 0 && argv) {
        for (int i = argc - 1; i >= 0; i--) *--sp = str_ptrs[i];
        *--sp = (uint64_t)argc;
    } else {
        *--sp = 0;  /* argv: lista vazia */
        *--sp = 0;  /* argc = 0 */
    }

    return (uint64_t)sp;
}

/* ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
 * ♥ FORK REAL (issue #72) ~ o pai clona o filho de verdade!~
 * O Popen do Xorg precisa: pipe → fork → dup2 → execl → waitpid~
 * Sem fork de verdade o xkbcomp nunca roda e o XKB morre~ */
extern int map_user_4kb(uint64_t pml4_pa, uint64_t vaddr);

/* devolve o PA do frame recém-mapeado pro VA no filho (identity!)~
 * ATENÇÃO: o filho herda identity mapping de 2MB (huge pages)! Se
 * não dividir primeiro, o map_user_4kb vê "huge já mapeada" e não
 * aloca frame — e o readback leria o frame como se fosse PT (lixo,
 * write em non-canonical → #GP na cara~ rssrsrs aprendi na prática!) */
extern int split_2mb_pde(uint64_t pml4_pa, uint64_t vaddr);
static uint64_t child_frame_for(uint64_t child_pml4, uint64_t va) {
    split_2mb_pde(child_pml4, va & ~0x1FFFFFULL);
    if (map_user_4kb(child_pml4, va) < 0) return 0;
    uint64_t *pml4 = (uint64_t *)(uintptr_t)child_pml4;
    uint64_t *pdpt = (uint64_t *)(uintptr_t)(pml4[(va >> 39) & 0x1FF] & ~0xFFFULL);
    uint64_t *pd   = (uint64_t *)(uintptr_t)(pdpt[(va >> 30) & 0x1FF] & ~0xFFFULL);
    uint64_t *pt   = (uint64_t *)(uintptr_t)(pd[(va >> 21) & 0x1FF] & ~0xFFFULL);
    uint64_t pte   = pt[(va >> 12) & 0x1FF];
    if (!(pte & 1)) return 0;
    /* ~~ split_2mb_pde preserva os frames do PAI e map_user_4kb nao
     * aloca nada quando o PTE ja existe. Sem isso o filho compartilha
     * a MESMA pagina fisica da pilha: o canary do dash e escrito pelo
     * pai depois do fork -> __stack_chk_fail -> hlt -> #GP. Forca
     * frame novo antes de copiar o conteudo. */
    {
        void *fresh = mmap_user(0, 4096, 3, 0);
        if (!fresh) return 0;
        pt[(va >> 12) & 0x1FF] = ((uint64_t)(uintptr_t)fresh & ~0xFFFULL) | 0x07;
        __asm__ volatile("invlpg (%0)" :: "r"(va) : "memory");
        pte = pt[(va >> 12) & 0x1FF];
    }
    return pte & 0x000FFFFFFFFFF000ULL;   /* só bits 51:12 (NX/avail fora!) */
}

/* copia página user: fonte lida pelo VA direto (CR3 é o pai na syscall)~ */
static void copy_user_space(uint64_t src_pml4_pa, uint64_t dst_pml4_pa,
                            uint64_t skip_a_lo, uint64_t skip_a_hi,
                            uint64_t skip_b_lo, uint64_t skip_b_hi) {
    uint64_t *sp4 = (uint64_t *)(uintptr_t)src_pml4_pa;
    for (int i = 0; i < 512; i++) {
        uint64_t e4 = sp4[i];
        if (!(e4 & 1) || !(e4 & 4)) continue;
        uint64_t *sp3 = (uint64_t *)(uintptr_t)(e4 & 0x000FFFFFFFFFF000ULL);
        for (int j = 0; j < 512; j++) {
            uint64_t e3 = sp3[j];
            if (!(e3 & 1) || !(e3 & 4)) continue;
            if (e3 & 0x80) continue;
            uint64_t *sp2 = (uint64_t *)(uintptr_t)(e3 & 0x000FFFFFFFFFF000ULL);
            for (int k = 0; k < 512; k++) {
                uint64_t e2 = sp2[k];
                if (!(e2 & 1) || !(e2 & 4)) continue;
                uint64_t base = ((uint64_t)i << 39) | ((uint64_t)j << 30) | ((uint64_t)k << 21);
                if (e2 & 0x80) {
                    uint64_t pa2 = e2 & 0x000FFFFFE00000ULL;   /* bits 51:21 */
                    for (int n = 0; n < 512; n++) {
                        uint64_t va = base + ((uint64_t)n << 12);
                        if ((va >= skip_a_lo && va < skip_a_hi) ||
                            (va >= skip_b_lo && va < skip_b_hi)) continue;
                        uint64_t fr = child_frame_for(dst_pml4_pa, va);
                        if (!fr) {
                            serial_puts("[fork!] huge sem frame va=");
                            serial_puthex((uint32_t)(va >> 12));
                            serial_puts("\r\n");
                            continue;
                        }
                        for (int b = 0; b < 1024; b++)
                            ((uint32_t *)(uintptr_t)fr)[b] =
                                ((uint32_t *)(uintptr_t)(pa2 + ((uint64_t)n << 12)))[b];
                        /* ~~ debug TCB: página que contém o fs_base do forktest ~~ */
                        if (va == 0x40206000ULL) {
                            uint64_t srcv = *(uint64_t *)(uintptr_t)(pa2 + 0x818);
                            uint64_t dstv = *(uint64_t *)(uintptr_t)(fr + 0x818);
                            serial_puts("[fork] tcb src=");
                            serial_puthex((uint32_t)(srcv >> 32));
                            serial_puthex((uint32_t)(srcv & 0xFFFFFFFF));
                            serial_puts(" dst=");
                            serial_puthex((uint32_t)(dstv >> 32));
                            serial_puthex((uint32_t)(dstv & 0xFFFFFFFF));
                            serial_puts(" pa2=");
                            serial_puthex((uint32_t)(pa2 >> 12));
                            serial_puts("\r\n");
                        }
                    }
                } else {
                    uint64_t *spt = (uint64_t *)(uintptr_t)(e2 & 0x000FFFFFFFFFF000ULL);
                    for (int n = 0; n < 512; n++) {
                        uint64_t e1 = spt[n];
                        if (!(e1 & 1) || !(e1 & 4)) continue;
                        uint64_t va = base + ((uint64_t)n << 12);
                        if ((va >= skip_a_lo && va < skip_a_hi) ||
                            (va >= skip_b_lo && va < skip_b_hi)) continue;
                        uint64_t pa1 = e1 & 0x000FFFFFFFFFF000ULL;
                        uint64_t fr = child_frame_for(dst_pml4_pa, va);
                        if (!fr) {
                            serial_puts("[fork!] leaf sem frame va=");
                            serial_puthex((uint32_t)(va >> 12));
                            serial_puts("\r\n");
                            continue;
                        }
                        for (int b = 0; b < 1024; b++)
                            ((uint32_t *)(uintptr_t)fr)[b] =
                                ((uint32_t *)(uintptr_t)pa1)[b];
                    }
                }
            }
        }
    }
}

/* cópia rasa das regiões do vm_map (dados já foram pelo walker)~ */
static void vm_map_copy_to(struct vm_map *dst, struct vm_map *src) {
    vm_map_entry_t *e = src->head;
    while (e) {
        uint64_t size = (e->end > e->start) ? (e->end - e->start) : 0;
        if (size)
            vm_map_fixed((vm_map_t *)dst, NULL, 0, e->start, size, e->prot, e->flags);
        e = e->next;
    }
}

int proc_fork(uint64_t *parent_kframe) {
    pcb_t *par = process_current();
    if (!par || !parent_kframe) return -1;

    int slot = -1;
    for (int i = 0; i < MAX_PROC; i++)
        if (pcb_table[i].state == PROC_EMPTY) { slot = i; break; }
    if (slot < 0) { serial_puts("[fork] sem slot\r\n"); return -1; }

    void *kstack = kmalloc(STACK_SIZE);
    if (!kstack) { serial_puts("[fork] sem kstack\r\n"); return -1; }

    uint64_t child_pml4 = pml4_deep_copy_user();
    if (!child_pml4) { kfree(kstack); serial_puts("[fork] sem pml4\r\n"); return -1; }

    pcb_t *p = &pcb_table[slot];
    p->pid = next_pid++;
    p->state = PROC_READY;
    p->is_user = 1;
    {
        int ni = 0;
        while (par->name[ni] && ni < PROC_NAME_MAX - 5) { p->name[ni] = par->name[ni]; ni++; }
        p->name[ni] = 'f'; p->name[ni+1] = 'k'; p->name[ni+2] = '\0';
    }
    p->rsp0 = (uint64_t)kstack + STACK_SIZE;
    p->pml4 = child_pml4;
    p->parent_pid = par->pid;
    p->exit_code = 0;
    p->program_break = par->program_break;
    p->heap_start = par->heap_start;
    p->vm_map = (struct vm_map *)kmalloc(sizeof(struct vm_map));
    if (p->vm_map) {
        vm_map_init((vm_map_t *)p->vm_map, 0x10000, 0x7FFFF000ULL);
        if (par->vm_map) vm_map_copy_to((struct vm_map *)p->vm_map,
                                        (struct vm_map *)par->vm_map);
    }
    p->vmspace = 0;
    p->fs_base = par->fs_base;
    for (int ci = 0; ci < 256; ci++) p->cwd[ci] = par->cwd[ci];

    if (slot >= pcb_count) pcb_count = slot + 1;

    serial_puts("[fork] copiando memoria...\r\n");
    copy_user_space(par->pml4, child_pml4,
                    (uint64_t)(uintptr_t)kstack & ~0xFFFULL,
                    ((uint64_t)(uintptr_t)kstack + STACK_SIZE + 0xFFF) & ~0xFFFULL,
                    (par->rsp0 - STACK_SIZE) & ~0xFFFULL,
                    (par->rsp0 + 0xFFF) & ~0xFFFULL);
    serial_puts("[fork] memoria ok\r\n");

    /* ~~ fd table própria pro filho — do POOL estático, no slot dele~~
     * NÃO troca o fdtab global: quem continua rodando é o PAI! */
    {
        extern void fds_dup_into_slot(int child_slot);
        extern void *fds_tab_addr(int slot);
        int cslot = (int)(p - pcb_table);
        fds_dup_into_slot(cslot);          /* copia conteúdo pro pool~ */
        p->fds_tab = fds_tab_addr(cslot);  /* e aponta o PCB pro slot! */
    }

    /* ~~ frame do filho: IRET-frame completo de 20 qwords~~
     * O frame da SYSCALL tem layout próprio (syscall_entry.asm):
     *   kframe[13]=rcx=return RIP, kframe[6]=r11=return RFLAGS,
     *   e o USER RSP tá na variável current_rsp0 (xchg da entry)!
     * O filho recebe TUDO igual ao pai mas com RAX=0~ */
    extern uint64_t current_rsp0;
    uint64_t user_rsp_now = current_rsp0;
    {   /* ~~ debug TLS: lê o FS MSR AO VIVO em vez de confiar no PCB~~ */
        uint32_t lo, hi;
        __asm__ volatile("rdmsr" : "=a"(lo), "=d"(hi) : "c"(0xC0000100));
        uint64_t live_fs = ((uint64_t)hi << 32) | lo;
        serial_puts("[fork] pcb_fs=");
        serial_puthex((uint32_t)(par->fs_base >> 32));
        serial_puthex((uint32_t)(par->fs_base & 0xFFFFFFFF));
        serial_puts(" live_fs=");
        serial_puthex((uint32_t)(live_fs >> 32));
        serial_puthex((uint32_t)(live_fs & 0xFFFFFFFF));
        serial_puts("\r\n");
        p->fs_base = live_fs ? live_fs : par->fs_base;
        /* ~~ filho herda o estado XMM/SSE do pai no momento do fork ~~ */
        for (int w = 0; w < 512; w++) p->fpu_state[w] = par->fpu_state[w];
    }
    uint64_t *sp = (uint64_t *)p->rsp0;
    sp -= 20;
    for (int q = 0; q < 15; q++) sp[q] = parent_kframe[q];  /* r15..rax */
    sp[14] = 0;                     /* RAX = 0 → fork() retorna 0 no filho! */
    /* ~~ return RIP/RFLAGS originais estão no STASH da entry~~
     * (sub rsp,16 antes dos pushes): kframe[15]=RIP, kframe[16]=RFLAGS~
     * O kframe[1] (slot do rcx) foi sobrescrito com o arg4 pelo Zig~ */
    sp[15] = parent_kframe[15];     /* RIP de retorno (stash!) */
    sp[16] = 0x1B;                  /* CS ring3 */
    sp[17] = parent_kframe[16];     /* RFLAGS de retorno (stash!) */
    sp[18] = user_rsp_now;          /* RSP = user rsp do pai na syscall */
    sp[19] = 0x23;                  /* SS ring3 */
    p->kernel_rsp = (uint64_t)sp;
    p->user_rsp = user_rsp_now;
    p->user_rip = parent_kframe[15];

    {
        uint64_t *f = (uint64_t *)p->kernel_rsp;
        serial_puts("[fkf] rax=");
        serial_puthex((uint32_t)f[14]);
        serial_puts(" rip=");
        serial_puthex((uint32_t)(f[15] & 0xFFFFFFFF));
        serial_puts(" rsp=");
        serial_puthex((uint32_t)f[18]);
        serial_puts("\r\n");
    }
    serial_puts("[fork] pid=");
    serial_puthex((uint32_t)p->pid);
    serial_puts(" pronto!\r\n");
    {
        extern int g_trace_window;
        g_trace_window = 60;   /* loga as próximas 60 syscalls completas~ */
    }
    return p->pid;
}



/* ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
 * ♥ CLONE (Linux 56) ~ threads estilo POSIX pro musl!~
 * Thread = PCB novo COMPARTILHANDO PML4/vm_map/fd_table com o pai
 * (zero cópia de memória!). O musl prepara o trampolino no `stack`
 * novo — o kernel só troca RSP e devolve 0 no filho~ kyun~ */
int proc_clone_thread(uint64_t flags, uint64_t newsp,
                      uint64_t ptid, uint64_t ctid,
                      uint64_t tls, uint64_t *parent_kframe) {
    pcb_t *par = process_current();
    if (!par || !parent_kframe) return -1;

    /* só threads (o fork "de verdade" já tem caminho próprio)~ */
    #define CLONE_VM_       0x00000100ULL
    #define CLONE_FS_       0x00000200ULL
    #define CLONE_FILES_    0x00000400ULL
    #define CLONE_SIGHAND_  0x00000800ULL
    #define CLONE_THREAD_   0x00010000ULL
    #define CLONE_SYSVSEM_  0x00040000ULL
    #define CLONE_SETTLS_   0x00080000ULL
    #define CLONE_PARENT_SETTID_ 0x00100000ULL
    #define CLONE_CHILD_CLEARTID_ 0x00200000ULL
    #define CLONE_CHILD_SETTID_  0x01000000ULL

    if (!(flags & CLONE_THREAD_) || !(flags & CLONE_VM_)) {
        serial_puts("[clone] flags sem THREAD/VM — EINVAL\r\n");
        return -22; /* -EINVAL: musl não usa clone-fork aqui */
    }

    int slot = -1;
    for (int i = 0; i < MAX_PROC; i++)
        if (pcb_table[i].state == PROC_EMPTY) { slot = i; break; }
    if (slot < 0) { serial_puts("[clone] sem slot\r\n"); return -1; }

    void *kstack = kmalloc(STACK_SIZE);
    if (!kstack) { serial_puts("[clone] sem kstack\r\n"); return -1; }

    pcb_t *p = &pcb_table[slot];
    for (int j = 0; j < (int)sizeof(pcb_t); j++)
        ((uint8_t *)p)[j] = 0;
    p->pid = next_pid++;
    p->state = PROC_READY;
    p->is_user = 1;
    {
        int ni = 0;
        while (par->name[ni] && ni < PROC_NAME_MAX - 4) { p->name[ni] = par->name[ni]; ni++; }
        p->name[ni] = 't'; p->name[ni+1] = 'h'; p->name[ni+2] = '\0';
    }
    p->rsp0 = (uint64_t)kstack + STACK_SIZE;
    /* ~~ COMPARTILHADOS (é isso que faz ser thread!)~~ */
    p->pml4 = par->pml4;
    p->vm_map = par->vm_map;
    p->fds_tab = par->fds_tab;
    p->program_break = par->program_break;
    p->heap_start = par->heap_start;
    p->parent_pid = par->pid;
    p->th_parent_pid = par->pid;
    p->vmspace = 0;
    p->in_kern = 0;
    for (int ci = 0; ci < 256; ci++) p->cwd[ci] = par->cwd[ci];

    if (slot >= pcb_count) pcb_count = slot + 1;

    /* ~~ TLS: FS.base da thread~~ */
    p->fs_base = (flags & CLONE_SETTLS_) ? tls : par->fs_base;
    for (int w = 0; w < 512; w++) p->fpu_state[w] = par->fpu_state[w];

    /* ~~ clear_tid: zera no exit pra acordar o joiner~~ */
    p->clear_tid = (flags & CLONE_CHILD_CLEARTID_) ? (volatile long *)ctid : 0;

    /* ~~ notificações de TID (escrita direta em VA user — CR3 é o pai)~~ */
    if ((flags & CLONE_PARENT_SETTID_) && ptid)
        *(int *)(uintptr_t)ptid = p->pid;
    if ((flags & CLONE_CHILD_SETTID_) && ctid)
        *(int *)(uintptr_t)ctid = p->pid;

    /* ~~ frame do filho: igual ao pai, mas NOVO RSP e RAX=0~~
     * O musl preparou o trampolino (fn/arg) na base do stack novo —
     * quando a CPU der iretq, ele roda lá~ */
    uint64_t *sp = (uint64_t *)p->rsp0;
    sp -= 20;
    for (int q = 0; q < 15; q++) sp[q] = parent_kframe[q];
    sp[14] = 0;                          /* RAX=0: filho "retorna" 0 */
    sp[15] = parent_kframe[15];          /* RIP de retorno (stash)   */
    sp[16] = 0x1B;                       /* CS ring3                 */
    sp[17] = parent_kframe[16];          /* RFLAGS (stash)           */
    sp[18] = newsp ? newsp : parent_kframe[18];
    sp[19] = 0x23;                       /* SS                       */
    p->kernel_rsp = (uint64_t)sp;
    p->user_rsp = sp[18];
    p->user_rip = sp[15];

    serial_puts("[clone] tid=");
    serial_puthex((uint32_t)p->pid);
    serial_puts(" fs=");
    serial_puthex((uint32_t)(p->fs_base >> 12));
    serial_puts("\r\n");
    return p->pid;
}

/* ~~ exit de THREAD: NÃO derruba espaço/fds compartilhados~~
 * Zera clear_tid (joiner enxerga via poll) e libera só o PCB.
 * O kernel stack vaza por ora (documentado — barato e raro~) */
void proc_thread_exit(int code) {
    pcb_t *me = process_current();
    if (!me) return;
    if (me->clear_tid) {
        *me->clear_tid = 0;              /* tid=0: joiner solta~ */
        __asm__ volatile("" ::: "memory");
    }
    serial_puts("[thexit] pid=");
    serial_puthex((uint32_t)me->pid);
    serial_puts(" code=");
    serial_puthex((uint32_t)code);
    serial_puts("\r\n");
    me->exit_code = code;
    me->state = PROC_EMPTY;              /* sem zombie: join é por futex */
    schedule();
    for (;;) __asm__ volatile("hlt");
}
/* ♥ fim clone/threads ♥ */

/* ♥ process.c ~ arquivo fofinho do OvsbMkM! kyun~ <3 */

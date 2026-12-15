// OvsbOS ORRA - Process Manager (Fase 3).
// Porte de process.zig do Redondo para Rust puro.
//
// Estado de um processo, PCB, escalonador round-robin cooperativo com
// context switch real (context_switch.asm).
//
// O escalonamento e cooperativo: um processo rende a CPU chamando
// `scheduler()`. A preempcao (timer de interrupcao) chega na Fase 4.
//
// Concorrencia: single-core, sem preempcao e sem IRQs ate a Fase 4 — a
// lista global de processos e `static mut` acessada sem lock. Quando a
// preempcao chegar, isto precisa de `spin::Mutex` (ver Notas).

use core::alloc::Layout;

/// Estado de um processo.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProcState {
    Running,
    Ready,
    /// Bloqueado (ex.: FUTEX_WAIT). O escalonador não escolhe; só volta
    /// a Running com um wake explícito (futex) ou timeout do timer.
    Waiting,
    Zombie,
}

/// Estado do processo `pid` (None se ele não existe mais).
pub unsafe fn proc_state(pid: usize) -> Option<ProcState> {
    let p = find_pid(pid);
    if p.is_null() {
        None
    } else {
        Some((*p).state)
    }
}

/// Troca o estado do processo `pid` (futex bloqueia/acorda).
pub unsafe fn set_proc_state(pid: usize, state: ProcState) {
    let p = find_pid(pid);
    if !p.is_null() {
        (*p).state = state;
    }
}

// File descriptors por processo.
pub const FD_STDIN: usize = 0;
pub const FD_STDOUT: usize = 1;
pub const FD_STDERR: usize = 2;
pub const FD_FIRST: usize = 3;
pub const FD_TABLE_SIZE: usize = 64;
pub const FD_NONE: usize = 0;
pub const FD_FB0: usize = 1;
pub const FD_INPUT_EVENT0: usize = 2;
pub const FD_INPUT_EVENT1: usize = 3;
pub const FD_SOCKET: usize = 4;
pub const FD_MEMPOOL: usize = 5;
pub const FD_FILE: usize = 6;
pub const FD_EPOLL: usize = 7;
pub const FD_NULL: usize = 8;
/// Diretorio aberto (getdents64): `sock` = indice do diretorio no VFS
/// (0=/, 1=/bin, 2=/dev, 3=/proc, 4=/etc); `off` = offset de leitura.
pub const FD_DIR: usize = 9;
/// Arquivo gravavel do tmpfs (/tmp/): `sock` = indice no tmpfs;
/// `off` = offset de leitura/escrita.
pub const FD_TMP: usize = 10;
/// /dev/tty0 (terminal virtual): o Xfbdev abre p/ VT switching.
/// Leitura retorna EOF; escrita descarta; ioctls VT_* sao no-op.
pub const FD_TTY: usize = 11;
/// /dev/ptmx (master do pty): `sock` = endpoint master do socket.
/// Leitura/escrita bloqueante via o peer (o slave). ioctls:
/// TIOCGPTN (numero) e TIOCSPTLCK (unlock, no-op).
pub const FD_PTY_MASTER: usize = 12;
/// /dev/pts/N (slave do pty): `sock` = endpoint slave.
/// ioctls: TIOCSCTTY (no-op), TCGETS/TCSETS (termios padrao).
pub const FD_PTY_SLAVE: usize = 13;
/// stdio (fd 0/1/2): `sock` = o numero do fd original (0, 1 ou 2).
/// Sem isso, um dup2(1, 10) copiava kind FD_NONE e o write no fd 10
/// dava EBADF (do_write so aceitava fd 1/2 por numero). Com FD_STD,
/// o dup herda o kind e o read/write despacham pelo `sock`.
pub const FD_STD: usize = 14;
/// /dev/dri/card0 (DRM virgl, Fase 7): `sock` = slot do arquivo DRM.
/// ioctls: DRM_IOCTL_VIRTGPU_* + VERSION/GET_CAP/GEM_CLOSE.
pub const FD_DRI: usize = 15;

/// /dev/input/event1 (mouse evdev, struct input_event): `sock` nao
/// usado (0). ioctls: EVIOCGRAB/EVIOCGBIT (ver kernel::input).
pub const FD_INPUT_EVENT2: usize = 17;

/// Arquivo do /sys minimo (Fase 7, libdrm): `sock` = indice em
/// syscalls::SYS_FILES (uevent/vendor/device/... do virtio-gpu).
/// Somente leitura; o conteudo vem de uma tabela estatica.
pub const FD_SYS: usize = 16;

/// Uma entrada da tabela de FDs (8 bytes).
/// `kind` = tipo (FD_FB0, FD_SOCKET, ...); `sock` = indice do objeto
/// (endpoint de socket, pool de memfd, arquivo do initramfs);
/// `off` = offset de leitura (arquivos) / tamanho (memfd).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FdEntry {
    pub kind: u8,
    pub sock: u16,
    pub spare: u8,
    pub off: u32,
}

impl FdEntry {
    const fn none() -> Self {
        FdEntry {
            kind: 0,
            sock: 0,
            spare: 0,
            off: 0,
        }
    }
}

/// Registradores guardados para o context switch.
/// O layout e um `repr(C)` com campos de 8 bytes, na ordem de declaracao —
/// deve casar exatamente com `context_switch.asm`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Regs {
    pub rax: usize,
    pub rbx: usize,
    pub rcx: usize,
    pub rdx: usize,
    pub rdi: usize,
    pub rsi: usize,
    pub rbp: usize,
    pub rsp: usize,
    pub r8: usize,
    pub r9: usize,
    pub r10: usize,
    pub r11: usize,
    pub r12: usize,
    pub r13: usize,
    pub r14: usize,
    pub r15: usize,
    pub rip: usize,
    pub rflags: usize,
    pub cs: usize,
    pub ss: usize,
    pub ds: usize,
    pub es: usize,
    pub fs: usize,
    pub gs: usize,
}

/// Tamanho da stack de cada processo (bytes).
pub const STACK_SIZE: usize = 4096;

/// PCB: descritor de processo.
pub struct PCB {
    pub pid: usize,
    /// Estado FPU/SSE do processo (FXSAVE, 512 bytes alinhados em 16;
    /// 528 p/ caber o alinhamento em runtime). Sem isto, um processo
    /// que usava XMM (o memcpy do musl usa) tinha os registradores
    /// sobrescritos por outro na troca de contexto — GPF em movups
    /// com ponteiro corrompido (Toca Desktop, 2026-12-12).
    pub fpu: [u8; 528],
    pub fpu_ok: bool,
    pub ppid: usize,
    /// Thread-group id (getpid): = pid p/ processo normal; p/ thread
    /// (clone CLONE_THREAD) = pid do lider do grupo. O ORRA tem um so
    /// espaco de endereco, entao threads sao PCBs que compartilham a
    /// memoria — o tgid e o que distingue getpid (tgid) de gettid (pid).
    pub tgid: usize,
    /// Endereco do child_tidptr (CLONE_CHILD_CLEARTID): no exit da
    /// thread o kernel escreve 0 aqui (o pthread_join espera via
    /// futex nesse endereco). 0 = nao e thread / sem cleartid.
    pub clear_tid: usize,
    pub state: ProcState,
    pub is_user: bool,
    pub regs: Regs,
    pub heap: *mut u8,
    pub heap_size: usize,
    pub fds: [FdEntry; FD_TABLE_SIZE],
    pub next: *mut PCB,
    pub parent: *mut PCB,
    pub children: *mut PCB,
    pub name: [u8; 64],
    pub exit_code: usize,
    pub stack: [u8; STACK_SIZE],
    /// Entry point do userland (0 p/ threads do kernel).
    pub entry: usize,
    /// true quando o processo ja entrou em Ring 3 alguma vez (o
    /// scheduler usa context_switch normal a partir dai; antes disso
    /// usa iretq — ver `switch_to_user_first`).
    pub entered: bool,
    /// Stack do usuario (base + tamanho). P/ processos criados por
    /// `create_user_process` e a propria stack do PCB; p/ ELFs e uma
    /// regiao da arena 0x04000000.
    pub user_stack_base: usize,
    pub user_stack_size: usize,
    /// Base da stack do PAI no momento do fork (0 = nao e filho de
    /// fork ou ja deu execve). O ORRA tem um so espaco de endereco e
    /// o fork copia a stack do pai p/ uma arena nova — mas ponteiros
    /// p/ a stack do pai guardados na memoria compartilhada (heap,
    /// ex.: o `args` do fvwm apontando p/ `arg2` na stack) continuam
    /// apontando p/ a stack do PAI. O pai reusa a stack (ex.: formata
    /// o argv do proximo modulo no mesmo slot) e o filho le dado
    /// velho no execve (bug real 2026-12-04: FvwmIconMan recebeu fd 9
    /// — do FvwmPager — em vez de 7). O execve traduz esses ponteiros
    /// p/ a stack do filho com esta base (ver translate_fork_stack_ptr).
    pub fork_parent_stack_base: usize,
    /// Topo da stack de kernel propria do processo (arena 0x0A000000,
    /// 8 KB). Cada processo user tem a sua: sem isso, dois processos
    /// user em syscall colidiriam na mesma TSS rsp0 (Fase 5).
    pub kernel_stack_top: usize,
    /// Heap do processo (brk): base e fim atual.
    pub brk_base: usize,
    pub brk_end: usize,
    /// Bitset dos blocos da arena anônima que este processo referencia
    /// (brk/mmap): bit i = bloco i do anon. No fork o filho herda a
    /// cópia e cada bloco ganha +1 ref; no exit/execve solta os seus.
    /// Sem isto, a memória de processos mortos ficava presa pra sempre.
    pub mem_blocks: [u64; crate::anon::MAX_BLOCKS / 64],
    /// Nível do escalonador multinível (MLFQ): 0 = mais alta, sobe
    /// quando a tarefa esgota o quantum e desce quando cede cedo
    /// (tarefa de I/O). Ver scheduler().
    pub prio: u8,
    /// ms do último switch-in (0 = nunca rodou). Serve pro quantum e
    /// pro envelhecimento das filas.
    pub last_run_ms: u64,
    /// Ação por sinal (2026-12-12): 0 = default, 1 = ignorar, outro =
    /// endereço do handler no user. Indexado pelo número do sinal
    /// (0..31, 0 não usado).
    pub sig_handler: [usize; 32],
    /// Flags por sinal (SA_SIGINFO etc.) e restorer (endereço do stub
    /// que o handler retorna; ele chama sigreturn).
    pub sig_flags: [u32; 32],
    pub sig_restorer: [usize; 32],
    /// Máscara de sinais bloqueados (bit 0 = sinal 1). usize = u64 aqui.
    pub sig_blocked: usize,
    /// Base do slot ET_DYN do processo (0 = ET_EXEC ou nativo, sem
    /// slot). Compartilhado no fork (+1 ref), liberado no exit e no
    /// execve (apos carregar a imagem nova). Ver elf.rs (slots).
    pub dyn_base: u64,
    /// Base do segmento FS (TLS) do processo, definida por arch_prctl
    /// SET_FS (compat Linux / musl). O escalonador programa o MSR
    /// FS_BASE a cada troca para um processo user (ver star.rs).
    pub fs_base: usize,
    /// Diretorio de trabalho (para openat relativo / getcwd).
    /// Sem FS real: comeca em "/" e so conhece diretorios do VFS.
    pub cwd: [u8; 64],
    pub cwd_len: usize,
    /// Frame da syscall Linux (`syscall`, nao `int 0x80`) salvo pelo
    /// stub em star.rs — POR PROCESSO. Antes era um `static mut`
    /// global (star::linux_frame): quando um processo bloqueava numa
    /// syscall (ex.: waitpid no Pclose do X) e o escalonador rodava
    /// outro processo, a syscall do outro SOBRESCREVIA o frame global
    /// e o primeiro processo voltava com registradores errados
    /// (o X crashava apos o waitpid do xkbcomp com rip/rsp lixo,
    /// 2026-12-04). O escalonador salva/restaura estes campos a cada
    /// troca, como ja faz com fs_base (TLS).
    pub linux_frame: [usize; 16],
    /// RIP/RFLAGS/RSP do usuario no momento da instrucao `syscall`
    /// (rcx/r11/rsp na entrada) — tambem por processo, pelo mesmo
    /// motivo (antes globais em star.rs / syscall_entry.asm).
    pub linux_user_rip: usize,
    pub linux_user_rflags: usize,
    pub linux_user_rsp: usize,
    /// Snapshot dos 5 qwords no topo da stack de kernel do processo
    /// (o frame de retorno da syscall: [RIP, CS, RFLAGS, RSP, SS] no
    /// `int 0x80`, [ret, a6, rsp, rflags, rip] no `syscall` Linux),
    /// tirado no switch-out. No switch-in o escalonador compara:
    /// enquanto o processo esta fora da CPU, NINGUEM pode escrever
    /// nesse frame — se mudou, alguem corrompeu o retorno da syscall
    /// e o `iretq`/`sysret` vai pular p/ lixo (crash EXC vec=6
    /// rip=0x0 do pid 5 no xstart, 2026-12-04: o frame virou
    /// [0, 0x8, 0x282, ...]).
    /// So 5 qwords (40 bytes), NAO 168: o `context_switch` faz
    /// `pushfq` abaixo do rsp corrente ao trocar, e o rsp de uma
    /// syscall Linux fica a ~40 bytes do topo — fotografar 168 bytes
    /// pegava o proprio RFLAGS do pushfq e dava falso positivo
    /// (pid 6, 2026-12-04: 1 qword 0x51410c0 -> 0x202).
    pub frame_snap: [usize; 5],
    pub frame_snap_valid: bool,
    /// PML4 (espaço de endereço) do processo. Threads (CLONE_VM)
    /// compartilham a do grupo; kernel threads apontam para a do
    /// bootstrap (sem dono).
    pub pml4: usize,
    /// true = este PCB tem uma referência no refcount de espaços de
    /// endereço (paging::as_release no remove_process).
    pub pml4_ref: bool,
}

/// Arena de stacks de usuario (RAM, identity-mapped): 0x04000000,
/// 64 KB por processo.
pub const USER_STACK_ARENA: usize = 0x0400_0000;
pub const USER_STACK_ARENA_SIZE: usize = 0x100000; // 1 MB: o HotSpot quer ~1 MB por thread
/// 32 MB de arena / 1 MB = 32 stacks simultâneas (slots são reusados no
/// reap). O HotSpot usa ~1 MB por thread (shadow zone + frames).
const USER_STACK_SLOTS: usize = 0x0200_0000 / USER_STACK_ARENA_SIZE;
/// Arena de stacks de kernel: 8 KB por processo, 64 slots.
///
/// Base da arena de stacks de kernel. NÃO é constante: o kmain calcula
/// logo acima do heap (`__heap_end` alinhado a 2 MB) e chama
/// set_kstack_base. Já foi 0x0E000000 (224 MiB) fixo "depois da imagem do
/// kernel" e virava o piso REAL de RAM do sistema (em 208 MiB o kernel
/// alocava stack em RAM inexistente e explodia). Fixo de novo só se o
/// kernel crescer além do valor calculado - por isso é dinâmico, hihi~
static mut KSTACK_BASE: usize = 0x0A00_0000; // default até o kmain ajustar

pub fn kstack_base() -> usize {
    unsafe { KSTACK_BASE }
}

pub fn set_kstack_base(base: usize) {
    unsafe { KSTACK_BASE = base & !0xFFF };
}
pub const KERNEL_STACK_ARENA_SIZE: usize = 0x2000;
/// 512 KB de arena / 8 KB = 64 stacks simultâneas.
const KERNEL_STACK_SLOTS: usize = 0x0008_0000 / KERNEL_STACK_ARENA_SIZE;
/// Bytes reservados pela arena de stacks de kernel inteira.
pub const KERNEL_STACK_ARENA_USED: usize = KERNEL_STACK_SLOTS * KERNEL_STACK_ARENA_SIZE;

// Slots com reuso (2026-12-12): antes era bump puro e cada processo morto
// deixava a stack presa; com fork/exec repetidos a arena acabava sem aviso.
static mut USER_STACK_USED: [bool; USER_STACK_SLOTS] = [false; USER_STACK_SLOTS];
static mut KERNEL_STACK_USED: [bool; KERNEL_STACK_SLOTS] = [false; KERNEL_STACK_SLOTS];

/// Aloca uma stack de usuario (64 KB) na arena. Retorna (base, topo).
pub unsafe fn alloc_user_stack() -> (usize, usize) {
    for i in 0..USER_STACK_SLOTS {
        if !USER_STACK_USED[i] {
            USER_STACK_USED[i] = true;
            let base = USER_STACK_ARENA + i * USER_STACK_ARENA_SIZE;
            return (base, base + USER_STACK_ARENA_SIZE);
        }
    }
    // Arena cheia: é bug de liberação, não falta de RAM. Para com
    // mensagem clara em vez de corromper outra região.
    panic!("arena de stacks de usuario cheia (free_user_stack faltando?)");
}

/// Devolve uma stack de usuario pro slot (no reap do processo).
pub unsafe fn free_user_stack(base: usize) {
    if base >= USER_STACK_ARENA
        && base < USER_STACK_ARENA + USER_STACK_SLOTS * USER_STACK_ARENA_SIZE
    {
        let i = (base - USER_STACK_ARENA) / USER_STACK_ARENA_SIZE;
        USER_STACK_USED[i] = false;
    }
}

/// Aloca uma stack de kernel (8 KB) na arena. Retorna o topo.
pub unsafe fn alloc_kernel_stack() -> usize {
    for i in 0..KERNEL_STACK_SLOTS {
        if !KERNEL_STACK_USED[i] {
            KERNEL_STACK_USED[i] = true;
            return kstack_base() + (i + 1) * KERNEL_STACK_ARENA_SIZE;
        }
    }
    panic!("arena de stacks de kernel cheia (free_kernel_stack faltando?)");
}

/// Devolve uma stack de kernel pro slot (no reap do processo).
pub unsafe fn free_kernel_stack(top: usize) {
    let base = kstack_base();
    if top > base && top <= base + KERNEL_STACK_SLOTS * KERNEL_STACK_ARENA_SIZE {
        let i = (top - base) / KERNEL_STACK_ARENA_SIZE - 1;
        KERNEL_STACK_USED[i] = false;
    }
}

// Lista global de processos (ponteiros crus — ver nota de concorrencia).
static mut PROCESS_LIST: *mut PCB = core::ptr::null_mut();
static mut NEXT_PID: usize = 1;
static mut CURRENT_PID: usize = 0;
static mut TOTAL_PROCESSES: usize = 0;

/// Scheduler ativo (2026-12-04): so vira true no `enter_userland`
/// (primeiro processo em Ring 3). Antes disso (kmain/init) nao ha
/// para onde ceder a CPU — o `vq_wait` do virtio-gpu nao deve chamar
/// o scheduler no init, ou ele tentaria trocar de contexto a partir
/// do boot (pilha errada). Leitores: `sched_active()`.
static mut SCHED_ACTIVE: bool = false;

/// True depois do `enter_userland` (scheduler rodando userland).
pub fn sched_active() -> bool {
    unsafe { SCHED_ACTIVE }
}

/// Trace das ultimas trocas do scheduler (anel de 64): (cur_pid,
/// next_pid, next_rip, cur_rip, next_rsp). Despejado no isr_default
/// quando ha EXC — sem inundar o serial a cada yield (o sleep_yield
/// do xstart faz 300k yields). Instrumentacao de depuracao do crash
/// EXC vec=6 rip=0x0 (2026-12-04). next_rsp: o context_switch faz
/// `mov rsp, r11` com ele — se estiver corrompido, o `ret` pula p/ 0.
static mut SCHED_TRACE: [(usize, usize, usize, usize, usize); 64] = [(0, 0, 0, 0, 0); 64];
static mut SCHED_TRACE_IDX: usize = 0;
static mut SCHED_TRACE_COUNT: usize = 0;

unsafe fn sched_trace_record(cur_pid: usize, next_pid: usize, next_rip: usize, cur_rip: usize, next_rsp: usize) {
    let i = SCHED_TRACE_IDX;
    SCHED_TRACE[i] = (cur_pid, next_pid, next_rip, cur_rip, next_rsp);
    SCHED_TRACE_IDX = (i + 1) % 64;
    SCHED_TRACE_COUNT += 1;
}

/// Despeja as ultimas 32 trocas (mais recente por ultimo).
pub fn sched_trace_dump() {
    unsafe {
        let total = SCHED_TRACE_COUNT;
        crate::serial_write_str("SCHED-TRACE total=");
        crate::serial_write_num(total);
        crate::serial_write_str("\n");
        let n = if total < 32 { total } else { 32 };
        let mut k = 0;
        while k < n {
            // i-esima mais antiga das ultimas n
            let idx = (SCHED_TRACE_IDX + 64 - n + k) % 64;
            let (c, nx, nrip, crip, nrsp) = SCHED_TRACE[idx];
            crate::serial_write_str("  ");
            crate::serial_write_num(c);
            crate::serial_write_str("->");
            crate::serial_write_num(nx);
            crate::serial_write_str(" next_rip=0x");
            crate::serial_write_hex(nrip);
            crate::serial_write_str(" cur_rip=0x");
            crate::serial_write_hex(crip);
            crate::serial_write_str(" next_rsp=0x");
            crate::serial_write_hex(nrsp);
            crate::serial_write_str("\n");
            k += 1;
        }
    }
}

/// Watchpoint de hardware (DR0/DR7) p/ cacar quem zera a stack de
/// kernel de um processo (crash xstart 2026-12-04). Arma um breakpoint
/// de escrita de 8 bytes em `addr`: qualquer escrita la gera #DB
/// (vec 1) e o isr_default imprime o RIP do escritor. O endereco
/// escolhido e a BASE da stack de kernel do pid 5 (0x0E004000): o
/// proprio pid 5 so usa o topo da stack (~1 KB), nunca a base — so o
/// corruptor escreve la. DR7 = L0|G0 (bits 0-1) | R/W0=01 (write,
/// bit 16) | LEN0=10 (8 bytes, bit 19) = 0x90003.
#[allow(dead_code)] // debug antigo (crash xstart 2026-12-04); nao armar mais
pub unsafe fn arm_watchpoint(addr: usize) {
    core::arch::asm!("mov dr0, {0}", in(reg) addr, options(nomem, nostack, preserves_flags));
    core::arch::asm!("mov dr7, {0}", in(reg) 0x90003usize, options(nomem, nostack, preserves_flags));
    crate::serial_write_str("WP armado em 0x");
    crate::serial_write_hex(addr);
    crate::serial_write_str("\n");
}

/// Le o DR6 (status dos breakpoints — qual disparou).
pub unsafe fn debug_status() -> usize {
    let v: usize;
    core::arch::asm!("mov {0}, dr6", out(reg) v, options(nomem, nostack, preserves_flags));
    v
}

/// PID do processo atual.
pub fn current_pid() -> usize {
    unsafe { CURRENT_PID }
}

/// Thread-group id do processo atual (getpid). = pid p/ processo
/// normal; = pid do lider p/ thread (clone CLONE_THREAD).
pub fn current_tgid() -> usize {
    unsafe {
        let pcb = current_pcb();
        if pcb.is_null() {
            return CURRENT_PID;
        }
        (*pcb).tgid
    }
}

/// Define o PID atual (usado antes de `enter_userland`).
pub fn set_current_pid(pid: usize) {
    unsafe {
        CURRENT_PID = pid;
    }
}

/// Retorna o PCB do processo atual (pid == CURRENT_PID), ou nulo.
pub(crate) unsafe fn current_pcb_pub() -> *mut PCB {
    current_pcb()
}

unsafe fn current_pcb() -> *mut PCB {
    let mut p = PROCESS_LIST;
    while !p.is_null() {
        if (*p).pid == CURRENT_PID {
            return p;
        }
        p = (*p).next;
    }
    core::ptr::null_mut()
}

/// Traduz um ponteiro de usuario que aponta p/ a stack do PAI (no
/// momento do fork) p/ o endereco correspondente na stack do processo
/// atual (filho do fork). Devolve o ponteiro inalterado se nao apontar
/// p/ a stack do pai ou se o processo nao for filho de fork (base 0).
/// Motivo: o ORRA tem um so espaco de endereco e o fork copia a stack
/// do pai p/ uma arena nova, mas ponteiros p/ a stack do pai guardados
/// na memoria compartilhada (heap) nao sao rebaseados — o pai reusa a
/// stack e o filho le dado velho. O caso critico e o argv/envp do
/// execve (ex.: fvwm passa os fds dos pipes do modulo em strings na
/// stack; sem a traducao o FvwmIconMan recebia o fd do FvwmPager).
pub unsafe fn translate_fork_stack_ptr(ptr: usize) -> usize {
    let cur = current_pcb();
    if cur.is_null() {
        return ptr;
    }
    let pbase = (*cur).fork_parent_stack_base;
    if pbase == 0 {
        return ptr;
    }
    let cbase = (*cur).user_stack_base;
    let csize = (*cur).user_stack_size;
    if cbase == 0 || csize == 0 {
        return ptr;
    }
    if ptr >= pbase && ptr < pbase + csize {
        return cbase + (ptr - pbase);
    }
    ptr
}

// File descriptor helpers compartilhados pelas syscalls.
pub unsafe fn fd_get(fd: usize) -> Option<FdEntry> {
    let pcb = current_pcb();
    if pcb.is_null() || fd >= FD_TABLE_SIZE {
        return None;
    }
    Some((*pcb).fds[fd])
}

pub unsafe fn fd_put(fd: usize, kind: u8, sock: u16) -> bool {
    let pcb = current_pcb();
    if pcb.is_null() || fd >= FD_TABLE_SIZE {
        return false;
    }
    (*pcb).fds[fd] = FdEntry {
        kind,
        sock,
        spare: 0,
        off: 0,
    };
    true
}

pub unsafe fn fd_alloc(kind: u8, sock: u16) -> Option<usize> {
    let pcb = current_pcb();
    if pcb.is_null() {
        return None;
    }
    // Começa em 0: 0/1/2 são fds normais e, se o programa os fechou,
    // o próximo dup/open DEVE reusá-los (o xterm fecha 0/1/2 e dá dup do
    // pty; sem isso os dups caíam em 3/4/5 e o shell ficava sem stdio).
    let mut fd = 0;
    while fd < FD_TABLE_SIZE {
        if (*pcb).fds[fd].kind as usize == FD_NONE {
            (*pcb).fds[fd] = FdEntry {
                kind,
                sock,
                spare: 0,
                off: 0,
            };
            return Some(fd);
        }
        fd += 1;
    }
    None
}

/// Bit 0 de `FdEntry.spare`: O_NONBLOCK (fcntl F_SETFL / ioctl FIONBIO).
/// Sem ele o read de socket bloqueia para sempre e o servidor X morre
/// de fome servindo um so cliente (2026-12-04).
pub const FD_NONBLOCK: u8 = 1;

/// Marca/desmarca O_NONBLOCK num fd. Retorna false se o fd nao existe.
pub unsafe fn fd_set_nonblock(fd: usize, on: bool) -> bool {
    let pcb = current_pcb();
    if pcb.is_null() || fd >= FD_TABLE_SIZE {
        return false;
    }
    if on {
        (*pcb).fds[fd].spare |= FD_NONBLOCK;
    } else {
        (*pcb).fds[fd].spare &= !FD_NONBLOCK;
    }
    true
}

/// Duplica um fd (dup): copia a entrada para o menor fd livre.
/// Retorna o fd novo ou None. Endpoints de socket ganham +1 ref.
pub unsafe fn fd_dup(fd: usize) -> Option<usize> {
    let pcb = current_pcb();
    if pcb.is_null() || fd >= FD_TABLE_SIZE {
        return None;
    }
    let entry = (*pcb).fds[fd];
    if entry.kind as usize == FD_NONE {
        return None;
    }
    let new_fd = fd_alloc(entry.kind, entry.sock)?;
    (*pcb).fds[new_fd].off = entry.off;
    (*pcb).fds[new_fd].spare = entry.spare;
    let k = entry.kind as usize;
    if k == FD_SOCKET || k == FD_PTY_MASTER || k == FD_PTY_SLAVE {
        crate::socket::add_ref(entry.sock as usize);
    }
    Some(new_fd)
}

/// Duplica um fd para o menor fd livre >= `min` (fcntl F_DUPFD).
pub unsafe fn fd_dup_min(fd: usize, min: usize) -> Option<usize> {
    let pcb = current_pcb();
    if pcb.is_null() || fd >= FD_TABLE_SIZE || min >= FD_TABLE_SIZE {
        return None;
    }
    let entry = (*pcb).fds[fd];
    if entry.kind as usize == FD_NONE {
        return None;
    }
    let mut new_fd = if min < FD_FIRST { FD_FIRST } else { min };
    while new_fd < FD_TABLE_SIZE {
        if (*pcb).fds[new_fd].kind as usize == FD_NONE {
            (*pcb).fds[new_fd] = entry;
            (*pcb).fds[new_fd].off = entry.off;
            let k = entry.kind as usize;
            if k == FD_SOCKET || k == FD_PTY_MASTER || k == FD_PTY_SLAVE {
                crate::socket::add_ref(entry.sock as usize);
            }
            return Some(new_fd);
        }
        new_fd += 1;
    }
    None
}

/// Duplica um fd para um numero fixo (dup2): fecha o destino antes.
pub unsafe fn fd_dup2(fd: usize, newfd: usize) -> Option<usize> {
    let pcb = current_pcb();
    if pcb.is_null() || fd >= FD_TABLE_SIZE || newfd >= FD_TABLE_SIZE {
        return None;
    }
    if fd == newfd {
        if (*pcb).fds[fd].kind as usize == FD_NONE {
            return None;
        }
        return Some(newfd);
    }
    let entry = (*pcb).fds[fd];
    if entry.kind as usize == FD_NONE {
        return None;
    }
    if newfd > 2 {
        fd_close(newfd);
    }
    (*pcb).fds[newfd] = entry;
    let k = entry.kind as usize;
    if k == FD_SOCKET || k == FD_PTY_MASTER || k == FD_PTY_SLAVE {
        crate::socket::add_ref(entry.sock as usize);
    }
    Some(newfd)
}

pub unsafe fn fd_close(fd: usize) -> bool {
    let pcb = current_pcb();
    if pcb.is_null() || fd >= FD_TABLE_SIZE {
        return false;
    }
    // Fechar um fd de socket libera a referencia ao endpoint (refcount):
    // sem isso o peer nunca via o fim do pipe (peer_alive() sempre true
    // e o leitor bloqueava para sempre) — bug real do popen().
    let entry = (*pcb).fds[fd];
    if entry.kind as usize == FD_SOCKET {
        crate::socket::destroy(entry.sock as usize);
    }
    // pty: fechar o master solta o fd e o pin do pty (o slave ve EOF);
    // fechar o slave solta so a referencia do fd (o pin do pty mantem o
    // par vivo ate o master fechar).
    if entry.kind as usize == FD_PTY_MASTER {
        // Solta a referencia deste fd e depois o pin do pty.
        crate::socket::destroy(entry.sock as usize);
        crate::pty::pty_destroy_by_master(entry.sock as usize);
    }
    if entry.kind as usize == FD_PTY_SLAVE {
        crate::socket::destroy(entry.sock as usize);
    }
    // DRM: fechar o card0 destroi o contexto virgl e libera os
    // recursos 3D do arquivo (Fase 7).
    if entry.kind as usize == FD_DRI {
        crate::drm::file_close(entry.sock as usize);
    }
    // evdev: fechar o event0/event1 solta o grab do X (o X
    // crashando libera o teclado de volta p/ o shell).
    crate::input::on_fd_close(entry.kind as usize);
    (*pcb).fds[fd] = FdEntry::none();
    true
}

/// Inicializa o gerenciador de processos.
pub unsafe fn process_init() {
    CURRENT_PID = 0;
    NEXT_PID = 1;
    PROCESS_LIST = core::ptr::null_mut();
    TOTAL_PROCESSES = 0;
}

/// Cria um novo processo (kernel). Retorna nulo se o heap estiver cheio.
pub unsafe fn create_process() -> *mut PCB {
    let pid = NEXT_PID;
    NEXT_PID += 1;
    let raw = alloc::alloc::alloc_zeroed(Layout::new::<PCB>());
    let pcb = raw as *mut PCB;
    if pcb.is_null() {
        return core::ptr::null_mut();
    }
    (*pcb).pid = pid;
    (*pcb).ppid = CURRENT_PID;
    (*pcb).tgid = pid;
    (*pcb).clear_tid = 0;
    (*pcb).state = ProcState::Running;
    (*pcb).is_user = false;
    (*pcb).entry = 0;
    (*pcb).entered = false;
    (*pcb).user_stack_base = 0;
    (*pcb).user_stack_size = 0;
    (*pcb).kernel_stack_top = 0;
    (*pcb).brk_base = 0;
    (*pcb).brk_end = 0;
    // Por default herda o espaço de endereço ativo sem ser dono (kernel
    // threads). fork/thread/execve ajustam depois.
    (*pcb).pml4 = crate::paging::pml4_address() as usize;
    (*pcb).pml4_ref = false;
    (*pcb).prio = 0;
    (*pcb).last_run_ms = 0;
    (*pcb).dyn_base = 0;
    (*pcb).fs_base = 0;
    // diretório padrão do usuário (era "/")
    let cwd = b"/home/user";
    core::ptr::copy_nonoverlapping(
        cwd.as_ptr(),
        core::ptr::addr_of_mut!((*pcb).cwd).cast::<u8>(),
        cwd.len(),
    );
    (*pcb).cwd_len = cwd.len();
    (*pcb).regs = Regs {
        rflags: 0x202, // IF=1: IRQs do PIC chegam (Fase 4)
        cs: 0x18,
        ss: 0x20,
        ds: 0x20,
        es: 0x20,
        fs: 0x20,
        gs: 0x20,
        ..Default::default()
    };
    // Copia do nome via ponteiro cru (sem referencia implicita: o lint
    // `dangerous_implicit_autorefs` proibe autoref em deref de *mut).
    core::ptr::copy_nonoverlapping(
        b"child".as_ptr(),
        core::ptr::addr_of_mut!((*pcb).name).cast::<u8>(),
        5,
    );
    // Stack inicial: comeca no topo do array e cresce para baixo.
    // Alinha o RSP para 16 bytes (requisito da System V AMD64 ABI).
    (*pcb).regs.rsp =
        (core::ptr::addr_of!((*pcb).stack) as usize + STACK_SIZE) & !15usize;
    // stdio (fd 0/1/2) como FD_STD, com `sock` = o numero do fd.
    // Sem isso, um dup2(1, 10) copiava kind FD_NONE e o write no
    // fd 10 dava EBADF. O fork copia a tabela (e o refcount), entao
    // o filho herda os FD_STD do pai (2026-12-04).
    for i in 0..3usize {
        (*pcb).fds[i] = FdEntry {
            kind: FD_STD as u8,
            sock: i as u16,
            spare: 0,
            off: 0,
        };
    }
    (*pcb).next = PROCESS_LIST;
    PROCESS_LIST = pcb;
    if CURRENT_PID != 0 {
        // Vincula o filho ao primeiro processo com pid == pcb.ppid.
        let mut p = PROCESS_LIST;
        while !p.is_null() {
            if (*p).pid == (*pcb).ppid {
                (*p).children = pcb;
                break;
            }
            p = (*p).next;
        }
    }
    TOTAL_PROCESSES += 1;
    pcb
}

/// Encontra um processo pelo PID (ou nulo).
pub unsafe fn find_pid(pid: usize) -> *mut PCB {
    let mut p = PROCESS_LIST;
    while !p.is_null() {
        if (*p).pid == pid {
            return p;
        }
        p = (*p).next;
    }
    core::ptr::null_mut()
}

/// Sincroniza o fim do heap (brk) entre PCBs que compartilham a mesma
/// região (mesmo `brk_base`: fork siblings, que vivem no mesmo espaço
/// de endereço). Devolve o fim efetivo ANTES da atualização e propaga
/// `addr` para todos.
///
/// Por quê: o filho do fork herda uma CÓPIA de brk_end. Como o malloc
/// (bump) do processo é global e compartilhado, o filho pode chamar
/// brk() com um endereço que o pai já usava: o do_brk zerava
/// [brk_end_antigo, addr) por cima de dados vivos do pai (bug real:
/// OopMap zerado no C1, EXC vec=14 em 2026-12-13). Com o máximo do
/// grupo, só zeramos o que ninguém entregou ainda.
pub unsafe fn brk_sync(pcb: *mut PCB, addr: usize) -> usize {
    if pcb.is_null() || (*pcb).brk_base == 0 {
        return if pcb.is_null() { 0 } else { (*pcb).brk_end };
    }
    let base = (*pcb).brk_base;
    // 1) maior brk_end do grupo
    let mut group_end = (*pcb).brk_end;
    let mut p = PROCESS_LIST;
    while !p.is_null() {
        if (*p).brk_base == base && (*p).brk_end > group_end {
            group_end = (*p).brk_end;
        }
        p = (*p).next;
    }
    // 2) propaga o novo fim (só cresce)
    if addr > group_end {
        let mut p = PROCESS_LIST;
        while !p.is_null() {
            if (*p).brk_base == base && (*p).brk_end < addr {
                (*p).brk_end = addr;
            }
            p = (*p).next;
        }
    }
    group_end
}

/// Procura colisão de [from,to) com o brk ou a stack de OUTRO processo
/// (fora do grupo que compartilha o mesmo brk_base). Devolve o pid.
pub unsafe fn brk_conflict(pcb: *mut PCB, from: usize, to: usize) -> Option<usize> {
    if pcb.is_null() {
        return None;
    }
    let base = (*pcb).brk_base;
    let mut p = PROCESS_LIST;
    while !p.is_null() {
        if p != pcb && (*p).brk_base != base {
            let (b0, b1) = ((*p).brk_base, (*p).brk_end);
            if b0 != 0 && from < b1 && b0 < to {
                return Some((*p).pid);
            }
            let s0 = (*p).user_stack_base;
            let s1 = s0 + (*p).user_stack_size;
            if s0 != 0 && from < s1 && s0 < to {
                return Some((*p).pid);
            }
        }
        p = (*p).next;
    }
    None
}

/// Marca no PCB que ele referencia o bloco `addr` da arena anônima
/// (brk/mmap). O exit/execve solta tudo pelo bitset (refcount).
pub unsafe fn mem_track(pcb: *mut PCB, addr: usize) {
    if pcb.is_null() || addr == 0 {
        return;
    }
    if let Some(i) = crate::anon::index_of(addr) {
        (*pcb).mem_blocks[i / 64] |= 1u64 << (i % 64);
    }
}

/// O contrário do mem_track: o munmap já soltou o bloco, então o bit
/// não pode ficar aceso — senão o exit soltaria de novo um bloco que
/// pode ter sido reusado por outro processo, baka~ >_<
pub unsafe fn mem_untrack(pcb: *mut PCB, addr: usize) {
    if pcb.is_null() || addr == 0 {
        return;
    }
    if let Some(i) = crate::anon::index_of(addr) {
        (*pcb).mem_blocks[i / 64] &= !(1u64 << (i % 64));
    }
}

/// fork: o filho herda os mapeamentos do pai (mesmos blocos, +1 ref em
/// cada) — o refcount impede que o exit de um libere a memória do outro.
pub unsafe fn mem_inherit(child: *mut PCB, parent: *mut PCB) {
    (*child).mem_blocks = (*parent).mem_blocks;
    crate::anon::retain_bits(&(*child).mem_blocks);
}

/// exit/execve: solta todos os blocos da arena que o processo referencia.
pub unsafe fn mem_release_all(pcb: *mut PCB) {
    if pcb.is_null() {
        return;
    }
    crate::anon::free_bits(&(*pcb).mem_blocks);
    (*pcb).mem_blocks = [0; crate::anon::MAX_BLOCKS / 64];
}

/// Remove um processo da lista (usado no reap de ZOMBIE).
/// Desde 2026-12-12 devolve também o PCB ao heap e as stacks de
/// usuário/kernel pros slots livres — antes tudo vazava.
pub unsafe fn remove_process(p: *mut PCB) {
    if PROCESS_LIST.is_null() || p.is_null() {
        return;
    }
    if PROCESS_LIST == p {
        PROCESS_LIST = (*p).next;
    } else {
        let mut cur = PROCESS_LIST;
        while !cur.is_null() {
            if (*cur).next == p {
                (*cur).next = (*p).next;
                break;
            }
            cur = (*cur).next;
        }
    }
    // Limpa ponteiros de filho que apontam pro PCB prestes a ser liberado.
    let mut q = PROCESS_LIST;
    while !q.is_null() {
        if (*q).children == p {
            (*q).children = core::ptr::null_mut();
        }
        q = (*q).next;
    }
    crate::futex::remove_pid((*p).pid);
    if (*p).pml4_ref {
        crate::paging::as_release((*p).pml4);
        (*p).pml4_ref = false;
    }
    free_user_stack((*p).user_stack_base);
    free_kernel_stack((*p).kernel_stack_top);
    alloc::alloc::dealloc(p as *mut u8, Layout::new::<PCB>());
}

/// Cria um processo userland (Ring 3) com uma stack de usuario dada.
/// Monta na stack um frame de iretq para `enter_userland_regs()`:
///   [rsp]=entry  [rsp+8]=CS 0x1B  [rsp+16]=RFLAGS 0x202
///   [rsp+24]=user_rsp  [rsp+32]=SS 0x23
/// `stack_top` e o topo da stack (o frame fica 40 bytes abaixo dele);
/// `user_rsp` e o RSP inicial do usuario (== stack_top, ou menor se o
/// carregador ELF ja empilhou argc/argv/auxv).
/// RFLAGS usa IF=1 (Fase 4: PIC remapeado, vetores 32+ validos).
pub unsafe fn create_user_process_at(
    entry: usize,
    name: &str,
    stack_top: usize,
    stack_base: usize,
    stack_size: usize,
) -> *mut PCB {
    let pcb = create_process();
    if pcb.is_null() {
        return core::ptr::null_mut();
    }
    (*pcb).is_user = true;
    (*pcb).entry = entry;
    (*pcb).entered = false;
    (*pcb).user_stack_base = stack_base;
    (*pcb).user_stack_size = stack_size;
    (*pcb).kernel_stack_top = alloc_kernel_stack();
    // Espaço de endereço próprio: cópia do atual, que já contém a imagem
    // carregada por quem chamou. Se não houver frames, segue no atual.
    let as_ = crate::paging::clone_address_space();
    if as_ != 0 {
        (*pcb).pml4 = as_;
        (*pcb).pml4_ref = true;
    }
    let n = core::cmp::min(name.len(), 63);
    core::ptr::copy_nonoverlapping(
        name.as_bytes().as_ptr(),
        core::ptr::addr_of_mut!((*pcb).name).cast::<u8>(),
        n,
    );
    (*pcb).name[n] = 0;

    let frame_rsp = stack_top - 40;
    let f = frame_rsp as *mut usize;
    f.write(entry); // RIP
    f.add(1).write(0x1B); // CS ring3 (0x18 | 3)
    f.add(2).write(0x202); // RFLAGS: IF=1
    f.add(3).write(stack_top); // RSP do usuario
    f.add(4).write(0x23); // SS ring3 (0x20 | 3)
    (*pcb).regs.rsp = frame_rsp;
    (*pcb).regs.rip = entry;
    (*pcb).regs.rflags = 0x202;
    (*pcb).regs.cs = 0x1B;
    (*pcb).regs.ss = 0x23;
    pcb
}

/// Cria um processo userland (Ring 3) cuja stack e a propria stack do
/// PCB (caso da Fase 3 / user_test).
pub unsafe fn create_user_process(entry: usize, name: &str) -> *mut PCB {
    // A stack do PCB ainda nao existe aqui (o PCB e alocado dentro de
    // create_user_process_at); por isso esta variante cria o PCB
    // primeiro e monta o frame na sua stack.
    let pcb = create_process();
    if pcb.is_null() {
        return core::ptr::null_mut();
    }
    (*pcb).is_user = true;
    (*pcb).entry = entry;
    (*pcb).entered = false;
    let stack_base = core::ptr::addr_of!((*pcb).stack) as usize;
    (*pcb).user_stack_base = stack_base;
    (*pcb).user_stack_size = STACK_SIZE;
    (*pcb).kernel_stack_top = alloc_kernel_stack();
    let n = core::cmp::min(name.len(), 63);
    core::ptr::copy_nonoverlapping(
        name.as_bytes().as_ptr(),
        core::ptr::addr_of_mut!((*pcb).name).cast::<u8>(),
        n,
    );
    (*pcb).name[n] = 0;
    let top = (stack_base + STACK_SIZE) & !15usize;
    let frame_rsp = top - 40;
    let f = frame_rsp as *mut usize;
    f.write(entry);
    f.add(1).write(0x1B);
    f.add(2).write(0x202);
    f.add(3).write(top);
    f.add(4).write(0x23);
    (*pcb).regs.rsp = frame_rsp;
    (*pcb).regs.rip = entry;
    (*pcb).regs.rflags = 0x202;
    (*pcb).regs.cs = 0x1B;
    (*pcb).regs.ss = 0x23;
    pcb
}

/// fork(): clona o processo user atual.
/// `frame` e o frame da syscall (syscall.rs) e `ret_ctx` sao os 5
/// valores do frame de interrupcao da CPU (RIP/CS/RFLAGS/RSP/SS) que
/// ficam logo acima do frame (offset 128). O filho recebe uma copia
/// da stack do usuario, um iretq frame proprio apontando para o
/// retorno da syscall (RIP apos o `int 0x80`) e rax=0; o pai recebe
/// o pid do filho. O filho entra via `switch_to_user_first` (iretq),
/// nunca via `context_switch` (que faria `ret` para codigo user em
/// Ring 0). `child_rsp`: Some(stack) quando o chamador e clone() e
/// passou a stack do filho (a2) — o musl passa o argumento de
/// __clone nela ([RSP] do filho = arg; fn vai em r9). Sem isso o
/// filho lia o "arg" da copia da stack do pai (o endereco de retorno
/// p/ posix_spawn) e o child() do posix_spawn faultava em
/// *(arg+0x98) (attr NULL). None = fork/vfork normal (copia da
/// stack do pai). Retorna o pid do filho, ou 0 em falha.
pub unsafe fn fork_current(
    frame: &crate::syscall::Frame,
    ret_ctx: &[usize; 5],
    child_rsp: Option<usize>,
    share_vm: bool,
) -> usize {
    let parent = current_pcb();
    if parent.is_null() || !(*parent).is_user {
        return 0;
    }
    let child = create_process();
    if child.is_null() {
        return 0;
    }
    // Espaço de endereço do filho: thread (CLONE_VM) COMPARTILHA a PML4 do
    // grupo (+1 ref no refcount); fork/vfork ganha uma cópia profunda das
    // tabelas. Nos dois casos os frames mapeados continuam os mesmos
    // (a arena anônima é herdada por refcount), então a visão de memória
    // do filho é a de hoje; o que muda é que cada árvore é privada.
    if share_vm {
        (*child).pml4 = (*parent).pml4;
        (*child).pml4_ref = (*parent).pml4_ref;
        if (*child).pml4_ref {
            crate::paging::as_retain((*child).pml4);
        }
    } else {
        let as_ = crate::paging::clone_address_space();
        if as_ == 0 {
            return 0;
        }
        (*child).pml4 = as_;
        (*child).pml4_ref = true;
    }
    (*child).is_user = true;
    (*child).ppid = (*parent).pid;
    (*child).tgid = (*child).pid; // fork: novo grupo de threads
    (*child).entry = (*parent).entry;
    (*child).entered = false;
    (*child).brk_base = (*parent).brk_base;
    (*child).brk_end = (*parent).brk_end;
    // O filho herda os blocos da arena do pai (brk/mmap): +1 ref em cada
    // para o exit de um não liberar a memória do outro, baka~ >_<
    mem_inherit(child, parent);
    // Sinais: o fork herda handlers e máscara; o execve reseta os
    // handlers (default), como no Linux.
    (*child).sig_handler = (*parent).sig_handler;
    (*child).sig_flags = (*parent).sig_flags;
    (*child).sig_restorer = (*parent).sig_restorer;
    (*child).sig_blocked = (*parent).sig_blocked;
    // Slot ET_DYN: o filho compartilha a imagem do pai (+1 ref).
    // Sem isso, o exit do filho liberaria o slot do pai e o proximo
    // ET_DYN sobrescreveria o pai vivo. O execve do filho libera a
    // sua ref apos carregar a imagem nova (ver execve_load).
    (*child).dyn_base = (*parent).dyn_base;
    if (*child).dyn_base != 0 {
        crate::compat::linux::elf::dyn_slot_share((*child).dyn_base);
    }
    (*child).fs_base = (*parent).fs_base;
    (*child).cwd = (*parent).cwd;
    (*child).cwd_len = (*parent).cwd_len;
    (*child).fds = (*parent).fds;
    // Copia da tabela de fds: endpoints de socket sao compartilhados —
    // incrementa o refcount de cada um, senao o primeiro close (pai ou
    // filho) destruiria o endpoint que o outro ainda usa (bug real:
    // popen() lia EOF porque o pai fechava a ponta de escrita e o peer
    // era desvinculado antes do filho escrever).
    for i in 0..FD_TABLE_SIZE {
        let e = (*child).fds[i];
        let k = e.kind as usize;
        if k == FD_SOCKET || k == FD_PTY_MASTER || k == FD_PTY_SLAVE {
            crate::socket::add_ref(e.sock as usize);
        }
    }
    let n = 63;
    core::ptr::copy_nonoverlapping(
        core::ptr::addr_of!((*parent).name).cast::<u8>(),
        core::ptr::addr_of_mut!((*child).name).cast::<u8>(),
        n,
    );
    // Stack do filho: arena nova (64 KB), copia da stack do pai.
    let (cbase, ctop) = alloc_user_stack();
    (*child).user_stack_base = cbase;
    (*child).user_stack_size = USER_STACK_ARENA_SIZE;
    // Guarda a base da stack do pai no fork: o execve traduz
    // ponteiros p/ a stack do pai (guardados no heap compartilhado)
    // p/ a stack do filho (ver translate_fork_stack_ptr).
    (*child).fork_parent_stack_base = (*parent).user_stack_base;
    (*child).kernel_stack_top = alloc_kernel_stack();
    let pbase = (*parent).user_stack_base;
    let psize = (*parent).user_stack_size;
    let copy = core::cmp::min(psize, USER_STACK_ARENA_SIZE);
    core::ptr::copy_nonoverlapping(pbase as *const u8, cbase as *mut u8, copy);
    // RSP do filho: clone() com stack (a2) usa a stack passada — o
    // filho do musl comeca nela (pop %rdi = arg; call *%r9 = fn).
    // A stack do filho fica no espaco compartilhado (ex.: o topo do
    // frame do posix_spawn, no stack do pai) e o pai fica bloqueado
    // no read do error-pipe ate o filho dar execve, entao o pai nao
    // destroi o frame antes do filho ler os args. fork()/vfork()
    // sem stack usam a mesma posicao relativa na stack nova (copia).
    // fork() de verdade (sem stack explicita) vs clone() com stack:
    // no fork o filho recebe uma COPIA da stack do pai num endereco
    // novo — os ponteiros de stack herdados nos registradores tem de
    // ser transladados (ver abaixo). No clone a stack e a passada e
    // a stack do pai segue valida/compartilhada — nao transladar.
    let is_fork = child_rsp.is_none();
    let child_rsp = match child_rsp {
        Some(rsp) => rsp,
        None => {
            let parent_rsp = ret_ctx[3];
            cbase + parent_rsp.saturating_sub(pbase)
        }
    };
    // Frame de iretq 40 bytes abaixo do RSP do filho (area livre).
    let frame_rsp = child_rsp - 40;
    let f = frame_rsp as *mut usize;
    f.write(ret_ctx[0]); // RIP (apos o int 0x80)
    f.add(1).write(0x1B);
    f.add(2).write(ret_ctx[2]); // RFLAGS do pai
    f.add(3).write(child_rsp);
    f.add(4).write(0x23);
    // Registradores do filho: copia do frame da syscall, rax=0.
    (*child).regs.rax = 0;
    (*child).regs.rbx = frame.rbx;
    (*child).regs.rcx = frame.rcx;
    (*child).regs.rdx = frame.rdx;
    (*child).regs.rdi = frame.rdi;
    (*child).regs.rsi = frame.rsi;
    (*child).regs.rbp = frame.rbp;
    (*child).regs.rsp = frame_rsp;
    (*child).regs.r8 = frame.r8;
    (*child).regs.r9 = frame.r9;
    (*child).regs.r10 = frame.r10;
    (*child).regs.r11 = frame.r11;
    (*child).regs.r12 = frame.r12;
    (*child).regs.r13 = frame.r13;
    (*child).regs.r14 = frame.r14;
    (*child).regs.r15 = frame.r15;
    (*child).regs.rip = ret_ctx[0];
    (*child).regs.rflags = ret_ctx[2];
    (*child).regs.cs = 0x1B;
    (*child).regs.ss = 0x23;
    // Rebasing de ponteiros de stack no fork() (2026-12-04 — "usuario
    // e usuario, sistema e sistema"): o filho recebe uma COPIA da
    // stack do pai num endereco NOVO (um so espaco de endereco, sem
    // COW), mas os registradores sao herdados verbatim — um
    // registrador callee-saved com endereco da stack do pai (o GCC
    // guarda &argv em r12/rbx atraves do fork) continuaria apontando
    // p/ a stack do PAI. O filho entao le/escreve na stack do pai:
    // dois processos dividindo um slot de stack (bug real: openbox e
    // st recebiam o argv do Xfbdev — "-retro" — e morriam com exit 1;
    // o X crashava no malloc por corrupcao cruzada). Translada todo
    // registrador que aponta p/ dentro da stack do pai pelo delta
    // (cbase - pbase); o RSP ja foi transladado acima (child_rsp) e
    // rax/rip/rflags/cs/ss nao sao ponteiros de stack. So no fork de
    // verdade: no clone com stack explicita a stack do pai segue
    // valida e compartilhada (o frame do posix_spawn vive la) e os
    // ponteiros p/ ela NAO podem ser transladados.
    // Limitacao conhecida: os RBP salvos DENTRO da copia da stack
    // (a cadeia de frames) nao sao transladados — so o RBP do
    // registrador. Programas com frame pointer que retornam por
    // varios frames apos o fork podem voltar a apontar p/ a stack do
    // pai; o shell (sem frame pointer, tudo RSP-relativo) nao e
    // afetado, e o caso do registrador (o observado) esta coberto.
    if is_fork {
        let delta = cbase.wrapping_sub(pbase);
        let stack_end = pbase.wrapping_add(psize);
        let mut rb = |v: usize| -> usize {
            if v >= pbase && v < stack_end {
                v.wrapping_add(delta)
            } else {
                v
            }
        };
        (*child).regs.rbp = rb((*child).regs.rbp);
        (*child).regs.rbx = rb((*child).regs.rbx);
        (*child).regs.rcx = rb((*child).regs.rcx);
        (*child).regs.rdx = rb((*child).regs.rdx);
        (*child).regs.rdi = rb((*child).regs.rdi);
        (*child).regs.rsi = rb((*child).regs.rsi);
        (*child).regs.r8 = rb((*child).regs.r8);
        (*child).regs.r9 = rb((*child).regs.r9);
        (*child).regs.r10 = rb((*child).regs.r10);
        (*child).regs.r11 = rb((*child).regs.r11);
        (*child).regs.r12 = rb((*child).regs.r12);
        (*child).regs.r13 = rb((*child).regs.r13);
        (*child).regs.r14 = rb((*child).regs.r14);
        (*child).regs.r15 = rb((*child).regs.r15);
    }
    let _ = ctop;
    (*child).pid
}

/// Cria uma thread real (clone CLONE_VM, ex.: pthread_create do musl).
/// Reaproveita `fork_current` (o ORRA tem um so espaco de endereco, um
/// so pml4, entao a memoria ja e compartilhada) e ajusta o que e
/// especifico de thread:
/// - TLS: fs_base = `tls` (CLONE_SETTLS), nao o do pai — cada thread
///   tem seu struct pthread (o escalonador ja reescreve o tid em
///   FS:0x30 com o pid da thread a cada switch-in).
/// - tgid = tgid do pai (getpid da thread = pid do lider).
/// - CLONE_PARENT_SETTID: escreve o tid da thread em *parent_tidptr.
/// - CLONE_CHILD_CLEARTID: guarda `child_tidptr` p/ o exit zerar
///   (o pthread_join espera via futex nesse endereco).
/// - A stack e a passada (a2): o filho do musl retorna da syscall e
///   o wrapper `__clone` faz pop %rdi (arg) + call *%r9 (fn).
/// Limitacoes conhecidas: a tabela de fds e COPIADA (nao compartilhada
/// — CLONE_FILES aproximado; o refcount de socket protege os peers) e
/// o brk e compartilhado via o lider do grupo (ver do_brk).
pub unsafe fn fork_thread(
    frame: &crate::syscall::Frame,
    ret_ctx: &[usize; 5],
    child_stack: Option<usize>,
    tls: usize,
    parent_tidptr: usize,
    child_tidptr: usize,
    flags: usize,
) -> usize {
    const CLONE_SETTLS: usize = 0x80000;
    const CLONE_PARENT_SETTID: usize = 0x100000;
    const CLONE_CHILD_CLEARTID: usize = 0x200000;
    let parent = current_pcb();
    if parent.is_null() || !(*parent).is_user {
        return 0;
    }
    let parent_tgid = (*parent).tgid;
    // Thread de verdade: compartilha a PML4 do grupo (CLONE_VM).
    let pid = fork_current(frame, ret_ctx, child_stack, true);
    if pid == 0 {
        return 0;
    }
    let child = find_pid(pid);
    if child.is_null() {
        return 0;
    }
    if flags & CLONE_SETTLS != 0 && tls != 0 {
        // TLS da thread: o musl passa TP_ADJ(new) em `tls`, mas o
        // valor observado (0x10944770, heap, zerado) NAO e o struct
        // pthread — o struct de verdade esta no mapa da stack, em
        // `ptid - 0x30` (tid fica em FS:0x30 no musl x86-64; o struct
        // tem self/dtv/canary/tid=pid validos la). Sem isso o FS da
        // thread aponta p/ memoria zerada e o primeiro acesso a
        // pthread_setspecific faultava (EXC vec=14 cr2=lixo,
        // 2026-12-04). Derivar de ptid e o caminho robusto aqui.
        let mut fs = tls;
        if parent_tidptr != 0 && parent_tidptr >= 0x30 {
            let cand = parent_tidptr - 0x30;
            if crate::syscall::user_range_ok(cand, 8) {
                let self_ptr = unsafe { *(cand as *const usize) };
                if self_ptr == cand {
                    fs = cand;
                }
            }
        }
        (*child).fs_base = fs;
    }
    (*child).tgid = parent_tgid;
    if flags & CLONE_CHILD_CLEARTID != 0 {
        (*child).clear_tid = child_tidptr;
    }
    if flags & CLONE_PARENT_SETTID != 0 && parent_tidptr != 0 {
        if crate::syscall::user_range_ok(parent_tidptr, 4) {
            *(parent_tidptr as *mut u32) = pid as u32;
        }
    }
    pid
}

/// Reap de filho zombie (waitpid): retorna (pid, exit_code) ou None.
pub unsafe fn reap_child(parent_pid: usize) -> Option<(usize, usize)> {
    let mut p = PROCESS_LIST;
    while !p.is_null() {
        if (*p).ppid == parent_pid && (*p).state == ProcState::Zombie {
            let pid = (*p).pid;
            let code = (*p).exit_code;
            remove_process(p);
            return Some((pid, code));
        }
        p = (*p).next;
    }
    None
}

/// Ha algum filho (vivo ou zombie) do pid dado?
pub unsafe fn has_child(parent_pid: usize) -> bool {
    let mut p = PROCESS_LIST;
    while !p.is_null() {
        if (*p).ppid == parent_pid && (*p).pid != parent_pid {
            return true;
        }
        p = (*p).next;
    }
    false
}

/// Encerra as outras threads do grupo (semântica do exit_group).
/// Em Linux só o líder vira zombie: as threads somem na hora. Sem isso
/// elas ficavam parkeadas em futex para sempre e o waitpid do pai
/// nunca voltava (o shell travava depois do `java`, 2026-12-15).
pub unsafe fn kill_thread_group(tgid: usize, keep_pid: usize) {
    let mut p = PROCESS_LIST;
    while !p.is_null() {
        let next = (*p).next; // remove_process desliga p da lista
        if (*p).tgid == tgid && (*p).pid != keep_pid {
            remove_process(p);
        }
        p = next;
    }
}

/// Debug do port: despeja a lista de processos no serial. Chamado pelo
/// do_waitpid quando ele parece preso (o shell gira esperando um filho
/// que nunca muda de estado).
pub unsafe fn dump_processes() {
    crate::serial_write_str("== processos:\n");
    let mut p = PROCESS_LIST;
    while !p.is_null() {
        crate::serial_write_str("  pid=");
        crate::serial_write_num((*p).pid);
        crate::serial_write_str(" ppid=");
        crate::serial_write_num((*p).ppid);
        crate::serial_write_str(" state=");
        crate::serial_write_num((*p).state as usize);
        crate::serial_write_str("\n");
        p = (*p).next;
    }
}

/// Escalonador round-robin cooperativo.
///
/// Seleciona o proximo processo RUNNING diferente do atual e faz a troca
/// de contexto. O `context_switch` salva o endereco de retorno do `call`
/// no PCB e RETORNA (push+ret) no proximo processo: quando o processo e
/// Round-robin de verdade: procura o próximo processo Running DEPOIS do
/// atual na lista (com wrap para o início), em vez de sempre o primeiro
/// elegível. O "primeiro elegível" fazia os processos do topo da lista
/// (os mais recentes — `create_process` faz prepend) monopolizarem a CPU
/// quando giram em `scheduler()` (ex.: `do_read` de socket bloqueante):
/// o servidor X (pid 4) travava no `yield` e nunca voltava, porque WM
/// (pid 5) e term (pid 6) ficavam se revezando no topo. Bug real,
/// encontrado 2026-12-03 23:52 ao depurar o servidor X11 mínimo.
/// Salva o frame da syscall Linux (estaticos globais em star.rs e
/// syscall_entry.asm) no PCB do processo dado. O escalonador chama
/// isto antes de trocar para outro processo, para que a syscall do
/// outro nao destrua o frame do processo atual (que pode estar
/// bloqueado numa syscall Linux, ex.: waitpid).
unsafe fn save_linux_frame(pcb: *mut PCB) {
    if pcb.is_null() {
        return;
    }
    core::ptr::copy_nonoverlapping(
        core::ptr::addr_of!(crate::compat::linux::star::linux_frame).cast::<u8>(),
        core::ptr::addr_of_mut!((*pcb).linux_frame).cast::<u8>(),
        16 * core::mem::size_of::<usize>(),
    );
    (*pcb).linux_user_rip = crate::compat::linux::star::linux_user_rip;
    (*pcb).linux_user_rflags = crate::compat::linux::star::linux_user_rflags;
    (*pcb).linux_user_rsp = crate::syscall::linux_user_rsp();
}

/// Endereço alinhado em 16 da área FXSAVE do PCB.
unsafe fn fpu_area(pcb: *mut PCB) -> *mut u8 {
    let base = core::ptr::addr_of_mut!((*pcb).fpu) as usize;
    ((base + 15) & !15) as *mut u8
}

/// Salva FPU/SSE (x87 + XMM0-15 + MXCSR) do processo que sai da CPU.
unsafe fn fpu_save(pcb: *mut PCB) {
    if pcb.is_null() {
        return;
    }
    core::arch::asm!("fxsave64 [{0}]", in(reg) fpu_area(pcb), options(nostack, preserves_flags));
    (*pcb).fpu_ok = true;
}

/// Restaura FPU/SSE do processo que entra. Processo novo (nunca salvo)
/// recebe o estado padrão: FCW 0x037F e MXCSR 0x1F80 (exceções mascaradas).
unsafe fn fpu_restore(pcb: *mut PCB) {
    if pcb.is_null() {
        return;
    }
    if (*pcb).fpu_ok {
        core::arch::asm!("fxrstor64 [{0}]", in(reg) fpu_area(pcb), options(nostack, preserves_flags));
    } else {
        let mxcsr: u32 = 0x1F80;
        core::arch::asm!("fninit", "ldmxcsr [{0}]", in(reg) &mxcsr, options(nostack));
    }
}

/// Restaura o frame da syscall Linux (estaticos globais) a partir do
/// PCB do processo dado. O escalonador chama isto ao trocar PARA um
/// processo, antes do context switch, para que ele retome a syscall
/// com os registradores certos.
unsafe fn restore_linux_frame(pcb: *mut PCB) {
    if pcb.is_null() {
        return;
    }
    core::ptr::copy_nonoverlapping(
        core::ptr::addr_of!((*pcb).linux_frame).cast::<u8>(),
        core::ptr::addr_of_mut!(crate::compat::linux::star::linux_frame).cast::<u8>(),
        16 * core::mem::size_of::<usize>(),
    );
    crate::compat::linux::star::linux_user_rip = (*pcb).linux_user_rip;
    crate::compat::linux::star::linux_user_rflags = (*pcb).linux_user_rflags;
    crate::syscall::set_linux_user_rsp((*pcb).linux_user_rsp);
}

/// MLFQ (2026-12-12): 3 filas de prioridade. 0 = mais alta.
/// O quantum dobra a cada nível (10/20/40 ms) e quem espera demais
/// envelhece de volta pro 0. Pensado pro alvo de 10 MHz: escolha em
/// uma passada O(n) só, sem ordenar fila.
pub const SCHED_LEVELS: u8 = 3;
/// Envelhecimento: quem não roda há este tempo volta ao nível 0.
/// 20 ms (era 1000, 2026-12-12): o X, rebaixado por processar imagens
/// grandes, ficava até 1 s parado atrás dos processos que só esperam
/// E/S (eles "rodam pouco" e sobem ao nível 0). Com 1 s, o socket do
/// Toca Desktop rendia ~130 KB/s e o papel de parede levava 24 s.
const SCHED_AGING_MS: u64 = 20;

fn sched_slice_ms(prio: u8) -> u64 {
    10 << core::cmp::min(prio, SCHED_LEVELS - 1) as u32
}

// --- sinais (2026-12-12) ---
//
// O kernel entrega sinais de excecao (SIGSEGV etc.) a processos de ring 3
// que instalaram handler. O frame de sinal fica na stack do usuario:
//
//   [fp]      restorer      (retorno do handler -> chama sigreturn)
//   [fp+8]    15 GPRs (ordem do Frame)
//   [fp+104]  RIP interrompido
//   [fp+112]  CS
//   [fp+120]  RFLAGS
//   [fp+128]  RSP
//   [fp+136]  SS
//   [fp+144]  mascara de bloqueio antiga
//
// O handler roda como uma chamada normal (rsp % 16 == 8) e o restorer
// pede a volta do contexto (SYS_SIGRETURN / rt_sigreturn Linux).

/// Qwords do contexto salvo no frame de sinal (sem o restorer).
pub const SIG_CTX_WORDS: usize = 21;

/// Vetor de excecao → sinal POSIX (0 = nao entrega).
pub fn exception_signal(vec: usize) -> usize {
    match vec {
        0 => 8,   // #DE -> SIGFPE
        1 => 5,   // #DB -> SIGTRAP
        3 => 5,   // #BP -> SIGTRAP
        4 => 5,   // #OF -> SIGTRAP (aprox.)
        6 => 4,   // #UD -> SIGILL
        13 => 11, // #GP -> SIGSEGV
        14 => 11, // #PF -> SIGSEGV
        16 => 8,  // #MF -> SIGFPE
        17 => 7,  // #AC -> SIGBUS
        19 => 8,  // #XM -> SIGFPE
        _ => 0,
    }
}

/// Entrega o sinal da exceção `vec` ao processo atual se houver handler
/// instalado e o fault veio do ring 3. Reescreve o frame de exceção para
/// o iretq cair no handler. Retorna true se entregou.
pub unsafe fn deliver_signal(frame: *mut crate::syscall::Frame, vec: usize) -> bool {
    let signum = exception_signal(vec);
    let pcb = current_pcb();
    if pcb.is_null() || frame.is_null() || signum == 0 || signum >= 32 {
        return false;
    }
    let h = (*pcb).sig_handler[signum];
    if h == 0 || h == 1 {
        return false; // default/ignorar: segue pro dump
    }
    if !crate::syscall::user_range_ok(h, 1) {
        return false;
    }
    let bit = 1usize << (signum - 1);
    if (*pcb).sig_blocked & bit != 0 {
        return false; // bloqueado: fica pendente (sem fila por ora)
    }
    // Exceções com código de erro da CPU empurram 1 qword a mais antes do
    // RIP (ver isr_common_err em syscall_entry.asm): o frame da CPU começa
    // em base+16 com o error code e o RIP em base+17.
    let has_err = matches!(vec, 8 | 10 | 11 | 12 | 13 | 14 | 17);
    let base = frame as *mut usize;
    let o = 16 + if has_err { 1 } else { 0 };
    let cs = *base.add(o + 1);
    if cs & 3 != 3 {
        return false; // fault no kernel: nunca entrega
    }
    let rsp = *base.add(o + 3);
    let total = (1 + SIG_CTX_WORDS) * 8;
    if rsp < total + 64 {
        return false;
    }
    // Alinha como chamada de funcao: no handler, rsp % 16 == 8.
    let fp = ((rsp - total) & !15usize) - 8;
    if !crate::syscall::user_range_ok(fp, total) {
        return false;
    }
    let out = fp as *mut usize;
    out.write((*pcb).sig_restorer[signum]);
    let ctx = out.add(1);
    let gprs = [
        (*frame).r15, (*frame).r14, (*frame).r13, (*frame).r12, (*frame).r11,
        (*frame).r10, (*frame).r9, (*frame).r8, (*frame).rdi, (*frame).rsi,
        (*frame).rbp, (*frame).rbx, (*frame).rdx, (*frame).rcx, (*frame).rax,
    ];
    for (i, v) in gprs.iter().enumerate() {
        ctx.add(i).write(*v);
    }
    ctx.add(15).write(*base.add(o)); // RIP interrompido
    ctx.add(16).write(*base.add(o + 1)); // CS
    ctx.add(17).write(*base.add(o + 2)); // RFLAGS
    ctx.add(18).write(*base.add(o + 3)); // RSP
    ctx.add(19).write(*base.add(o + 4)); // SS
    ctx.add(20).write((*pcb).sig_blocked);
    (*pcb).sig_blocked |= bit; // bloqueia durante o handler
    // Handler: RDI = sinal; RSI/RDX zerados (sem SA_SIGINFO por ora).
    (*frame).rdi = signum;
    (*frame).rsi = 0;
    (*frame).rdx = 0;
    *base.add(o) = h;
    *base.add(o + 1) = 0x1B;
    *base.add(o + 2) |= 0x200; // RFLAGS com IF ligado
    *base.add(o + 3) = fp;
    *base.add(o + 4) = 0x23;
    true
}

/// Ajusta a mascara de sinais bloqueados (rt_sigprocmask). `how`:
/// 0 = BLOQUEAR, 1 = DESBLOQUEAR, 2 = DEFINIR. Retorna a mascara antiga,
/// ou usize::MAX se `how` for invalido.
pub unsafe fn sig_mask(how: usize, mask: usize) -> usize {
    let pcb = current_pcb();
    if pcb.is_null() {
        return usize::MAX;
    }
    let old = (*pcb).sig_blocked;
    (*pcb).sig_blocked = match how {
        0 => old | mask,
        1 => old & !mask,
        2 => mask,
        _ => return usize::MAX,
    };
    old
}

pub unsafe fn scheduler() {
    let cur_pcb = current_pcb();
    if cur_pcb.is_null() {
        return;
    }
    let now = crate::drivers::pit::now_ms();

    // Contabiliza o processo que está saindo:
    // - esgotou o quantum → desce um nível (mais CPU, menos prioridade);
    // - soltou a CPU cedo (I/O, sleep, bloqueio) → sobe um nível.
    // last_run_ms == 0 = nunca rodou (sem conta).
    if (*cur_pcb).last_run_ms != 0 {
        let ran = now.wrapping_sub((*cur_pcb).last_run_ms);
        let slice = sched_slice_ms((*cur_pcb).prio);
        if ran >= slice {
            if (*cur_pcb).prio + 1 < SCHED_LEVELS {
                (*cur_pcb).prio += 1;
            }
        } else if ran * 4 < slice && (*cur_pcb).prio > 0 {
            (*cur_pcb).prio -= 1;
        }
    }

    // Escolha: menor prio (mais alta) entre os Running, mantendo o
    // round-robin dos empatados (começa depois do atual e dá a volta).
    // O envelhecimento entra na mesma passada: quem está parado há
    // mais de SCHED_AGING_MS é tratado como nível 0.
    let mut next: *mut PCB = core::ptr::null_mut();
    let mut next_prio = u8::MAX;
    let mut p = (*cur_pcb).next;
    let mut pass = 0;
    loop {
        while !p.is_null() && (pass == 0 || p != cur_pcb) {
            if (*p).pid != CURRENT_PID && (*p).state == ProcState::Running {
                let mut pr = (*p).prio;
                if (*p).last_run_ms != 0
                    && now.wrapping_sub((*p).last_run_ms) > SCHED_AGING_MS
                {
                    pr = 0;
                }
                if pr < next_prio {
                    next_prio = pr;
                    next = p;
                }
            }
            p = (*p).next;
        }
        if pass == 1 {
            break;
        }
        pass = 1;
        p = PROCESS_LIST;
    }
    if next.is_null() {
        return; // só o atual está Running; permanece em idle
    }
    // aplica o envelhecimento (sem a penalidade de E/S, que é só da escolha)
    (*next).prio = next_prio; // aplica o envelhecimento
    (*next).last_run_ms = now;

    // Frame da syscall Linux por processo (ver o comentario no PCB):
    // salva o frame global (do processo atual, que esta numa syscall
    // Linux e pode ter bloqueado) no PCB dele e restaura o do proximo
    // processo, ANTES da troca. Sem isso, a syscall do proximo
    // processo sobrescreveria o frame global e o processo atual
    // voltaria com registradores errados (crash do X apos o waitpid
    // do xkbcomp, 2026-12-04).
    unsafe {
        save_linux_frame(cur_pcb);
        restore_linux_frame(next);
        fpu_save(cur_pcb);
        fpu_restore(next);
    }

    // Verificacao GLOBAL dos snapshots (2026-12-04): a cada troca, confere
    // o frame de retorno (topo, 40 bytes) de TODOS os processos user com
    // snapshot valido — nao so do proximo. Assim a corrupcao e pega no
    // PRIMEIRO scheduler() apos acontecer, e o `cur` da vez e o processo
    // que acabou de rodar (o culpado). Sem isso, so se detecta quando o
    // processo corrompido volta a CPU (tarde demais p/ saber quem foi).
    {
        let mut p = PROCESS_LIST;
        while !p.is_null() {
            if (*p).is_user && (*p).entered && (*p).frame_snap_valid && (*p).kernel_stack_top != 0
                && p != cur_pcb
            {
                let top = (*p).kernel_stack_top;
                let live = (top - 40) as *const usize;
                let mut diff = false;
                let mut i = 0;
                while i < 5 {
                    if *live.add(i) != (*p).frame_snap[i] {
                        diff = true;
                        break;
                    }
                    i += 1;
                }
                if diff {
                    crate::serial_write_str("FRAME-CORRUPT-ALL pid=");
                    crate::serial_write_num((*p).pid);
                    crate::serial_write_str(" apos cur=");
                    crate::serial_write_num(CURRENT_PID);
                    crate::serial_write_str("\n snap:");
                    let mut j = 0;
                    while j < 5 {
                        crate::serial_write_str(" 0x");
                        crate::serial_write_hex((*p).frame_snap[j]);
                        j += 1;
                    }
                    crate::serial_write_str("\n live:");
                    let mut k = 0;
                    while k < 5 {
                        crate::serial_write_str(" 0x");
                        crate::serial_write_hex(*live.add(k));
                        k += 1;
                    }
                    crate::serial_write_str("\n");
                    // Extensao do zeramento: desce ate achar o 1o qword
                    // nao-zero (o zeramento pode comecar abaixo da arena
                    // de stacks, na cauda da arena anon — o tamanho
                    // denuncia o escritor) e sobe do topo idem.
                    // Limites da região de stacks de kernel (só p/ o dump).
                    let arena_lo = kstack_base();
                    let arena_hi = kstack_base() + KERNEL_STACK_ARENA_USED;
                    let mut lo = top;
                    while lo > arena_lo {
                        if *(lo as *const usize).sub(1) != 0 {
                            break;
                        }
                        lo -= 8;
                    }
                    let mut hi = top;
                    while hi < arena_hi {
                        if *(hi as *const usize) != 0 {
                            break;
                        }
                        hi += 8;
                    }
                    crate::serial_write_str(" zero-range [0x");
                    crate::serial_write_hex(lo);
                    crate::serial_write_str(" .. 0x");
                    crate::serial_write_hex(hi);
                    crate::serial_write_str(") abaixo:");
                    let mut m = 0;
                    while m < 4 && lo - (m + 1) * 8 >= arena_lo {
                        crate::serial_write_str(" 0x");
                        crate::serial_write_hex(*(lo as *const usize).sub(m + 1));
                        m += 1;
                    }
                    crate::serial_write_str(" acima:");
                    let mut n = 0;
                    while n < 4 && hi + n * 8 < arena_hi {
                        crate::serial_write_str(" 0x");
                        crate::serial_write_hex(*(hi as *const usize).add(n));
                        n += 1;
                    }
                    crate::serial_write_str("\n");
                    crate::compat::linux::syscalls::dump_syscall_ring();
                    sched_trace_dump();
                    loop {
                        core::arch::asm!("cli; hlt", options(nomem, nostack, preserves_flags));
                    }
                }
            }
            p = (*p).next;
        }
    }

    // Snapshot do frame de retorno da syscall do processo atual
    // (switch-out) + verificacao do frame do proximo (switch-in):
    // enquanto um processo user esta fora da CPU, o topo da stack de
    // kernel dele (Frame + frame da CPU, 168 bytes) NAO pode mudar.
    // Se mudou, algum outro contexto escreveu na stack dele e o
    // `iretq` de retorno vai pular p/ lixo (crash EXC vec=6 rip=0x0
    // do pid 5 no xstart). O snapshot so vale p/ processo ja entrado
    // (entered): na 1a entrada nao ha frame ainda.
    if (*cur_pcb).is_user && (*cur_pcb).entered && (*cur_pcb).kernel_stack_top != 0 {
        let top = (*cur_pcb).kernel_stack_top;
        core::ptr::copy_nonoverlapping(
            (top - 40) as *const usize,
            core::ptr::addr_of_mut!((*cur_pcb).frame_snap).cast::<usize>(),
            5,
        );
        (*cur_pcb).frame_snap_valid = true;
    }
    if (*next).is_user && (*next).entered && (*next).frame_snap_valid && (*next).kernel_stack_top != 0 {
        let top = (*next).kernel_stack_top;
        let live = (top - 40) as *const usize;
        let mut diff = false;
        let mut i = 0;
        while i < 5 {
            if *live.add(i) != (*next).frame_snap[i] {
                diff = true;
                break;
            }
            i += 1;
        }
        if diff {
            crate::serial_write_str("FRAME-CORRUPT pid=");
            crate::serial_write_num((*next).pid);
            crate::serial_write_str(" cur=");
            crate::serial_write_num(CURRENT_PID);
            crate::serial_write_str("\n snap:");
            let mut j = 0;
            while j < 5 {
                crate::serial_write_str(" 0x");
                crate::serial_write_hex((*next).frame_snap[j]);
                j += 1;
            }
            crate::serial_write_str("\n live:");
            let mut k = 0;
            while k < 5 {
                crate::serial_write_str(" 0x");
                crate::serial_write_hex(*live.add(k));
                k += 1;
            }
            crate::serial_write_str("\n");
            sched_trace_dump();
            loop {
                core::arch::asm!("cli; hlt", options(nomem, nostack, preserves_flags));
            }
        }
    }

    // Guarda de depuracao (crash EXC vec=6 rip=0x0, 2026-12-04): trocar
    // para um processo com regs.rip==0 faz o context_switch dar `ret`
    // para o endereco 0 em Ring 0. Se disparar, o log mostra quem e.
    // (O guarda de rip nao disparou no repro 2026-12-04 — o crash vem
    // depois da troca, no retorno; por isso o trace registra tambem o
    // regs.rsp do proximo, para checar o `mov rsp, r11` do switch.)
    if (*next).regs.rip == 0 {
        crate::serial_write_str("SCHED-BAD-RIP cur=");
        crate::serial_write_num(CURRENT_PID);
        crate::serial_write_str(" next=");
        crate::serial_write_num((*next).pid);
        crate::serial_write_str(" entered=");
        crate::serial_write_num((*next).entered as usize);
        crate::serial_write_str(" is_user=");
        crate::serial_write_num((*next).is_user as usize);
        crate::serial_write_str("\n");
        sched_trace_dump();
        loop {
            unsafe {
                core::arch::asm!("cli; hlt", options(nomem, nostack, preserves_flags));
            }
        }
    }
    sched_trace_record(
        CURRENT_PID,
        (*next).pid,
        (*next).regs.rip,
        (*cur_pcb).regs.rip,
        (*next).regs.rsp,
    );

    // Atualiza o PID atual para o do proximo processo antes do switch.
    CURRENT_PID = (*next).pid;

    // Troca o espaço de endereço (CR3) antes de entrar no próximo. O kernel
    // está mapeado em todas as PML4, então a stack de kernel atual continua
    // válida depois da troca. Threads compartilham a mesma PML4 (no-op).
    crate::paging::switch_to((*next).pml4);

    if (*next).is_user {
        // Cada processo user tem a sua stack de kernel: a TSS rsp0 e o
        // stub `syscall` (STAR) passam a usa-la. Sem isso, dois users
        // em syscall colidiriam na mesma stack de IRQ.
        crate::tss::set_kernel_stack((*next).kernel_stack_top);
        crate::compat::linux::star::set_linux_stack((*next).kernel_stack_top);
        // TLS do processo (arch_prctl SET_FS): o FS_BASE e por
        // processo; sem reprogramar aqui, um processo herdaria o TLS
        // do anterior (o musl do BusyBox leria errno/TLS errado).
        crate::compat::linux::star::set_fs_base((*next).fs_base);
        // Restaura o tid do musl (FS:0x30) a cada switch-in (2026-12-04,
        // regressao do desktop). Por que: o ORRA tem um unico espaco de
        // endereco (um so pml4, sem COW); o fork() compartilha o TLS do
        // pai com o filho, e o filho (musl, caminho pos-fork) zera o
        // campo tid do proprio TLS — que e o MESMO endereco fisico do
        // tid do pai (o filho do xkbcomp zerava 0x50001d0, o tid do X).
        // O pai acordava do waitpid com tid=0 no TLS, e o musl passava
        // a achar que o recursive mutex input_mutex do X (owner_tid=6)
        // pertencia a outra thread: pthread_mutex_lock -> EBUSY -> futex
        // WAIT em loop -> starvation do scheduler -> o desktop nunca
        // subia. O kernel sabe o pid e o fs_base, entao reescreve o tid
        // aqui, antes do processo voltar a rodar em userspace. So para
        // processos com TLS (fs_base != 0); binarios nativos sem TLS nao
        // sao tocados. O offset 0x30 e o campo tid do struct pthread do
        // musl (confirmado por disassembly do Xfbdev: __init_tp grava o
        // retorno de set_tid_address em FS:0x30).
        if (*next).fs_base != 0 {
            let tid_addr = (*next).fs_base + 0x30;
            if crate::syscall::user_range_ok(tid_addr, 4) {
                unsafe {
                    *(tid_addr as *mut u32) = (*next).pid as u32;
                }
            }
        }
        if !(*next).entered {
            // Primeira entrada: iretq (nunca `ret` para codigo user).
            // Primeira entrada: iretq (nunca `ret` para codigo user).
            // O `switch_to_user_first` salva o contexto do processo
            // atual com rip = endereco apos o call (ver abaixo): quando
            // o processo atual for escalonado de volta via
            // `context_switch`, ele "retorna" para o `return` logo
            // abaixo — e NAO para um trap de unreachable. Por isso a
            // funcao e declarada como retornavel (sem `-> !`): se
            // fosse `-> !`, o compilador poria um `int3` apos o call e
            // o processo retomado cairia nele (#BP vec=3 — bug da
            // Fase 5, shell/fork).
            (*next).entered = true;
            switch_to_user_first(
                &mut (*cur_pcb).regs as *mut Regs,
                &(*next).regs as *const Regs,
            );
            // Ponto de retomada do processo atual (ver comentario
            // acima): na ida, nunca se chega aqui (o switch entra em
            // Ring 3 via iretq); na volta, retorna do scheduler para
            // quem o chamou (do_yield/do_read/do_waitpid).
            return;
        }
    }

    // context_switch e definido em context_switch.asm.
    // rdi = &PCB atual (campo `regs`), rsi = &PCB proximo (campo `regs`).
    context_switch(
        &mut (*cur_pcb).regs as *mut Regs,
        &(*next).regs as *const Regs,
    );
}

// Context switch em assembly (src/kernel/context_switch.asm).
extern "C" {
    fn context_switch(cur: *mut Regs, next: *const Regs);
    fn enter_userland_regs(regs: *const Regs) -> !;
    // Sem `-> !` de proposito: o `switch_to_user_first` salva o
    // rip do processo atual como o endereco apos o call (o `return`
    // do scheduler) — ver o comentario no scheduler. Declarar `-> !`
    // faria o compilador emitir `int3` ali e o processo retomado
    // cairia no trap (#BP).
    fn switch_to_user_first(cur: *mut Regs, next: *const Regs);
}

/// Entrada no Ring 3 via iretq, restaurando os registradores do PCB
/// (context_switch.asm). Nunca retorna.
pub unsafe fn enter_userland(pcb: *mut PCB) -> ! {
    (*pcb).entered = true;
    crate::paging::switch_to((*pcb).pml4);
    // A partir daqui o scheduler esta ativo (ha userland rodando);
    // e seguro ceder a CPU (ex.: vq_wait do virtio-gpu).
    SCHED_ACTIVE = true;
    if (*pcb).is_user && (*pcb).kernel_stack_top != 0 {
        crate::tss::set_kernel_stack((*pcb).kernel_stack_top);
        crate::compat::linux::star::set_linux_stack((*pcb).kernel_stack_top);
    }
    enter_userland_regs(&(*pcb).regs as *const Regs)
}

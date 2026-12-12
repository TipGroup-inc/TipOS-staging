// TipOS sigtest ~ teste da entrega de sinais (2026-12-12).
//
// 1) int3 -> SIGTRAP -> handler -> restorer -> sigreturn -> continua;
// 2) escrita no endereco 0 -> SIGSEGV -> handler -> exit.
//
// Compilado -nostdlib como o tipsh. O restorer chama SYS_SIGRETURN
// (33) pela ABI nativa (int 0x80).

typedef unsigned long ulong;

#define SYS_EXIT 1
#define SYS_WRITE 2
#define SYS_SIGACTION 32
#define SYS_SIGRETURN 33

static long syscall3(long n, long a, long b, long c) {
    long r;
    __asm__ volatile("int $0x80" : "=a"(r) : "a"(n), "D"(a), "S"(b), "d"(c) : "rcx", "r11", "memory");
    return r;
}

static unsigned long strlen_(const char *s) {
    unsigned long n = 0;
    while (s[n]) n++;
    return n;
}
static void print(const char *s) { syscall3(SYS_WRITE, 1, (long)s, (long)strlen_(s)); }
static void print_num(unsigned long v) {
    char b[24];
    int i = 24;
    if (v == 0) b[--i] = '0';
    while (v) { b[--i] = (char)('0' + v % 10); v /= 10; }
    syscall3(SYS_WRITE, 1, (long)(b + i), 24 - i);
}
static void _exit(int code) {
    syscall3(SYS_EXIT, code, 0, 0);
    for (;;) {}
}

// O "restorer": o retorno do handler cai aqui. Pede ao kernel a volta
// do contexto interrompido (o kernel guardou tudo no frame de sinal).
__asm__(
    ".text\n"
    ".global sig_restorer\n"
    "sig_restorer:\n"
    "    mov $33, %rax\n"
    "    int $0x80\n"
    "1:  jmp 1b\n");

extern void sig_restorer(void);

// Layout Linux x86-64 de struct sigaction (32 bytes).
struct sigaction {
    ulong handler;
    ulong flags;
    ulong restorer;
    ulong mask;
};

static volatile int trap_hits = 0;
static volatile int segv_hits = 0;

static void on_trap(int sig) {
    trap_hits++;
    print("handler: recebi o sinal ");
    print_num((ulong)sig);
    print(" (SIGTRAP) e volto pelo sigreturn, kyun~\n");
}

static void on_segv(int sig) {
    segv_hits++;
    print("handler: recebi o sinal ");
    print_num((ulong)sig);
    print(" (SIGSEGV) no endereco 0, hihi~ saindo\n");
    _exit(0);
}

static long install(int signum, void (*fn)(int)) {
    struct sigaction sa;
    sa.handler = (ulong)fn;
    sa.flags = 0;
    sa.restorer = (ulong)sig_restorer;
    sa.mask = 0;
    return syscall3(SYS_SIGACTION, signum, (long)&sa, 0);
}

__attribute__((used)) void _start(void) {
    print("sigtest: instalando SIGTRAP (5)...\n");
    if (install(5, on_trap) != 0) { print("sigaction falhou\n"); _exit(1); }
    __asm__ volatile("int3");
    print("sigtest: voltou do handler! trap_hits=");
    print_num((ulong)trap_hits);
    print("\n");

    print("sigtest: instalando SIGSEGV (11)...\n");
    if (install(11, on_segv) != 0) { print("sigaction falhou\n"); _exit(1); }
    print("sigtest: escrevendo no endereco 0...\n");
    // Pelo ponteiro guardado numa volátil: se o compilador vê o NULL
    // literal, ele emite ud2 em vez de gerar a escrita (hihi~).
    volatile ulong bad = 0;
    *(volatile int *)bad = 0x42;
    print("sigtest: NAO devia chegar aqui, baka~\n");
    _exit(2);
}

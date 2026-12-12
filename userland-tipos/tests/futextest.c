// TipOS futextest ~ teste do futex com fila de espera (2026-12-12).
//
// 1) filho espera num futex (FUTEX_WAIT), pai muda o valor e acorda
//    (FUTEX_WAKE): o filho deve voltar com 0;
// 2) espera com timeout curto num valor que nunca muda: volta
//    -ETIMEDOUT (-110) via timer do PIT.
//
// ABI nativa: futex (34) = (addr, op, val, timeout_ptr); 0=WAIT, 1=WAKE.

typedef unsigned long ulong;

#define SYS_EXIT 1
#define SYS_WRITE 2
#define SYS_FORK 21
#define SYS_WAITPID 20
#define SYS_YIELD 17
#define SYS_FUTEX 34
#define SYS_SET_TLS 35
#define SYS_CLOCKGETTIME 36
#define SYS_NANOSLEEP 37

static long syscall3(long n, long a, long b, long c) {
    long r;
    __asm__ volatile("int $0x80" : "=a"(r) : "a"(n), "D"(a), "S"(b), "d"(c) : "rcx", "r11", "memory");
    return r;
}

static ulong strlen_(const char *s) {
    ulong n = 0;
    while (s[n]) n++;
    return n;
}
static void print(const char *s) { syscall3(SYS_WRITE, 1, (long)s, (long)strlen_(s)); }
static void print_num(long v) {
    char b[24];
    int i = 24;
    ulong u = v < 0 ? (ulong)(-v) : (ulong)v;
    if (u == 0) b[--i] = '0';
    while (u) { b[--i] = (char)('0' + u % 10); u /= 10; }
    if (v < 0) b[--i] = '-';
    syscall3(SYS_WRITE, 1, (long)(b + i), 24 - i);
}
static void _exit(int code) {
    syscall3(SYS_EXIT, code, 0, 0);
    for (;;) {}
}
static void yield(void) { syscall3(SYS_YIELD, 0, 0, 0); }

static long futex_wait(volatile int *addr, int val) {
    return syscall3(SYS_FUTEX, (long)addr, 0, (long)val);
}

// Variante com timeout: o kernel le o timespec do 4o argumento.
static long futex_wait_to(volatile int *addr, int val, long *timeout) {
    long r;
    register long r10 __asm__("r10") = (long)timeout;
    __asm__ volatile("int $0x80" : "=a"(r) : "a"(SYS_FUTEX), "D"((long)addr),
                     "S"(0), "d"((long)val), "r"(r10) : "rcx", "r11", "memory");
    return r;
}
static long futex_wake(volatile int *addr, int n) {
    return syscall3(SYS_FUTEX, (long)addr, 1, (long)n);
}

static volatile int g_word = 0;

__attribute__((used)) void _start(void) {
    long pid = syscall3(SYS_FORK, 0, 0, 0);
    if (pid == 0) {
        // Filho: dorme no futex até o pai acordar.
        print("filho: FUTEX_WAIT...\n");
        long r = futex_wait(&g_word, 0);
        print("filho: acordou r=");
        print_num(r);
        print(" word=");
        print_num(g_word);
        print("\n");
        _exit(r == 0 ? 0 : 1);
    }
    // Pai: espera o filho entrar na fila, muda o valor e acorda.
    for (int i = 0; i < 20000; i++) yield();
    print("pai: FUTEX_WAKE...\n");
    g_word = 1;
    long n = 0;
    // Se o filho ainda não entrou na fila, tenta de novo (se ele já leu
    // o valor novo, sai com EAGAIN e o wake não acha mais ninguém).
    for (int i = 0; i < 20 && n == 0; i++) {
        n = futex_wake(&g_word, 1);
        if (n == 0) yield();
    }
    print("pai: acordou ");
    print_num(n);
    print(" waiter(s)\n");
    int status = 0;
    syscall3(SYS_WAITPID, pid, (long)&status, 0);

    // Timeout: ninguém vai acordar este endereço.
    print("pai: FUTEX_WAIT com timeout de 50ms...\n");
    long ts[2] = { 0, 50 * 1000 * 1000 };
    long r = futex_wait_to(&g_word, 1, ts); // word==1: espera nele
    print("pai: volta do timeout r=");
    print_num(r);
    print(r == -110 ? " (ETIMEDOUT, kyun!)\n" : " (esperava -110!)\n");

    // --- ABI nativa: TLS, clock e sleep ---
    // 128 B: o escalonador grava o tid em fs:0x30 (hack do musl).
    static unsigned long tls[16];
    tls[0] = 0xCAFE;
    syscall3(SYS_SET_TLS, (long)tls, 0, 0);
    unsigned long got = 0;
    __asm__ volatile("mov %%fs:0, %0" : "=r"(got));
    print("tls: fs:0=");
    print_num((long)got);
    print(got == 0xCAFE ? " (ok)\n" : " (esperava 51966!)\n");

    unsigned long t0[2], t1[2];
    syscall3(SYS_CLOCKGETTIME, 0, (long)t0, 0);
    unsigned long req[2] = { 0, 20 * 1000 * 1000 }; // 20 ms
    syscall3(SYS_NANOSLEEP, (long)req, 0, 0);
    syscall3(SYS_CLOCKGETTIME, 0, (long)t1, 0);
    unsigned long long n0 = (unsigned long long)t0[0] * 1000000000ULL + t0[1];
    unsigned long long n1 = (unsigned long long)t1[0] * 1000000000ULL + t1[1];
    unsigned long long dms = (n1 - n0) / 1000000ULL;
    print("nanosleep 20ms: medido ");
    print_num((long)dms);
    print(dms >= 15 ? "ms (ok)\n" : "ms (curto!)\n");
    _exit(0);
}

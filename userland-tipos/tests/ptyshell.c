// TipOS ptyshell ~ diagnostico do "st sem shell" (2026-12-14).
//
// Abre um pty, faz fork e no filho: slave em 0/1/2 + execve("/bin/sh -i").
// O pai escreve um comando no master e dumpa no serial o que o shell
// devolver (prompt, eco, saida). Se o shell nao aparecer aqui, o problema
// e pty/shell; se aparecer, e o st.
//
// ABI nativa (int 0x80). Base 0x02C00000 no link.

typedef unsigned long ulong;

#define SYS_EXIT 1
#define SYS_WRITE 2
#define SYS_READ 3
#define SYS_OPEN 4
#define SYS_IOCTL 6
#define SYS_CLOSE 7
#define SYS_POLL 13
#define SYS_FORK 21
#define SYS_EXECVE 22
#define SYS_DUP2 28

#define O_RDWR 2
#define TIOCGPTN 0x80045430
#define POLLIN 1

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
    syscall3(SYS_WRITE, 1, (long)&b[i], 24 - i);
}

struct pollfd_ { int fd; short events; short revents; };

static int has_data(int fd, int ms) {
    struct pollfd_ p;
    p.fd = fd;
    p.events = POLLIN;
    p.revents = 0;
    return syscall3(SYS_POLL, (long)&p, 1, ms) > 0;
}

static char *const envp[] = { "PATH=/bin", "HOME=/home/user", "TERM=st", 0 };

__attribute__((used)) void _start(void) {
    print("ptyshell: inicio\n");
    int m = (int)syscall3(SYS_OPEN, (long)"/dev/ptmx", O_RDWR, 0);
    print("ptyshell: open(ptmx)=");
    print_num(m);
    print("\n");
    if (m < 0) syscall3(SYS_EXIT, 1, 0, 0);
    // O TIOCGPTN nativo nao e roteado p/ o pty (so o caminho Linux), mas
    // este e o primeiro pty do boot: o slot e o 0.
    const char *path = "/dev/pts/0";
    int s = (int)syscall3(SYS_OPEN, (long)path, O_RDWR, 0);
    print("ptyshell: open(slave)=");
    print_num(s);
    print("\n");
    if (s < 0) syscall3(SYS_EXIT, 1, 0, 0);

    long pid = syscall3(SYS_FORK, 0, 0, 0);
    if (pid == 0) {
        print("child: antes do dup2\n");
        syscall3(SYS_DUP2, s, 0, 0);
        syscall3(SYS_DUP2, s, 1, 0);
        syscall3(SYS_DUP2, s, 2, 0);
        syscall3(SYS_CLOSE, m, 0, 0);
        syscall3(SYS_CLOSE, s, 0, 0);
        print("child: apos dup2, exec /bin/sh\n");
        // Primeiro uma execucao nao-interativa (prova o pty), depois o
        // shell interativo (prova o prompt/termios).
        char *argv[] = { "/bin/sh", "-c", "echo oi-nao-interativo; exec /bin/sh -i", 0 };
        syscall3(SYS_EXECVE, (long)"/bin/sh", (long)argv, (long)envp);
        print("child: exec falhou!\n");
        syscall3(SYS_EXIT, 127, 0, 0);
    }
    syscall3(SYS_CLOSE, s, 0, 0);
    const char *cmd = "echo oi-do-pty\n";
    syscall3(SYS_WRITE, m, (long)cmd, (long)strlen_(cmd));

    char buf[512];
    for (int k = 0; k < 60; k++) {
        if (!has_data(m, 1000)) {
            continue; // segue esperando: o TCG e lento
        }
        long n = syscall3(SYS_READ, m, (long)buf, sizeof(buf) - 1);
        if (n <= 0) {
            print("ptyshell: read=");
            print_num(n);
            print("\n");
            break;
        }
        buf[n] = 0;
        print("[pty] ");
        syscall3(SYS_WRITE, 1, (long)buf, n);
    }
    print("ptyshell: fim (60 tentativas)\n");
    syscall3(SYS_EXIT, 0, 0, 0);
}

// TipOS tipsh (Fase 5) — userland em Ring 3, binário estático, -nostdlib.
// Fork fofinho do shell do OvsbOs pro FHS do TipOS, moe moe kyun~ <3
//
// Contrato com o kernel (syscalls nativas via int 0x80):
//   exit=1, write=2, read=3, open=4, mmap=5, ioctl=6, close=7,
//   connect=12, poll=13, memfd_create=14, munmap=16, yield=17,
//   fcntl=18, brk=19, waitpid=20, fork=21, execve=22, getpid=23.
// Framebuffer via open("/dev/fb0") + mmap + ioctl(FB_FLUSH).
// Teclado via read(0) (o kernel bloqueia com yield ate haver tecla).
//
// Comandos: help, version, fbtest, mouse, hello, linux, x11, fork, exit.
// O shell e carregado do initramfs pelo carregador ELF do kernel
// (src/compat/linux/elf.rs) e lancado por `execve` — nao e linkado
// no kernel como na Fase 3 (user_test) nem no Redondo (entry points).

#include <stddef.h>
#include <stdint.h>

#include "font8x8.h"

/* --- syscalls nativas (int 0x80) --- */
#define SYS_EXIT 1
#define SYS_WRITE 2
#define SYS_READ 3
#define SYS_OPEN 4
#define SYS_MMAP 5
#define SYS_IOCTL 6
#define SYS_CLOSE 7
#define SYS_CONNECT 12
#define SYS_POLL 13
#define SYS_MEMFD_CREATE 14
#define SYS_MUNMAP 16
#define SYS_YIELD 17
#define SYS_FCNTL 18
#define SYS_BRK 19
#define SYS_WAITPID 20
#define SYS_FORK 21
#define SYS_EXECVE 22
#define SYS_GETPID 23
#define SYS_MEMINFO 31
#define FB_FLUSH 0x4601
#define FB_INFO 0x4600
#define PROT_READ 1
#define PROT_WRITE 2
#define MAP_SHARED 1

#define FB_WIDTH 1280
#define FB_HEIGHT 800

typedef struct {
    uint64_t addr;
    uint32_t width;
    uint32_t height;
    uint32_t pitch;
    uint32_t size;
    uint32_t reserved;
} fb_info_t;

static long syscall3(long number, long arg1, long arg2, long arg3) {
    long result;
    __asm__ volatile (
        "int $0x80"
        : "=a"(result)
        : "a"(number), "D"(arg1), "S"(arg2), "d"(arg3)
        : "rcx", "r11", "memory"
    );
    return result;
}

static long syscall6(long number, long arg1, long arg2, long arg3,
                     long arg4, long arg5, long arg6) {
    long result;
    register long r10 __asm__("r10") = arg4;
    register long r8 __asm__("r8") = arg5;
    register long r9 __asm__("r9") = arg6;
    __asm__ volatile (
        "int $0x80"
        : "=a"(result)
        : "a"(number), "D"(arg1), "S"(arg2), "d"(arg3),
          "r"(r10), "r"(r8), "r"(r9)
        : "rcx", "r11", "memory"
    );
    return result;
}

static long sys_write(int fd, const void *buf, size_t count) {
    return syscall3(SYS_WRITE, fd, (long)buf, (long)count);
}
static long sys_read(int fd, void *buf, size_t count) {
    return syscall3(SYS_READ, fd, (long)buf, (long)count);
}
static long sys_open(const char *path) { return syscall3(SYS_OPEN, (long)path, 0, 0); }
static long sys_open_flags(const char *path, long flags, long mode) {
    return syscall3(SYS_OPEN, (long)path, flags, mode);
}
__attribute__((unused)) static long sys_close(int fd) { return syscall3(SYS_CLOSE, fd, 0, 0); }
static long sys_ioctl(int fd, long cmd, void *arg) {
    return syscall3(SYS_IOCTL, fd, cmd, (long)arg);
}
static long sys_mmap(void *addr, size_t len, int prot, int flags, int fd, long off) {
    return syscall6(SYS_MMAP, (long)addr, (long)len, prot, flags, fd, off);
}
static long sys_yield(void) { return syscall3(SYS_YIELD, 0, 0, 0); }
static long sys_fork(void) { return syscall3(SYS_FORK, 0, 0, 0); }
static long sys_waitpid(long pid, int *status) {
    return syscall3(SYS_WAITPID, pid, (long)status, 0);
}
// Ambiente padrao passado no execve (2026-12-04): o shell executava
// com envp=NULL, entao o X nao tinha PATH e o `sh` do Popen nao
// achava o `xkbcomp` (exit 127, "Failed to compile keymap"). Com
// PATH=/bin o Popen acha o xkbcomp em /bin/xkbcomp.
// FHS do TipOS: HOME fica em /home/user e o PATH nao tem /usr, baka~ >_<
static char *default_envp[] = {
    "PATH=/bin",
    "HOME=/home/user",
    "SHELL=/bin/tipsh",
    "TERM=linux",
    NULL
};
// Ambiente p/ clientes X (fvwm/st): igual ao default + DISPLAY.
// XDG_DATA_DIRS=/share faz o fontconfig achar as fontes em
// /share/fonts (o TipOS nao tem /usr/share). FVWM_USERDIR aponta
// pro ~/.fvwm do usuario, onde mora a config do fvwm.
static char *x_envp[] = {
    "PATH=/bin",
    "HOME=/tmp",
    "TERM=linux",
    "DISPLAY=:0",
    "XDG_DATA_DIRS=/share",
    "XDG_CONFIG_DIRS=/etc/xdg",
    "XDG_CACHE_HOME=/tmp",
    "FONTCONFIG_FILE=/etc/fonts/fonts.conf",
    NULL
};
// O fvwm escreve estado/cache em $HOME, e o /home do initramfs é
// somente-leitura. Por isso HOME/FVWM_USERDIR apontam pra /tmp (gravável)
// e o `-f` do fvwm lê a config do FHS em /home/user/.fvwm/config.
static char *wm_envp[] = {
    "PATH=/bin",
    "HOME=/tmp",
    "TERM=linux",
    "DISPLAY=:0",
    "XDG_DATA_DIRS=/share",
    "XDG_CONFIG_DIRS=/etc/xdg",
    "XDG_CACHE_HOME=/tmp",
    "FONTCONFIG_FILE=/etc/fonts/fonts.conf",
    "FVWM_USERDIR=/tmp",
    "FVWM_DATADIR=/share/fvwm",
    "FVWM_MODULEDIR=/share/fvwm/modules",
    NULL
};
static long sys_execve(const char *path, char *const *argv) {
    return syscall3(SYS_EXECVE, (long)path, (long)argv, (long)default_envp);
}
static long sys_execve_env(const char *path, char *const *argv, char *const *envp) {
    return syscall3(SYS_EXECVE, (long)path, (long)argv, (long)envp);
}
// Espera aproximada cedendo a CPU (o kernel nao tem relogio real:
// nanosleep retorna 0). Cada yield e uma troca de contexto; ~200k
// yields ~= alguns segundos (o X leva ~5 s p/ subir e compilar o
// keymap). Nao e preciso — so p/ sequenciar o desktop.
static void sleep_yield(long n) {
    for (long i = 0; i < n; i++) sys_yield();
}
static _Noreturn void sys_exit(int code) {
    syscall3(SYS_EXIT, code, 0, 0);
    __builtin_unreachable();
}

static size_t strlen_(const char *s) {
    size_t n = 0;
    while (s[n]) n++;
    return n;
}
static void print(const char *s) { sys_write(1, s, strlen_(s)); }
// Imprime um inteiro sem sinal em decimal (sem libc).
static void print_num(unsigned long v) {
    char b[24];
    int i = (int)sizeof(b);
    if (v == 0) b[--i] = '0';
    while (v) { b[--i] = (char)('0' + v % 10); v /= 10; }
    sys_write(1, b + i, sizeof(b) - i);
}
static int streq(const char *a, const char *b) {
    size_t i = 0;
    while (a[i] && b[i]) { if (a[i] != b[i]) return 0; i++; }
    return a[i] == b[i];
}
static int starts_with_word(const char *line, const char *word) {
    size_t i = 0;
    while (word[i]) { if (line[i] != word[i]) return 0; i++; }
    return line[i] == 0 || line[i] == ' ';
}

/* --- framebuffer --- */
static fb_info_t g_fb;
static int g_fb_ready;
static int g_fb_fd = -1;
static int is_dirty = 0;
static int g_cursor_x = 12;
static int g_cursor_y = 44;
/* VT (2026-12-05): enquanto o X e dono da tela, o console de fb fica
   SUSPENSO — igual ao fbcon suspenso no VT grafico do Linux. O shell
   (ring 3, pid 4) escrevia direto no /dev/fb0 por cima do X: o prompt
   "tipsh#" aparecia sobre o papel de parede e qualquer eco caia sobre
   o desktop. Com o flag ligado, nenhuma funcao de fb desenha nada;
   no ring 0 fica so o importante (kernel, drivers, syscalls). O flag
   e ligado no fim do `xstart` e desligado quando o shell acorda do
   estacionamento (o X morreu e liberou o grab do teclado). */
static int g_fb_suspended = 0;
/* Tecla que acordou o shell do estacionamento (primeiro char da
   proxima linha, p/ nao ser engolida). -1 = nenhuma. */
static int g_wake_c = -1;

/* --- TTY raw (eco ao digitar, 2026-12-05) ---
   O read(0) canonico do kernel nao ecoa o que e digitado: o usuario
   digitava e nada aparecia na tela ate o Enter (o shell so desenhava
   a linha completa depois do read voltar). Para ecoar ao digitar, o
   shell le byte a byte em modo raw (ICANON e ECHO limpos) e desenha
   cada caractere com fb_print_char. TCGETS/TCSETS via ioctl nativo
   (o kernel roteia os ioctls de TTY do fd 0..2 p/ o ioctl_tty). O
   modo e reafirmado a cada prompt: um filho (ex.: `busybox sh`)
   pode restaurar o modo canonico ao sair. */
#define TCGETS 0x5401
#define TCSETS 0x5402
#define LFLAG_ICANON 0x0002
#define LFLAG_ECHO 0x0008
static void tty_set_raw(void) {
    unsigned char t[60];
    if (sys_ioctl(0, TCGETS, t) != 0) return;
    uint32_t *lflag = (uint32_t *)(t + 12);
    *lflag &= ~(LFLAG_ICANON | LFLAG_ECHO);
    sys_ioctl(0, TCSETS, t);
}

static uint32_t *pixels(void) { return (uint32_t *)(uintptr_t)g_fb.addr; }

static void put_pixel(int x, int y, uint32_t c) {
    if (x < 0 || y < 0) return;
    if ((uint32_t)x >= g_fb.width || (uint32_t)y >= g_fb.height) return;
    pixels()[(size_t)y * (g_fb.pitch / 4) + (size_t)x] = c;
    is_dirty = 1;
}

static void fb_flush_if_dirty(void) {
    if (g_fb_suspended) return;
    if (!is_dirty || g_fb_fd < 0) return;
    sys_ioctl(g_fb_fd, FB_FLUSH, NULL);
    is_dirty = 0;
}

static void draw_char(int x, int y, char ch, uint32_t fg, uint32_t bg) {
    unsigned char u = (unsigned char)ch;
    if (u < 32 || u > 126) u = '?';
    const unsigned char *g = app_font8x8[u - 32];
    for (int r = 0; r < 8; r++)
        for (int bit = 0; bit < 8; bit++)
            // Fonte LSB-first (extraida do OvsbMk): bit 0 = coluna da
            // esquerda. Com (0x80 >> bit) os glifos saiam espelhados.
            put_pixel(x + bit, y + r, (g[r] & (1u << bit)) ? fg : bg);
}

static void fb_print(const char *s) {
    if (g_fb_suspended) return;
    if (!g_fb_ready) return;
    while (*s) {
        if (*s == '\n') { g_cursor_x = 12; g_cursor_y += 12; s++; continue; }
        if (*s == '\r') { s++; continue; }
        if (g_cursor_y < (int)g_fb.height - 12) {
            draw_char(g_cursor_x, g_cursor_y, *s, 0xFFFFFFFF, 0xFF202028);
            g_cursor_x += 8;
        }
        s++;
    }
}

/* Desenha um unico caractere na posicao do cursor (eco ao digitar). */
static void fb_print_char(char c) {
    if (g_fb_suspended) return;
    if (!g_fb_ready) return;
    if (g_cursor_y < (int)g_fb.height - 12) {
        draw_char(g_cursor_x, g_cursor_y, c, 0xFFFFFFFF, 0xFF202028);
        g_cursor_x += 8;
    }
}

/* Apaga o ultimo caractere (backspace): volta o cursor e pinta o
   bloco 8x8 com a cor de fundo. Nao apaga o prompt (x=12). */
static void fb_backspace(void) {
    if (g_fb_suspended) return;
    if (!g_fb_ready) return;
    if (g_cursor_x > 12) {
        g_cursor_x -= 8;
        draw_char(g_cursor_x, g_cursor_y, ' ', 0xFFFFFFFF, 0xFF202028);
    }
}

static void fb_clear(void) {
    if (!g_fb_ready) return;
    for (uint32_t y = 0; y < g_fb.height; y++)
        for (uint32_t x = 0; x < g_fb.width; x++)
            pixels()[(size_t)y * (g_fb.pitch / 4) + x] = 0xFF202028;
    is_dirty = 1;
    g_cursor_x = 12;
    g_cursor_y = 44;
}

static void run_command(char *line) {
    if (streq(line, "help")) {
        print("commands: help, version, fbtest, mem, mouse, hello, linux, x11, xfbdev, openbox, gb, drmtest, egltest, fork, busybox, exit\n");
        print("  mem — uso da arena anonima do kernel (brk/mmap)\n");
        print("  gb [rom] — emulador Game Boy (padrao: /share/roms/dmg-acid2.gb)\n");
        print("  busybox [applet args...] — roda o BusyBox (ex.: busybox sh, busybox ls /bin)\n");
        fb_print("commands: help, version, fbtest, mouse, hello, linux, x11, fork, busybox, exit\n");
    } else if (streq(line, "version")) {
        print("tipsh 0.1.0-tipos (ELF do initramfs) ~ kyun!\n");
        fb_print("tipsh 0.1.0-tipos (ELF do initramfs) ~ kyun!\n");
    } else if (streq(line, "fbtest")) {
        fb_clear();
        fb_print("tipsh - framebuffer OK ~\n");
        print("fbtest OK\n");
    } else if (streq(line, "mem")) {
        // Estado da arena anônima do kernel (brk/mmap): bump usado,
        // bytes em blocos vivos e entradas da tabela. Serve pra ver se
        // algo vazou (bump crescendo sem utilização correspondente).
        unsigned long info[3] = { 0, 0, 0 };
        long r = syscall3(SYS_MEMINFO, (long)info, 0, 0);
        if (r != 0) {
            print("meminfo falhou\n");
        } else {
            print("arena anonima: bump=");
            print_num(info[0]);
            print(" vivos=");
            print_num(info[1]);
            print(" blocos=");
            print_num(info[2]);
            print(" (de 2048)\n");
        }
    } else if (streq(line, "mouse")) {
        print("mouse: use o servidor X (x11) para ver o cursor; o kernel ja o move\n");
        fb_print("mouse: use o servidor X (x11)\n");
    } else if (streq(line, "sigtest")) {
        // Teste da entrega de sinais do kernel (SIGTRAP/SIGSEGV).
        char *argv[] = { "/bin/sigtest", NULL };
        long r = sys_execve("/bin/sigtest", argv);
        print("execve /bin/sigtest falhou\n");
        (void)r;
    } else if (starts_with_word(line, "jvm") || starts_with_word(line, "java")) {
        // Bring-up do HotSpot: libjvm linkado (entry _start -> TLS ->
        // JNI_CreateJavaVM). Ver userland-tipos/hotspot/PORT.md.
        // `jvm [Classe]` / `java [Classe]` roda Classe.main(String[]).
        char *argv[3];
        argv[0] = "/bin/jvm";
        argv[1] = NULL;
        argv[2] = NULL;
        char *p = line;
        while (*p && *p != ' ') p++;
        while (*p == ' ') p++;
        if (*p) argv[1] = p;
        long pid = sys_fork();
        if (pid == 0) {
            sys_execve("/bin/jvm", argv);
            print("execve /bin/jvm falhou\n");
            sys_exit(1);
        } else if (pid > 0) {
            int st = 0;
            sys_waitpid(pid, &st);
        } else {
            print("fork falhou\n");
        }
    } else if (streq(line, "futextest")) {
        // Teste da fila de espera do futex + timeout.
        char *argv[] = { "/bin/futextest", NULL };
        long r = sys_execve("/bin/futextest", argv);
        print("execve /bin/futextest falhou\n");
        (void)r;
    } else if (streq(line, "hello")) {
        char *argv[] = { "/bin/hello", NULL };
        long r = sys_execve("/bin/hello", argv);
        print("execve /bin/hello falhou\n");
        (void)r;
    } else if (streq(line, "linux")) {
        char *argv[] = { "/bin/linux-hello", NULL };
        long r = sys_execve("/bin/linux-hello", argv);
        print("execve /bin/linux-hello falhou\n");
        (void)r;
    } else if (streq(line, "tlstest")) {
        char *argv[] = { "/bin/linux-tls-test", NULL };
        long r = sys_execve("/bin/linux-tls-test", argv);
        print("execve /bin/linux-tls-test falhou\n");
        (void)r;
    } else if (streq(line, "drmtest")) {
        // Fase 7: teste do DRM minimo (/dev/dri/card0, virgl).
        char *argv[] = { "/bin/drm-test", NULL };
        long r = sys_execve("/bin/drm-test", argv);
        print("execve /bin/drm-test falhou\n");
        (void)r;
    } else if (streq(line, "egltest")) {
        // Fase 7: cliente EGL/GLES2 (Mesa virgl estatico).
        char *argv[] = { "/bin/egl-test", NULL };
        long r = sys_execve("/bin/egl-test", argv);
        print("execve /bin/egl-test falhou\n");
        (void)r;
    } else if (streq(line, "phdrtest")) {
        // Fase 7: diagnostico do dladdr/dl_iterate_phdr.
        char *argv[] = { "/bin/phdr-test", NULL };
        long r = sys_execve("/bin/phdr-test", argv);
        print("execve /bin/phdr-test falhou\n");
        (void)r;
    } else if (streq(line, "xinfo")) {
        // Diagnostico X11: arvore de janelas + WM check (precisa do
        // x_envp p/ DISPLAY=:0; o default_envp nao tem DISPLAY).
        char *argv[] = { "/bin/xinfo", NULL };
        long r = sys_execve_env("/bin/xinfo", argv, x_envp);
        print("execve /bin/xinfo falhou\n");
        (void)r;
    } else if (streq(line, "socktest")) {
        // Sonda crua do socket do X (sem libX11).
        char *argv[] = { "/bin/socktest", NULL };
        long r = sys_execve_env("/bin/socktest", argv, x_envp);
        print("execve /bin/socktest falhou\n");
        (void)r;
    } else if (streq(line, "ptytest")) {
        // Diagnostico do openpty() do st.
        char *argv[] = { "/bin/ptytest", NULL };
        long r = sys_execve("/bin/ptytest", argv);
        print("execve /bin/ptytest falhou\n");
        (void)r;
    } else if (streq(line, "ptyshell")) {
        // Diagnostico do "st sem shell": /bin/sh -i rodando num pty.
        char *argv[] = { "/bin/ptyshell", NULL };
        long r = sys_execve("/bin/ptyshell", argv);
        print("execve /bin/ptyshell falhou\n");
        (void)r;
    } else if (streq(line, "ptyio")) {
        // Teste do caminho de dados do pty (master->slave->cat->master).
        char *argv[] = { "/bin/ptyio", NULL };
        long r = sys_execve("/bin/ptyio", argv);
        print("execve /bin/ptyio falhou\n");
        (void)r;
    } else if (streq(line, "x11")) {
        char *argv[] = { "/bin/x11", NULL };
        long r = sys_execve("/bin/x11", argv);
        print("execve /bin/x11 falhou\n");
        (void)r;
    } else if (streq(line, "xfbdev")) {
        // Xfbdev REAL (xorg-server 1.19.6, musl estatico). Execve direto
        // (substitui o shell); o Xfbdev vira o servidor X na tela.
        // -retro mostra o padrao xadrez de fundo (prova visual).
        // -xkbdir aponta p/ os dados do xkeyboard-config no initramfs
        // (o default e o prefix de build, que nao existe no ORRA).
        // -fp aponta p/ as fontes misc PCF no initramfs: o font path
        // compilado no X tem ${prefix} literal (nao existe no ORRA) e
        // sem nenhuma fonte o libXfont da free() numa string estatica
        // ("bw") e aborta com a_crash (EXC vec=13 rip=0x6a7ac3).
        // Rebuild do libXfont2 SEM FreeType (--disable-freetype) +
        // relink do Xfbdev estatico -no-pie em 2026-12-04: o crash
        // MUDOU de endereco (rip=0x624c83) mas persiste — agora e no
        // Pclose() (os/utils.c:1633, free(cur)) com cur=0x641248
        // ("XineramaWindow", string estatica). O pidlist (BSS) esta
        // corrompido OU o fork/exec do xkbcomp (Popen) corrompe a
        // memoria compartilhada (sem CR3 por processo). -kb NAO e
        // opcao valida do Xfbdev (Fatal: Unrecognized option).
        // DEBUG: utils.c com fprintf [POPEN]/[PCLOSE] p/ ver o pidlist.
        char *argv[] = { "/bin/Xfbdev", "-retro", "-xkbdir", "/share/X11/xkb", "-fp", "/share/fonts/X11/misc", "-mouse", "evdev,,device=/dev/input/event1", "-keybd", "evdev,,device=/dev/input/event0", NULL };
        long r = sys_execve("/bin/Xfbdev", argv);
        print("execve /bin/Xfbdev falhou\n");
        (void)r;
    } else if (streq(line, "openbox")) {
        // Openbox REAL 3.6.1 (musl estatico). Execve direto (substitui
        // o shell) — precisa do Xfbdev ja rodando como servidor X.
        // HOJE NAO RODA: sem CR3 por processo, o execve do Openbox
        // sobrescreveria o codigo do Xfbdev (um unico pml4 global).
        // Quando o CR3 por processo existir, o fluxo sera: fork, filho
        // execve Xfbdev, pai execve openbox (cliente X em janela).
        char *argv[] = { "/bin/openbox", NULL };
        long r = sys_execve("/bin/openbox", argv);
        print("execve /bin/openbox falhou\n");
        (void)r;
    } else if (streq(line, "st")) {
        // st 0.9.2 (terminal X). Execve direto (substitui o shell) —
        // precisa do Xfbdev + Openbox ja rodando. BLOQUEADO: igual ao
        // Openbox (CR3 por processo) + falta pty (/dev/ptmx) no kernel.
        char *argv[] = { "/bin/st", NULL };
        long r = sys_execve("/bin/st", argv);
        print("execve /bin/st falhou\n");
        (void)r;
    } else if (streq(line, "xstart")) {
        // Desktop X11 completo: Xfbdev + fvwm + st. Usa uma
        // SESSAO intermediaria: o shell forka a sessao; a sessao forka
        // o X, o fvwm e o st (cada um execve) e SAI. X/fvwm/st
        // ficam orfaos (pai morto). Motivo: um pai user que sobrevive
        // enquanto o X forka o xkbcomp (3 niveis: shell->X->xkbcomp)
        // crasha o pai com EXC vec=6 rip=0x0 (bug do scheduler/
        // context-switch, em investigacao). Com a sessao morta, nao
        // ha pai user sobrevivendo ao fork do xkbcomp. Zumbis orfaos
        // nao sao reapados (debito conhecido).
        // WM e o fvwm 2.6.9 (2026-12-04): o openbox crasha com EXC
        // vec=14 rip=0x10048b31 cr2=0xffffffffffffff82 ao gerenciar a
        // janela do st (e a janela fica vazia apos o reparent); o
        // fvwm nao usa pango e desvia dessa suspeita. O openbox
        // continua no initramfs (/bin/openbox, comando `xob`).
        // Enderecos no espaco compartilhado (sem CR3): shell
        // 0x3000000, Xfbdev ET_EXEC 0x400000, fvwm 0x32000000, st
        // 0x20000000, xwallpaper 0x31A00000, FvwmIconMan 0x33000000,
        // FvwmPager 0x35000000. Sem colisao.
        print("iniciando o desktop fofinho (X + fvwm + st)... kyun~\n");
        fb_print("iniciando o desktop fofinho (X + fvwm + st)... kyun~\n");
        fb_flush_if_dirty();
        long spid = sys_fork();
        if (spid == 0) {
            long pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/Xfbdev", "-retro", "-xkbdir", "/share/X11/xkb", "-fp", "/share/fonts/X11/misc", "-mouse", "evdev,,device=/dev/input/event1", "-keybd", "evdev,,device=/dev/input/event0", NULL };
                sys_execve("/bin/Xfbdev", argv);
                sys_exit(1);
            }
            sleep_yield(5000);
            pid = sys_fork();
            if (pid == 0) {
                // -f aponta direto pra config do FHS do TipOS; o
                // FVWM_USERDIR fica em /tmp só pros arquivos de estado.
                char *argv[] = { "/bin/fvwm", "-f", "/home/user/.fvwm/config", NULL };
                sys_execve_env("/bin/fvwm", argv, wm_envp);
                sys_exit(1);
            }
            sleep_yield(2000);
            // Wallpaper: cliente X que instala o /share/wallpaper.png como
            // fundo da raiz (XSetWindowBackgroundPixmap). Sai sozinho
            // depois de instalar; o pixmap sobrevive no servidor.
            pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/xwallpaper", "/share/wallpaper.png", "fill", NULL };
                sys_execve_env("/bin/xwallpaper", argv, x_envp);
                sys_exit(1);
            }
            sleep_yield(1000);
            pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/xterm", NULL };
                sys_execve_env("/bin/xterm", argv, x_envp);
                sys_exit(1);
            }
            // Foco inicial: poe o ponteiro no centro da janela do st
            // e da o foco de teclado a ela (SloppyFocus: sem isso o
            // ponteiro nasce no centro da tela, fora da janela, e o
            // teclado vai p/ a raiz). O xfocus sai sozinho.
            sleep_yield(1500);
            pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/xfocus", NULL };
                sys_execve_env("/bin/xfocus", argv, x_envp);
                sys_exit(1);
            }
            // O xevtest de depuracao do pty saiu do boot (2026-12-12):
            // ele ocupava um processo e 45 s de janela só p/ diagnóstico,
            // e o binário saiu do initramfs pra enxugar. Se precisar de
            // novo, compile no OvsbOs e chame na mão.
            sys_exit(0); // sessao sai; X/fvwm/st ficam orfaos
        }
        int status = 0;
        sys_waitpid(spid, &status);
        print("desktop no ar (X + fvwm + st) ~ moe moe <3\n");
        // VT: o X passa a ser o dono da tela — suspende o console de
        // fb. O loop principal estaciona o shell (sem prompt, sem eco
        // no fb) ate uma tecla chegar, o que so acontece se o X morrer
        // e liberar o grab do teclado.
        g_fb_suspended = 1;
    } else if (streq(line, "xkey")) {
        // Diagnostico: X + xkeypty (cliente X minimo) + xfocus, sem st e
        // sem fvwm. Isola se um cliente X normal consegue transformar
        // KeyPress em escrita no master do pty.
        print("iniciando X + xkeypty... hihi~\n");
        long spid = sys_fork();
        if (spid == 0) {
            long pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/Xfbdev", "-retro", "-xkbdir", "/share/X11/xkb", "-fp", "/share/fonts/X11/misc", "-mouse", "evdev,,device=/dev/input/event1", "-keybd", "evdev,,device=/dev/input/event0", NULL };
                sys_execve("/bin/Xfbdev", argv);
                sys_exit(1);
            }
            sleep_yield(5000);
            pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/xkeypty", "45", NULL };
                sys_execve_env("/bin/xkeypty", argv, x_envp);
                sys_exit(1);
            }
            sleep_yield(1500);
            pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/xfocus", NULL };
                sys_execve_env("/bin/xfocus", argv, x_envp);
                sys_exit(1);
            }
            sys_exit(0);
        }
        int status = 0;
        sys_waitpid(spid, &status);
        print("X + xkeypty iniciados (orfaos)\n");
    } else if (streq(line, "xst")) {
        // Isolamento p/ debug do crash do heap do Xfbdev: X + st SEM
        // o openbox (sem a thread do pango/fontconfig). Se o crash
        // sumir, o culpado e o openbox/thread; se continuar, e o X
        // ou o kernel. Mesmo padrao de sessao orfa do xstart.
        print("iniciando X + st (sem openbox)... hihi~\n");
        long spid = sys_fork();
        if (spid == 0) {
            long pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/Xfbdev", "-retro", "-xkbdir", "/share/X11/xkb", "-fp", "/share/fonts/X11/misc", "-mouse", "evdev,,device=/dev/input/event1", "-keybd", "evdev,,device=/dev/input/event0", NULL };
                sys_execve("/bin/Xfbdev", argv);
                sys_exit(1);
            }
            sleep_yield(5000);
            pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/st", NULL };
                sys_execve_env("/bin/st", argv, x_envp);
                sys_exit(1);
            }
            // TEMP-DBG (xst-type): poe o ponteiro no centro da janela
            // do st e da o foco a ela (sem WM o foco e PointerRoot).
            // Remover depois.
            sleep_yield(1500);
            pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/xfocus", NULL };
                sys_execve_env("/bin/xfocus", argv, x_envp);
                sys_exit(1);
            }
            sys_exit(0);
        }
        int status = 0;
        sys_waitpid(spid, &status);
        print("X + st iniciados (sem openbox, orfaos)\n");
    } else if (streq(line, "xob")) {
        // Isolamento: X + openbox SEM o st. Se o X crashar sem o
        // st, o corruptor e o openbox sozinho; se nao crashar, o
        // crash precisa da interacao openbox + CreateWindow do st.
        print("iniciando X + openbox (sem st)... hihi~\n");
        long spid = sys_fork();
        if (spid == 0) {
            long pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/Xfbdev", "-retro", "-xkbdir", "/share/X11/xkb", "-fp", "/share/fonts/X11/misc", "-mouse", "evdev,,device=/dev/input/event1", "-keybd", "evdev,,device=/dev/input/event0", NULL };
                sys_execve("/bin/Xfbdev", argv);
                sys_exit(1);
            }
            sleep_yield(5000);
            pid = sys_fork();
            if (pid == 0) {
                char *argv[] = { "/bin/openbox", NULL };
                sys_execve_env("/bin/openbox", argv, x_envp);
                sys_exit(1);
            }
            sys_exit(0);
        }
        int status = 0;
        sys_waitpid(spid, &status);
        print("X + openbox iniciados (sem st, orfaos)\n");
    } else if (streq(line, "bgbusybox")) {
        // Teste de fork+execve com ELF Linux (BusyBox): filho execve
        // /bin/busybox echo, pai espera e continua. Se o pai crashar
        // aqui tambem, o problema e a interface Linux (syscall) + 
        // scheduler, nao especifico do Xfbdev.
        print("fork+execve busybox...\n");
        long pid = sys_fork();
        if (pid == 0) {
            char *argv[] = { "/bin/busybox", "echo", "busybox-filho-ok", NULL };
            sys_execve("/bin/busybox", argv);
            sys_exit(1);
        }
        int status = 0;
        sys_waitpid(pid, &status);
        print("pai sobreviveu ao fork+execve (busybox)\n");
    } else if (streq(line, "bghello")) {
        // Teste de fork+execve: filho execve /bin/hello, pai continua.
        // Isola se o crash do xstart e especifico do Xfbdev (ELF Linux
        // grande, muitas syscalls) ou geral do fork+execve no shell.
        print("fork+execve hello...\n");
        long pid = sys_fork();
        if (pid == 0) {
            char *argv[] = { "/bin/hello", NULL };
            sys_execve("/bin/hello", argv);
            sys_exit(1);
        }
        int status = 0;
        sys_waitpid(pid, &status);
        print("pai sobreviveu ao fork+execve\n");
    } else if (streq(line, "fork")) {
        long pid = sys_fork();
        if (pid < 0) {
            print("fork falhou\n");
        } else if (pid == 0) {
            print("filho do fork (pid novo) - saindo\n");
            sys_exit(42);
        } else {
            int status = 0;
            long wpid = sys_waitpid(pid, &status);
            print("pai: filho saiu, waitpid retornou\n");
            (void)wpid;
            (void)status;
        }
    } else if (starts_with_word(line, "dynhello")) {
        // dynhello: binario musl DINAMICO (PIE + ld-musl) — teste do
        // suporte a ET_DYN/linkagem dinamica no loader (Fase 6, Xorg).
        // fork + execve("/bin/dynhello"); o pai espera.
        long pid = sys_fork();
        if (pid == 0) {
            char *argv[2];
            argv[0] = "/bin/dynhello";
            argv[1] = 0;
            long r = sys_execve("/bin/dynhello", argv);
            (void)r;
            print("execve /bin/dynhello falhou\n");
            sys_exit(1);
        } else if (pid > 0) {
            int status = 0;
            sys_waitpid(pid, &status);
            print("dynhello saiu\n");
        } else {
            print("fork falhou\n");
        }
    } else if (starts_with_word(line, "busybox")) {
        // busybox [applet args...]: tokeniza por espacos (max 16 args),
        // fork + execve("/bin/busybox") no filho; o pai espera (o shell
        // sobrevive — diferente de `hello`/`linux`, que o substituem).
        char *argv[17];
        int argc = 0;
        char *p = line;
        while (*p && argc < 16) {
            while (*p == ' ') p++;
            if (!*p) break;
            argv[argc++] = p;
            while (*p && *p != ' ') p++;
            if (*p) { *p = 0; p++; }
        }
        argv[argc] = NULL;
        long pid = sys_fork();
        if (pid < 0) {
            print("fork falhou\n");
        } else if (pid == 0) {
            long r = sys_execve("/bin/busybox", argv);
            print("execve /bin/busybox falhou\n");
            (void)r;
            sys_exit(1);
        } else {
            int status = 0;
            sys_waitpid(pid, &status);
        }
    } else if (starts_with_word(line, "gb")) {
        // gb [rom]: emulador Game Boy (Peanut-GB, musl estatico) — teste
        // da compatibilidade Linux (§8). fork + execve("/bin/gb"); o pai
        // espera. Sem argumento roda /share/roms/dmg-acid2.gb (teste de PPU).
        // Setas = direcional, Z = A, X = B, Enter = Start, Shift = Select,
        // Esc = sair. Sem som (o ORRA nao tem audio ainda).
        char *argv[4];
        argv[0] = "/bin/gb";
        argv[1] = "/share/roms/dmg-acid2.gb";
        argv[2] = NULL;
        char *p = line + 2;
        while (*p == ' ') p++;
        if (*p) argv[1] = p;
        long pid = sys_fork();
        if (pid < 0) {
            print("fork falhou\n");
        } else if (pid == 0) {
            long r = sys_execve("/bin/gb", argv);
            print("execve /bin/gb falhou\n");
            (void)r;
            sys_exit(1);
        } else {
            int status = 0;
            sys_waitpid(pid, &status);
            print("gb saiu\n");
        }
    } else if (starts_with_word(line, "wallpaper")) {
        // wallpaper [png] [fit|fill|stretch]: decodifica o PNG (stb_image)
        // e desenha no /dev/fb0. Padrao: /wallpaper.png, modo fit.
        char *argv[4];
        argv[0] = "/bin/wallpaper";
        argv[1] = "/share/wallpaper.png";
        argv[2] = "fit";
        argv[3] = NULL;
        char *p = line + 9;
        while (*p == ' ') p++;
        if (*p) {
            argv[1] = p;
            while (*p && *p != ' ') p++;
            if (*p) { *p = 0; p++; while (*p == ' ') p++; if (*p) argv[2] = p; }
        }
        long pid = sys_fork();
        if (pid < 0) {
            print("fork falhou\n");
        } else if (pid == 0) {
            long r = sys_execve("/bin/wallpaper", argv);
            print("execve /bin/wallpaper falhou\n");
            (void)r;
            sys_exit(1);
        } else {
            int status = 0;
            sys_waitpid(pid, &status);
        }
    } else if (streq(line, "exit")) {
        print("bye\n");
        fb_print("bye\n");
        fb_flush_if_dirty();
        sys_exit(0);
    } else if (starts_with_word(line, "echo")) {
        // eco simples, usado pelo /etc/init (o script de boot).
        const char *msg = line + 4;
        while (*msg == ' ') msg++;
        print(msg);
        print("\n");
        fb_print(msg);
        fb_print("\n");
    } else if (line[0] == 0) {
    } else {
        print("unknown command (try help)\n");
        fb_print("unknown command (try help)\n");
    }
    fb_flush_if_dirty();
}

/* --- /etc/init: script de boot (2026-12-12) ---
   O kernel Rust so spawna o /bin/tipsh; quem orquestra a inicializacao
   e este script, igual ao desenho antigo do TipOS (shell_init lia o
   boot.conf). Formato simples, uma linha por comando:

     # comentario
     @delay N        espera aproximada de N ms (cedendo a CPU)
     cmd arg ... &   roda em background (fork + run_command)
     cmd arg ...     roda sincrono (run_command)

   Sem /etc/init o shell so fica no prompt. Assim da pra mudar a
   sequencia de boot (ou tirar o desktop) sem recompilar nada, hihi~ */
/* ~/.tipshrc: definicoes globais do tipsh. NADA vai embutido no build:
   o SO (este shell) cria o arquivo no primeiro boot e o le como script,
   igual ao /etc/init. A home e' gravavel via overlay do kernel. */
static const char TIPSH_RC_DEFAULT[] =
    "# ~/.tipshrc ~ definicoes globais do tipsh (criado no primeiro boot)\n"
    "# Uma linha por comando, igual ao /etc/init: cmd arg ... [&]\n"
    "# Exemplos:\n"
    "#   @delay 100\n"
    "#   jvm java/lang/Hello\n"
    "echo ~/.tipshrc carregado ~ definicoes globais aqui, kyun~\n";

static void run_script(const char *path, int create_default) {
    char buf[1024];
    long fd = sys_open(path);
    if (fd < 0 && create_default) {
        // O_CREAT|O_WRONLY = 0x41: cria o default na home (tmpfs overlay)
        fd = sys_open_flags(path, 0x41, 0644);
        if (fd >= 0) {
            long len = 0;
            while (TIPSH_RC_DEFAULT[len]) len++;
            sys_write(fd, TIPSH_RC_DEFAULT, (size_t)len);
            sys_close(fd);
            fd = sys_open(path);
        }
    }
    if (fd < 0) {
        if (!create_default) {
            print("sem /etc/init ~ seguindo pro prompt, baka~ >_<\n");
        }
        return;
    }
    long n = 0;
    long r;
    while (n < (long)sizeof(buf) - 1 &&
           (r = sys_read(fd, buf + n, sizeof(buf) - 1 - n)) > 0) {
        n += r;
    }
    sys_close(fd);
    buf[n] = 0;

    long i = 0;
    while (i < n) {
        char line[128];
        int len = 0;
        while (i < n && buf[i] != '\n' && len < (int)sizeof(line) - 1) {
            line[len++] = buf[i++];
        }
        while (i < n && buf[i] != '\n') i++; // descarta o resto de linha longa
        if (i < n) i++;                     // pula o '\n'
        line[len] = 0;

        // trim (espacos, tabs e \r)
        int s = 0;
        while (line[s] == ' ' || line[s] == '\t') s++;
        int e = len;
        while (e > s && (line[e - 1] == ' ' || line[e - 1] == '\t' ||
                         line[e - 1] == '\r')) {
            e--;
        }
        line[e] = 0;
        if (line[s] == 0 || line[s] == '#') continue;

        if (starts_with_word(line + s, "@delay")) {
            char *p = line + s + 6;
            while (*p == ' ') p++;
            long ms = 0;
            while (*p >= '0' && *p <= '9') ms = ms * 10 + (*p++ - '0');
            sleep_yield(ms);
            continue;
        }

        int bg = (e > s && line[e - 1] == '&');
        if (bg) {
            line[--e] = 0;
            while (e > s && (line[e - 1] == ' ' || line[e - 1] == '\t')) {
                line[--e] = 0;
            }
        }
        if (line[s] == 0) continue;

        if (bg) {
            long pid = sys_fork();
            if (pid == 0) {
                run_command(line + s);
                sys_exit(0);
            }
        } else {
            run_command(line + s);
        }
    }
}

__attribute__((used)) void _start(void) {
    char line[128];
    long fb_fd = sys_open("/dev/fb0");
    if (fb_fd >= 0) {
        g_fb_fd = (int)fb_fd;
        if (sys_ioctl(g_fb_fd, FB_INFO, &g_fb) == 0 && g_fb.addr != 0) {
            long m = sys_mmap(NULL, g_fb.size, PROT_READ | PROT_WRITE,
                              MAP_SHARED, g_fb_fd, 0);
            if (m != 0) {
                g_fb.addr = (uint64_t)m;
                g_fb_ready = 1;
            }
        }
    }
    if (!g_fb_ready) {
        g_fb.width = FB_WIDTH;
        g_fb.height = FB_HEIGHT;
        g_fb.pitch = FB_WIDTH * 4;
    }
    print("tipsh ~ TipOS shell (kernel Rust OvsbK) <3\n");
    fb_print("tipsh ~ TipOS shell (kernel Rust OvsbK) <3\n");
    fb_flush_if_dirty();
    // Boot da userland pelo /etc/init (2026-12-12): a sequencia nao
    // fica mais cravada no shell (era um xstart fixo). O script decide
    // o que subir e em que ordem; o shell continua no loop depois (o
    // teclado volta p/ ele se o X morrer e liberar o grab).
    run_script("/home/user/.tipshrc", 1); // definicoes globais (cria no 1o boot)
    run_script("/etc/init", 0);
    while (1) {
        // Estacionamento VT (ver g_fb_suspended): com o desktop no ar
        // o shell nao imprime prompt nem ecoa nada no fb. Bloqueia no
        // read(0) — enquanto o X segura o grab (EVIOCGRAB) o read nao
        // retorna; se o X morrer e liberar o grab, a primeira tecla
        // acorda o shell, que devolve o console de fb (limpa a tela)
        // e volta ao loop de prompt. Em modo raw p/ acordar com
        // qualquer tecla, nao so no Enter (o canonico so volta a
        // linha completa).
        if (g_fb_suspended) {
            tty_set_raw();
            char c = 0;
            for (;;) {
                long r = sys_read(0, &c, 1);
                if (r > 0) {
                    if (c >= 0x20 && c < 0x7F) g_wake_c = (unsigned char)c;
                    break;
                }
                if (r < 0) break; // erro de leitura: volta ao prompt
            }
            g_fb_suspended = 0;
            fb_clear();
            print("console de volta (o X saiu), baka~ >_<\n");
        }
        tty_set_raw(); // garante modo raw a cada prompt (um filho
                       // pode ter restaurado o modo canonico)
        print("tipsh# ");
        fb_print("tipsh# ");
        fb_flush_if_dirty();
        // Le byte a byte em modo raw, ecoando cada caractere no fb
        // ao digitar (antes o read canonico so devolvia a linha
        // completa no Enter e nada aparecia enquanto se digitava).
        // O Enter sempre desce de linha — ate com a linha vazia
        // (antes o prompt se repetia na mesma linha: "tipsh# tipsh#
        // tipsh# ..." — bug 2026-12-05).
        int n = 0;
        while (1) {
            char c = 0;
            long r;
            // Tecla que acordou o shell do estacionamento vira o
            // primeiro char da linha (nao e engolida).
            if (g_wake_c >= 0) { c = (char)g_wake_c; g_wake_c = -1; r = 1; }
            else r = sys_read(0, &c, 1);
            if (r < 0) {
                print("read error\n");
                fb_flush_if_dirty();
                sys_exit(1);
            }
            if (r == 0) continue;
            if (c == '\n' || c == '\r') {
                fb_print("\n");
                fb_flush_if_dirty();
                break;
            }
            if (c == 0x03) { // Ctrl-C: cancela a linha
                fb_print("^C\n");
                print("^C");
                fb_flush_if_dirty();
                n = 0;
                break;
            }
            if (c == 0x08 || c == 0x7F) { // backspace
                if (n > 0) {
                    n--;
                    fb_backspace();
                    fb_flush_if_dirty();
                }
                continue;
            }
            if (c >= 0x20 && c < 0x7F && n < 127) {
                line[n++] = c;
                fb_print_char(c);
                fb_flush_if_dirty();
            }
            // resto: ignora (setas nao geram char cozido)
        }
        line[n] = 0;
        if (n > 0) print(line);
        print("\n");
        run_command(line);
        sys_yield();
    }
}

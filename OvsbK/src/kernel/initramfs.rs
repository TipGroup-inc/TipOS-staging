// OvsbOS ORRA - Initramfs embutido (Fase 5).
//
// Os ELFs do userland sao compilados fora do kernel (userland/Makefile)
// e embutidos no binario do kernel via `include_bytes!`. O carregador
// ELF (compat/linux/elf.rs) e o VFS minimo (openat/read/fstat da
// camada Linux) leem daqui. Sem disco real ainda (FAT32/ext2 e debito
// futuro — ver Reboot.md §8.2); o initramfs e o disco do ORRA por ora.
//
// **Caminho do Codigo:** `src/kernel/initramfs.rs`
// **Depende de:** `userland/build/*.elf` (gerados antes do kernel —
//   ver o Makefile da raiz, alvo `userland`), `userland/hello.txt`,
//   `userland/build/busybox` (baixado — ver docs/userland/busybox.md)
// **E dependencia de:** [../compat/linux/elf.rs](../compat/linux/elf.rs.md),
//   [../compat/linux/syscalls.rs](../compat/linux/syscalls.rs.md) (VFS),
//   [syscall.rs](syscall.rs.md) (open de arquivos)

/// Um arquivo do initramfs: caminho + conteudo.
pub struct InitFile {
    pub path: &'static str,
    pub data: &'static [u8],
}

pub static FILES: &[InitFile] = &[
    InitFile {
        // moe moe kyun <3 ~ no TipOS o shell chama tipsh (só o nome muda,
        // por dentro continua o shell do OvsbOs, baka~). O binário vem do
        // overlay ../userland-tipos/build/tipsh.elf; se ele não existir,
        // o build.rs cai no shell.elf do OvsbOs.
        path: "/bin/tipsh",
        data: include_bytes!(env!("TIPOS_SHELL_DATA")),
    },
    InitFile {
        // Toca Desktop: ambiente grafico nativo do TipOS (WM + painel +
        // menu + notificacoes), ET_EXEC em 0x28000000. Sobe com
        // `tocastart` no tipsh. Fonte: toca-desktop (`make tipos`).
        path: "/bin/toca",
        data: include_bytes!(env!("TIPOS_TOCA")),
    },
    InitFile {
        // `toca-notifica "Titulo" "Texto"` (ET_EXEC 0x2A000000).
        path: "/bin/toca-notifica",
        data: include_bytes!(env!("TIPOS_TOCA_NOTIFICA")),
    },
    InitFile {
        // Sonda do Toca (ET_EXEC 0x2B000000): imprime "SONDA ..." no serial.
        path: "/bin/toca-sonda",
        data: include_bytes!(env!("TIPOS_TOCA_SONDA")),
    },
    InitFile {
        path: "/bin/hello",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/hello.elf")),
    },
    InitFile {
        path: "/bin/linux-hello",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/linux-hello.elf")),
    },
    InitFile {
        path: "/bin/linux-tls-test",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/linux-tls-test.elf")),
    },
    InitFile {
        path: "/bin/epoll-test",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/epoll-test.elf")),
    },
    InitFile {
        path: "/bin/drm-test",
        // Fase 7: teste do DRM minimo (/dev/dri/card0, virgl).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/drm-test.elf")),
    },
    InitFile {
        path: "/bin/phdr-test",
        // Fase 7: diagnostico do dladdr/dl_iterate_phdr (o Mesa usa
        // build_id_find_nhdr_for_addr no virgl_disk_cache_create).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/phdr-test")),
    },
    InitFile {
        path: "/bin/socktest",
        // Sonda crua do socket do X (sem libX11).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/socktest")),
    },
    InitFile {
        path: "/bin/ptytest",
        // Diagnostico do openpty() do st (o st morre com ENOTTY).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/ptytest")),
    },
    InitFile {
        path: "/etc/passwd",
        // Minimo p/ getpwuid(0): o st (execsh) e o ash chamam
        // getpwuid(getuid()) e morrem sem ele ("getpwuid: No such
        // file or directory"). O home do root e /home/user: /root nao
        // existe no initramfs e o `cd` sem argumento (que usa pw_dir)
        // falhava, baka~ >_<
        data: b"root:x:0:0:root:/home/user:/bin/sh\nuser:x:1000:1000:user:/home/user:/bin/sh\n",
    },
    InitFile {
        // Base de locales do X (ver build.rs): alias do C.UTF-8, mapa
        // locale -> XLC_LOCALE e o XLC_LOCALE do en_US.UTF-8.
        path: "/share/X11/locale/locale.alias",
        data: include_bytes!(env!("TIPOS_XLOCALE_ALIAS")),
    },
    InitFile {
        path: "/share/X11/locale/locale.dir",
        data: include_bytes!(env!("TIPOS_XLOCALE_DIR")),
    },
    InitFile {
        path: "/share/X11/locale/en_US.UTF-8/XLC_LOCALE",
        data: include_bytes!(env!("TIPOS_XLC_LOCALE")),
    },
    InitFile {
        // Fontconfig mínimo do TipOS: sem /usr, as fontes ficam em
        // /share/fonts e o cache vai pro /tmp (gravável), baka~ >_<
        // O shell exporta FONTCONFIG_FILE apontando pra cá.
        path: "/etc/fonts/fonts.conf",
        data: b"<fontconfig>\n  <dir>/share/fonts</dir>\n  <cachedir>/tmp/fontconfig</cachedir>\n</fontconfig>\n",
    },
    InitFile {
        // Script de boot da userland: o tipsh lê e executa no _start
        // (a sequência do desktop não fica mais cravada no shell).
        // Fonte: userland-tipos/etc-init (overlay do TipOS).
        path: "/etc/init",
        data: include_bytes!(env!("TIPOS_INIT")),
    },
    InitFile {
        // Teste da entrega de sinais do kernel (SIGTRAP/SIGSEGV com
        // handler no user). Fonte: userland-tipos/tests/sigtest.c.
        path: "/bin/sigtest",
        data: include_bytes!(env!("TIPOS_SIGTEST")),
    },
    InitFile {
        // Teste da fila de espera do futex + timeout. Fonte:
        // userland-tipos/tests/futextest.c.
        path: "/bin/futextest",
        data: include_bytes!(env!("TIPOS_FUTEXTEST")),
    },
    InitFile {
        // HotSpot linkado pro TipOS (stripped) - bring-up do JVM.
        // Fonte: userland-tipos/hotspot (make -f ... link).
        path: "/bin/jvm",
        data: include_bytes!(env!("TIPOS_JVM")),
    },
    InitFile {
        // xterm real (Thomas Dickey), estatico musl + X toolkit.
        path: "/bin/xterm",
        data: include_bytes!(env!("TIPOS_XTERM")),
    },
    InitFile {
        // nano 9.3 (GNU), musl estatico + ncurses do sysroot, base
        // 0x22000000 (livre: st foi removido, jvm fica em 0x26000000).
        // Editor amigavel; /bin/vi continua sendo o applet do busybox.
        path: "/bin/nano",
        data: include_bytes!(env!("TIPOS_NANO")),
    },
    InitFile {
        // Diagnostico do "st sem shell": /bin/sh -i num pty, dump no serial.
        path: "/bin/ptyshell",
        data: include_bytes!(env!("TIPOS_PTYSHELL")),
    },
    // Marcadores das bibliotecas "embutidas" no libjvm: o HotSpot procura
    // o arquivo no disco antes de chamar dll_load (os::stat). Como o
    // java.base está linkado dentro do libjvm, basta existir o nome -
    // o dll_load do os_tipos devolve o handle simbólico.
    InitFile {
        // Module image (jimage do java.base), gerado por
        // userland-tipos/hotspot/scripts/make-jimage.py.
        path: "/lib/modules",
        data: include_bytes!(env!("TIPOS_MODULES")),
    },
    InitFile { path: "/libjimage.so", data: b"" },
    InitFile { path: "/libzip.so", data: b"" },
    InitFile { path: "/libjava.so", data: b"" },
    InitFile {
        path: "/bin/x11",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/x11.elf")),
    },
    InitFile {
        path: "/bin/Xfbdev",
        // Xfbdev REAL (xorg-server 1.19.6, KDrive, musl estatico, static-pie).
        // Caminho limpo (decisao 2026-12-03 21:11, versao corrigida p/ 1.19.6
        // em 2026-12-04 — o 1.20.x nao tem Xfbdev). Compilado fora com o
        // toolchain musl; ver xorg-build/ e docs/desktop-x11-openbox.md.
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/Xfbdev")),
    },
    InitFile {
        path: "/bin/xkbcomp",
        // xkbcomp 1.4.7 (musl estatico, ET_EXEC, -no-pie), compilado fora
        // em 2026-12-04: o Xfbdev chama `xkbcomp` via popen p/ compilar o
        // keymap (ddxLoad.c); sem ele o servidor morria com "Failed to
        // compile keymap" (Fatal server error). Libs: libxkbfile+libX11
        // estaticas do sysroot (xorg-build/sysroot). Fonte:
        // xorg-build/xkbcomp-1.4.7/.
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/xkbcomp")),
    },
    // Fontes misc PCF (font-misc-misc 1.1.3-r1 + font-cursor-misc
    // 1.0.4-r1, Alpine v3.20) em /share/fonts/X11/misc/: o Xfbdev
    // precisa delas p/ iniciar — sem nenhuma fonte ele cai no caminho
    // de fallback do libXfont que da free() numa string estatica
    // ("bw", 0x6d45c4) e aborta com a_crash (EXC vec=13 rip=0x6a7ac3).
    // fonts.dir gerado com mkfontdir; fonts.alias mapeia "fixed" p/
    // o 6x13. O font path compilado no X tem ${prefix} literal, entao
    // o shell passa -fp /share/fonts/X11/misc ao Xfbdev.
    InitFile {
        path: "/share/fonts/X11/misc/10x20.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/10x20.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/5x7.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/5x7.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/5x8.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/5x8.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/6x10.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/6x10.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/6x12.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/6x12.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/6x13.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/6x13.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/6x13B.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/6x13B.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/6x13O.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/6x13O.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/7x13.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/7x13.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/7x13B.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/7x13B.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/8x13.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/8x13.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/9x15.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/9x15.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/9x15B.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/9x15B.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/cursor.pcf.gz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/cursor.pcf.gz")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/fonts.dir",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/fonts.dir")),
    },
    InitFile {
        path: "/share/fonts/X11/misc/fonts.alias",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/misc/fonts.alias")),
    },
    // Fontes TrueType DejaVu (do host, /share/fonts/truetype/dejavu/)
    // em /share/fonts/truetype/: o fontconfig do fvwm (Xft) procura
    // fontes em /share/fonts; sem TTF, o `DefaultFont
    // "xft:DejaVu Sans:..."` da config do fvwm nao casava com nada e a
    // barra de titulo ficava sem texto. "DejaVu Sans" e a familia real
    // do arquivo (o alias "Sans" precisaria do /etc/fonts/conf.d, que
    // nao existe no initramfs). Fonte: userland/fonts/truetype/.
    InitFile {
        path: "/share/fonts/truetype/DejaVuSans.ttf",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/truetype/DejaVuSans.ttf")),
    },
    InitFile {
        path: "/share/fonts/truetype/DejaVuSans-Bold.ttf",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/fonts/truetype/DejaVuSans-Bold.ttf")),
    },
    InitFile {
        path: "/bin/fvwm",
        // fvwm REAL 2.6.9 (musl estatico, ET_EXEC, -no-pie, stripped,
        // 3,3 MB, base 0x32000000), compilado fora em 2026-12-04 com
        // a pilha do sysroot (libX11/libXft/freetype/fontconfig +
        // libXt/libSM/libICE, compilados p/ o sysroot p/ o fvwm).
        // WM alternativo ao Openbox: nao usa pango (usa Xft/freetype),
        // entao desvia da thread do pango/fontconfig do openbox,
        // suspeita de corromper o heap do X no espaco compartilhado.
        // Fonte: xorg-build/src/fvwm-2.6.9/ (autotools, --disable-nls
        // --disable-sm --disable-rsvg --disable-bidi --disable-perllib
        // --without-readline; modulos FvwmIconMan/FvwmButtons/FvwmPager
        // compilados em 2026-12-04, estaticos ET_EXEC, bases
        // 0x33000000/0x34000000/0x35000000 — ver abaixo).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/fvwm")),
    },
    InitFile {
        path: "/share/fvwm/modules/FvwmIconMan",
        // Modulo da barra de tarefas (musl estatico, ET_EXEC, -no-pie,
        // stripped, base 0x33000000). Procurado no ModulePath padrao
        // do build (/share/fvwm/modules).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/FvwmIconMan")),
    },
    InitFile {
        path: "/share/fvwm/modules/FvwmButtons",
        // Modulo de paineis de botoes (musl estatico, ET_EXEC, -no-pie,
        // stripped, base 0x34000000). Compilado; sem painel na config
        // por enquanto (a barra usa o FvwmIconMan).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/FvwmButtons")),
    },
    InitFile {
        path: "/share/fvwm/modules/FvwmPager",
        // Modulo do pager (musl estatico, ET_EXEC, -no-pie, stripped,
        // base 0x35000000). Visao do desktop no canto superior direito.
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/FvwmPager")),
    },
    InitFile {
        // fonte de exemplo; o Hello.class compilado vive no /lib/modules
        path: "/home/user/Hello.java",
        data: include_bytes!(env!("TIPOS_HELLO")),
    },
    InitFile {
        // FHS do TipOS: a config do fvwm mora no ~/.fvwm do usuário,
        // não em /usr/share/fvwm. O shell sobe o fvwm com
        // FVWM_USERDIR=/home/user/.fvwm, então ele lê daqui, hihi~ <3
        path: "/home/user/.fvwm/config",
        // Config do fvwm (adaptada do fvwm3, com barra de tarefas
        // FvwmIconMan + pager FvwmPager; DesktopSize 1x1, EdgeScroll 0).
        // Cores: paleta NsCDE PastelPinkSelection da Haruna.
        // Fonte: userland-tipos/fvwm-config.txt (overlay do TipOS).
        data: include_bytes!(env!("TIPOS_FVWM_CONFIG")),
    },
    InitFile {
        path: "/share/fvwm/ConfigFvwmDefaults",
        // Defaults do fvwm (estilos, cores, botoes da barra de titulo):
        // o fvwm le este arquivo ao iniciar e sem ele os estilos
        // padrao nao carregam. Fonte: userland/xorg-data/fvwm-2.6.9/ (vendorizado de xorg-build/).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xorg-data/fvwm-2.6.9/ConfigFvwmDefaults")),
    },
    InitFile {
        path: "/share/themes/Clearlooks/openbox-3/themerc",
        // Tema do Openbox: sem ele o openbox morre em "Unable to load
        // a theme" (RrThemeNew retorna NULL e ele sai com code 1 —
        // 2026-12-04). Procurado em $XDG_DATA_DIRS/themes (default
        // /share). Fonte: userland/xorg-data/openbox-3.6.1/ (vendorizado de xorg-build/).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xorg-data/openbox-3.6.1/Clearlooks/openbox-3/themerc")),
    },
    InitFile {
        path: "/etc/xdg/openbox/rc.xml",
        // Config do Openbox (default de fabrica): sem ele usa "simple
        // defaults" (funciona, mas sem tema/rc explicito). Procurado
        // em $XDG_CONFIG_DIRS/openbox/rc.xml (default /etc/xdg).
        // Fonte: userland/xorg-data/openbox-3.6.1/rc.xml (vendorizado de xorg-build/).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xorg-data/openbox-3.6.1/rc.xml")),
    },
    InitFile {
        path: "/bin/hello-pie",
        // TEMP (2026-12-04): teste de ET_DYN static-PIE (sem ld-musl).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/hello-pie")),
    },
    InitFile {
        path: "/bin/poptest",
        // TEMP (2026-12-04): teste de popen() p/ diagnosticar o xkbcomp
        // do Xfbdev. Remover quando o X estiver estavel.
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/poptest")),
    },
    InitFile {
        path: "/bin/pipetest",
        // TEMP (2026-12-04): diagnostico minimo do pipe (popen manual:
        // modo direto e modo exec). Remover quando o X estiver estavel.
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/pipetest")),
    },
    InitFile {
        path: "/bin/wm",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/wm.elf")),
    },
    InitFile {
        path: "/bin/term",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/term.elf")),
    },
    InitFile {
        path: "/bin/busybox",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/busybox")),
    },
    InitFile {
        path: "/bin/dynhello",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/dynhello")),
    },
    InitFile {
        path: "/bin/gb",
        // Emulador Game Boy (Peanut-GB, musl estatico, ET_EXEC) — teste
        // da compatibilidade Linux (§8): ELF, ROM, /dev/fb0, input.
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/gb")),
    },
    InitFile {
        path: "/bin/wallpaper",
        // Wallpaper PNG (stb_image, musl estatico, ET_EXEC).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/wallpaper")),
    },
    InitFile {
        path: "/bin/xwallpaper",
        // Wallpaper PNG como fundo da raiz do X (cliente X, libX11).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/xwallpaper")),
    },
    InitFile {
        path: "/bin/xfocus",
        // Foco inicial do desktop (warp do ponteiro + XSetInputFocus).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/xfocus")),
    },
    InitFile {
        path: "/bin/ptyio",
        // Teste do caminho de dados do pty (master->slave->cat).
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/ptyio")),
    },
    InitFile {
        path: "/share/wallpaper.png",
        // Fundo da raiz do X: logo do TipOS (assets/tipos-wallpaper.png).
        data: include_bytes!(env!("TIPOS_WALLPAPER")),
    },
    InitFile {
        path: "/share/roms/dmg-acid2.gb",
        // Teste de PPU (MIT, Matt Currie): desenha um rosto, sem input.
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/dmg-acid2.gb")),
    },
    InitFile {
        path: "/lib/ld-musl-x86_64.so.1",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/ld-musl-x86_64.so.1")),
    },
    InitFile {
        path: "/lib/libc.musl-x86_64.so.1",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/build/libc.musl-x86_64.so.1")),
    },
    InitFile {
        path: "/hello.txt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/hello.txt")),
    },
    // XKB (xkeyboard-config 2.41): dados de keymap p/ o Xfbdev.
    InitFile {
        path: "/share/X11/xkb/compat/README",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/README")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/accessx",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/accessx")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/basic",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/basic")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/caps",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/caps")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/complete",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/complete")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/iso9995",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/iso9995")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/japan",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/japan")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/ledcaps",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/ledcaps")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/ledcompose",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/ledcompose")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/lednum",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/lednum")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/ledscroll",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/ledscroll")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/level5",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/level5")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/misc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/misc")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/mousekeys",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/mousekeys")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/olpc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/olpc")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/pc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/pc")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/pc98",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/pc98")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/xfree86",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/xfree86")),
    },
    InitFile {
        path: "/share/X11/xkb/compat/xtest",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compat/xtest")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/README",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/README")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/amiga",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/amiga")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/ataritt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/ataritt")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/chicony",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/chicony")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/dell",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/dell")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/everex",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/everex")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/fujitsu",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/fujitsu")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/hhk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/hhk")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/hp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/hp")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/keytronic",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/keytronic")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/kinesis",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/kinesis")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/macintosh",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/macintosh")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/microsoft",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/microsoft")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/nec",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/nec")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/nokia",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/nokia")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/northgate",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/northgate")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/pc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/pc")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/sanwa",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/sanwa")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/sony",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/sony")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/steelseries",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/steelseries")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/sun",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/sun")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/teck",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/teck")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/thinkpad",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/thinkpad")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/typematrix",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/typematrix")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/winbook",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/winbook")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/digital_vndr/lk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/digital_vndr/lk")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/digital_vndr/pc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/digital_vndr/pc")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/digital_vndr/unix",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/digital_vndr/unix")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/sgi_vndr/O2",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/sgi_vndr/O2")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/sgi_vndr/indigo",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/sgi_vndr/indigo")),
    },
    InitFile {
        path: "/share/X11/xkb/geometry/sgi_vndr/indy",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/geometry/sgi_vndr/indy")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/README",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/README")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/aliases",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/aliases")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/amiga",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/amiga")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/ataritt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/ataritt")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/empty",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/empty")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/evdev",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/evdev")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/fujitsu",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/fujitsu")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/hp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/hp")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/ibm",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/ibm")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/jolla",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/jolla")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/macintosh",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/macintosh")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/olpc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/olpc")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/sony",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/sony")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/sun",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/sun")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/xfree86",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/xfree86")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/xfree98",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/xfree98")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/digital_vndr/lk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/digital_vndr/lk")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/digital_vndr/pc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/digital_vndr/pc")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/sgi_vndr/indigo",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/sgi_vndr/indigo")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/sgi_vndr/indy",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/sgi_vndr/indy")),
    },
    InitFile {
        path: "/share/X11/xkb/keycodes/sgi_vndr/iris",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/keycodes/sgi_vndr/iris")),
    },
    // XKB pre-compilado (2026-12-04): o Xfbdev chama `xkbcomp` p/ compilar
    // o keymap, mas nao ha xkbcomp no initramfs; o servidor primeiro tenta
    // abrir `<xkbdir>/compiled/server-0.xkm` (ddxLoad.c, LoadXKM) e so
    // chama o xkbcomp se nao achar. Gerado no host com:
    //   xkbcomp -I userland/xkb -xkm userland/xkb/compiled/server-0.xkb \
    //           userland/xkb/compiled/server-0.xkm
    // Fonte: evdev+pc105+us (ver server-0.xkb ao lado).
    InitFile {
        path: "/share/X11/xkb/compiled/server-0.xkm",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/compiled/server-0.xkm")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/README",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/README")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/base",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/base")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/base.extras.xml",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/base.extras.xml")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/base.lst",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/base.lst")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/base.xml",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/base.xml")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/evdev",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/evdev")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/evdev.extras.xml",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/evdev.extras.xml")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/evdev.lst",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/evdev.lst")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/evdev.xml",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/evdev.xml")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/xfree98",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/xfree98")),
    },
    InitFile {
        path: "/share/X11/xkb/rules/xkb.dtd",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/rules/xkb.dtd")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/af",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/af")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/al",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/al")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/altwin",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/altwin")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/am",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/am")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ancient",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ancient")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/apl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/apl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ara",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ara")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/at",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/at")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/au",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/au")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/az",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/az")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ba",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ba")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/bd",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/bd")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/be",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/be")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/bg",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/bg")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/bqn",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/bqn")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/br",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/br")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/brai",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/brai")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/bt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/bt")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/bw",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/bw")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/by",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/by")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ca",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ca")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/capslock",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/capslock")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/cd",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/cd")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ch",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ch")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/cm",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/cm")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/cn",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/cn")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/compose",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/compose")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ctrl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ctrl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/cz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/cz")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/de",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/de")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/dk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/dk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/dz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/dz")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ee",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ee")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/eg",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/eg")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/empty",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/empty")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/epo",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/epo")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/es",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/es")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/et",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/et")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/eu",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/eu")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/eurosign",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/eurosign")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/fi",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/fi")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/fo",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/fo")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/fr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/fr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/gb",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/gb")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ge",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ge")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/gh",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/gh")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/gn",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/gn")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/gr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/gr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/group",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/group")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/hr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/hr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/hu",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/hu")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/id",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/id")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ie",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ie")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/il",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/il")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/in",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/in")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/inet",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/inet")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/iq",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/iq")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ir",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ir")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/is",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/is")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/it",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/it")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/jp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/jp")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ke",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ke")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/keypad",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/keypad")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/kg",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/kg")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/kh",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/kh")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/kpdl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/kpdl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/kr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/kr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/kz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/kz")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/la",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/la")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/latam",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/latam")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/latin",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/latin")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/level2",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/level2")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/level3",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/level3")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/level5",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/level5")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/lk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/lk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/lt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/lt")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/lv",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/lv")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ma",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ma")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/md",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/md")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/me",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/me")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/mk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/mk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ml",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ml")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/mm",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/mm")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/mn",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/mn")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/mt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/mt")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/mv",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/mv")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/my",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/my")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/nbsp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/nbsp")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ng",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ng")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/nl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/nl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/no",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/no")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/np",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/np")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/nz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/nz")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/olpc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/olpc")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/parens",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/parens")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/pc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/pc")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ph",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ph")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/pk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/pk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/pl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/pl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/pt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/pt")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ro",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ro")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/rs",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/rs")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ru",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ru")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/rupeesign",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/rupeesign")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/se",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/se")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/shift",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/shift")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/si",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/si")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sn",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sn")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/srvr_ctrl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/srvr_ctrl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sy",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sy")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/terminate",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/terminate")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/tg",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/tg")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/th",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/th")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/tj",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/tj")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/tm",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/tm")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/tr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/tr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/trans",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/trans")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/tw",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/tw")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/typo",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/typo")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/tz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/tz")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/ua",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/ua")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/us",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/us")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/uz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/uz")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/vn",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/vn")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/za",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/za")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/digital_vndr/lk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/digital_vndr/lk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/digital_vndr/pc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/digital_vndr/pc")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/digital_vndr/us",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/digital_vndr/us")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/digital_vndr/vt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/digital_vndr/vt")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/fujitsu_vndr/jp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/fujitsu_vndr/jp")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/fujitsu_vndr/us",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/fujitsu_vndr/us")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/hp_vndr/us",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/hp_vndr/us")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/jolla_vndr/sbj",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/jolla_vndr/sbj")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/apple",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/apple")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/ch",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/ch")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/de",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/de")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/dk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/dk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/fi",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/fi")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/fr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/fr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/gb",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/gb")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/is",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/is")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/it",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/it")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/jp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/jp")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/latam",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/latam")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/nl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/nl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/no",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/no")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/pt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/pt")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/se",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/se")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/macintosh_vndr/us",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/macintosh_vndr/us")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/nec_vndr/jp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/nec_vndr/jp")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/nokia_vndr/rx-44",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/nokia_vndr/rx-44")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/nokia_vndr/rx-51",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/nokia_vndr/rx-51")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/nokia_vndr/su-8w",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/nokia_vndr/su-8w")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sgi_vndr/jp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sgi_vndr/jp")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sharp_vndr/sl-c3x00",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sharp_vndr/sl-c3x00")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sharp_vndr/ws003sh",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sharp_vndr/ws003sh")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sharp_vndr/ws007sh",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sharp_vndr/ws007sh")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sharp_vndr/ws011sh",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sharp_vndr/ws011sh")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sharp_vndr/ws020sh",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sharp_vndr/ws020sh")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sony_vndr/us",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sony_vndr/us")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/ara",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/ara")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/be",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/be")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/br",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/br")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/ca",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/ca")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/ch",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/ch")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/cz",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/cz")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/de",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/de")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/dk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/dk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/ee",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/ee")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/es",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/es")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/fi",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/fi")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/fr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/fr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/gb",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/gb")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/gr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/gr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/it",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/it")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/jp",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/jp")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/kr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/kr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/lt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/lt")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/lv",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/lv")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/nl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/nl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/no",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/no")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/pl",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/pl")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/pt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/pt")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/ro",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/ro")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/ru",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/ru")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/se",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/se")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/sk",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/sk")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/solaris",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/solaris")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/tr",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/tr")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/tw",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/tw")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/ua",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/ua")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/sun_vndr/us",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/sun_vndr/us")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/xfree68_vndr/amiga",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/xfree68_vndr/amiga")),
    },
    InitFile {
        path: "/share/X11/xkb/symbols/xfree68_vndr/ataritt",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/symbols/xfree68_vndr/ataritt")),
    },
    InitFile {
        path: "/share/X11/xkb/types/README",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/README")),
    },
    InitFile {
        path: "/share/X11/xkb/types/basic",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/basic")),
    },
    InitFile {
        path: "/share/X11/xkb/types/cancel",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/cancel")),
    },
    InitFile {
        path: "/share/X11/xkb/types/caps",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/caps")),
    },
    InitFile {
        path: "/share/X11/xkb/types/complete",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/complete")),
    },
    InitFile {
        path: "/share/X11/xkb/types/default",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/default")),
    },
    InitFile {
        path: "/share/X11/xkb/types/extra",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/extra")),
    },
    InitFile {
        path: "/share/X11/xkb/types/iso9995",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/iso9995")),
    },
    InitFile {
        path: "/share/X11/xkb/types/level5",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/level5")),
    },
    InitFile {
        path: "/share/X11/xkb/types/mousekeys",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/mousekeys")),
    },
    InitFile {
        path: "/share/X11/xkb/types/nokia",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/nokia")),
    },
    InitFile {
        path: "/share/X11/xkb/types/numpad",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/numpad")),
    },
    InitFile {
        path: "/share/X11/xkb/types/pc",
        data: include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/xkb/types/pc")),
    },
];

/// Symlinks do BusyBox (applets): caminho -> alvo.
/// O VFS (syscalls.rs) resolve estes links ao abrir/executar/listar.
/// Sao so entradas na tabela — nao ha inodes de link no disco.
pub static LINKS: &[(&str, &str)] = &[
    // `java` no PATH: o binario e /bin/jvm (o tipsh tambem tem o
    // builtin `java`/`jvm`). Sem isso o sh do xterm nao acha o java.
    ("/bin/java", "/bin/jvm"),
    ("/bin/sh", "/bin/busybox"),
    ("/bin/ash", "/bin/busybox"),
    ("/bin/ls", "/bin/busybox"),
    ("/bin/cat", "/bin/busybox"),
    ("/bin/echo", "/bin/busybox"),
    ("/bin/cp", "/bin/busybox"),
    ("/bin/mv", "/bin/busybox"),
    ("/bin/rm", "/bin/busybox"),
    ("/bin/mkdir", "/bin/busybox"),
    ("/bin/rmdir", "/bin/busybox"),
    ("/bin/pwd", "/bin/busybox"),
    ("/bin/uname", "/bin/busybox"),
    ("/bin/env", "/bin/busybox"),
    ("/bin/true", "/bin/busybox"),
    ("/bin/false", "/bin/busybox"),
    ("/bin/sleep", "/bin/busybox"),
    ("/bin/ps", "/bin/busybox"),
    ("/bin/test", "/bin/busybox"),
    ("/bin/touch", "/bin/busybox"),
    ("/bin/clear", "/bin/busybox"),
    ("/bin/hostname", "/bin/busybox"),
    ("/bin/date", "/bin/busybox"),
    ("/bin/whoami", "/bin/busybox"),
    ("/bin/id", "/bin/busybox"),
    ("/bin/head", "/bin/busybox"),
    ("/bin/tail", "/bin/busybox"),
    ("/bin/wc", "/bin/busybox"),
    ("/bin/grep", "/bin/busybox"),
    ("/bin/find", "/bin/busybox"),
    ("/bin/vi", "/bin/busybox"),
    ("/bin/less", "/bin/busybox"),
    ("/bin/more", "/bin/busybox"),
    ("/bin/dmesg", "/bin/busybox"),
    ("/bin/mount", "/bin/busybox"),
    ("/bin/umount", "/bin/busybox"),
    ("/bin/free", "/bin/busybox"),
    ("/bin/uptime", "/bin/busybox"),
    ("/bin/kill", "/bin/busybox"),
    ("/bin/su", "/bin/busybox"),
    ("/bin/login", "/bin/busybox"),
    ("/bin/chmod", "/bin/busybox"),
    ("/bin/ln", "/bin/busybox"),
    ("/bin/which", "/bin/busybox"),
    ("/bin/xargs", "/bin/busybox"),
    ("/bin/sed", "/bin/busybox"),
    ("/bin/awk", "/bin/busybox"),
    ("/bin/tar", "/bin/busybox"),
    ("/bin/gzip", "/bin/busybox"),
    ("/bin/printf", "/bin/busybox"),
    ("/bin/seq", "/bin/busybox"),
    ("/bin/yes", "/bin/busybox"),
    ("/bin/basename", "/bin/busybox"),
    ("/bin/dirname", "/bin/busybox"),
    // /sys minimo (Fase 7, libdrm): o libdrm faz readlink de
    // .../device/subsystem e espera um alvo terminado em "/pci".
    // O alvo nao precisa existir: so o readlink e usado.
    ("/sys/dev/char/226:0/device/subsystem", "../../../../bus/pci"),
    ("/sys/dev/char/226:128/device/subsystem", "../../../../bus/pci"),
];

/// Procura um arquivo pelo caminho exato. Retorna os bytes ou None.
///
/// Compatibilidade fofinha com binários que ainda têm /usr/share
/// compilado dentro (fvwm, fontconfig, Xorg): o TipOS não tem /usr,
/// então /usr/share/... é um apelido para /share/..., kyun~ <3
pub fn find(path: &str) -> Option<&'static [u8]> {
    if let Some(f) = find_exact(path) {
        return Some(f);
    }
    if let Some(rest) = path.strip_prefix("/usr/share/") {
        let mut buf = [0u8; 256];
        let pre = b"/share/";
        if pre.len() + rest.len() <= buf.len() {
            buf[..pre.len()].copy_from_slice(pre);
            buf[pre.len()..pre.len() + rest.len()].copy_from_slice(rest.as_bytes());
            if let Ok(alias) = core::str::from_utf8(&buf[..pre.len() + rest.len()]) {
                return find_exact(alias);
            }
        }
    }
    None
}

/// Busca exata, sem os apelidos de FHS.
fn find_exact(path: &str) -> Option<&'static [u8]> {
    for f in FILES {
        if f.path == path {
            return Some(f.data);
        }
    }
    None
}

/// Alvo de um symlink, ou None se o caminho nao for um link.
pub fn readlink(path: &str) -> Option<&'static str> {
    for (link, target) in LINKS {
        if *link == path {
            return Some(target);
        }
    }
    None
}

/// Lista os arquivos de um diretorio (para getdents64 de /bin).
/// `out` recebe os nomes (sem o diretorio); retorna a quantidade.
pub fn list_dir(dir: &str, out: &mut [&'static str; 32]) -> usize {
    let mut n = 0;
    for f in FILES {
        if let Some(rest) = f.path.strip_prefix(dir) {
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            if !rest.is_empty() && !rest.contains('/') && n < 32 {
                out[n] = rest;
                n += 1;
            }
        }
    }
    n
}

/// Lista os symlinks de um diretorio (para getdents64 de /bin).
pub fn list_links(dir: &str, out: &mut [&'static str; 128]) -> usize {
    let mut n = 0;
    for (link, _) in LINKS {
        if let Some(rest) = link.strip_prefix(dir) {
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            if !rest.is_empty() && !rest.contains('/') && n < 128 {
                out[n] = rest;
                n += 1;
            }
        }
    }
    n
}

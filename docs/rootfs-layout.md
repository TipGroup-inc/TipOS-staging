# FHS do TipOS e overlay da userland

O TipOS usa um FHS **sem `/usr`**:

```
/
├── bin/          # executáveis (tipsh, Xfbdev, fvwm, st, módulos...)
├── lib/          # bibliotecas
├── etc/          # configuração (init, passwd, fonts, X11...)
├── dev/          # dispositivos (/dev/fb0, /dev/input/event*, ...)
├── proc/         # processos
├── sys/          # mínimo (libdrm)
├── tmp/          # gravável (tmpfs)
├── var/          # estado
├── home/user/    # home do usuário (.fvwm/config, .Xresources...)
└── share/        # dados: fonts/, X11/xkb/, fvwm/, themes/, roms/
```

Binários antigos ainda abrem `/usr/share/...`: o kernel trata isso como
apelido de `/share/...` (ver `find()` em `initramfs.rs` e o VFS em
`syscalls.rs`).

## Initramfs embutido (kernel Rust OvsbK)

O OvsbK embute a userland no próprio `kernel.elf` (`include_bytes!` em
`src/kernel/initramfs.rs`). As fontes são:

- `OVSB_OS_ROOT` (repo irmão `../OvsbOs`): ELFs, fontes, X11/xkb,
  módulos do fvwm;
- `TIPOS_USERLAND` (`userland-tipos/`): o que o TipOS muda —
  `build/tipsh.elf`, `fvwm-config.txt`, `etc-init`.

Destinos principais: `/bin/tipsh`, `/share/fonts`, `/share/X11/xkb`,
`/share/fvwm` (+ `modules/`), `/home/user/.fvwm/config`, `/etc/init`,
`/etc/fonts/fonts.conf` e `/share/wallpaper.png`.

## rootfs-extra — overlay do disco

Todo arquivo aqui é copiado para a raiz do `disk.img` ext2 pelo
`tools/build-rootfs.sh`. Use para trazer da máquina onde o Xorg foi compilado
os artefatos que não vivem neste repo:

```
rootfs-extra/
├── bin/
│   ├── XORG            # Xorg 21.1.13 com os 4 patches binários
│   ├── xkbcomp
│   ├── FVWM
│   ├── XTERM
│   ├── HELLO           # demo ELF musl
│   └── TTEST
├── lib/                # libX11.a, libXt.a, libXm.a, libXpm.a, libxkbfile.a
├── etc/
│   ├── init            # script de boot (lido pelo shell)
│   ├── boot.conf       # sequência X11 alternativa
│   └── X11/xorg.cfg    # config usada por: exec /bin/XORG -config xorg.cfg
├── share/X11/xkb/
│   ├── rules/base
│   └── compiled/def.xkm    # keymap pré-compilado (bypass do Popen)
└── home/user/
    ├── .fvwm/.fvwmrc
    └── .Xresources
```

O layout final não tem `/usr`: o `fixpath()` do kernel legado reescreve
`/usr/share/...` → `/share/...` e o prefixo absoluto do build do Xorg
(`<prefix>/...`) → `/...`.

Symlinks são reais (ext2 `S_IFLNK`): o driver `ext2_new.zig` (legado)
segue alvos absolutos e relativos com limite de 8 saltos, e `readlink()`
devolve o alvo sem seguir o último componente.

> O `/etc/init` do initramfs (executado pelo tipsh) está documentado em
> [`init-e-memoria.md`](init-e-memoria.md).

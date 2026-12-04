# rootfs-extra — overlay da userland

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
│   ├── HELLO           # demo ELF musl (shell_init executa no boot)
│   └── TTEST
├── lib/                # libX11.a, libXt.a, libXm.a, libXpm.a, libxkbfile.a
├── etc/
│   └── X11/xorg.cfg    # config usada por: exec /bin/XORG -config xorg.cfg
├── share/X11/xkb/
│   ├── rules/base
│   └── compiled/def.xkm    # keymap pré-compilado (bypass do Popen)
└── home/user/
    ├── .fvwm/.fvwmrc
    └── .Xresources
```

O layout final não tem `/usr`: o `fixpath()` do kernel reescreve
`/usr/share/...` → `/share/...` e o prefixo absoluto do build do Xorg
(`/home/vinberkuko/tipos-musl/prefix/...`) → `/...`.

Symlinks são reais (ext2 `S_IFLNK`): o driver `ext2_new.zig` segue alvos
absolutos e relativos com limite de 8 saltos, e `readlink()` devolve o alvo
sem seguir o último componente.

#!/bin/sh
# build-xterm.sh - compila o xterm real (Thomas Dickey) para o TipOS.
#
# O binario vai para userland-tipos/build/xterm.elf (artefato, nao
# versionado); o kernel o embute como /bin/xterm.
#
# Peculiaridades do TipOS (espaco de endereco unico, sem CR3 por
# processo ainda): o xterm TEM que ser linkado numa base livre unica
# (-Ttext-segment). Em 0x400000 ele caia em cima do Xfbdev (0x400200) e
# derrubava o servidor X. 0x02D00000 e livre (tipsh 0x03000000,
# sigtest 0x02A00000, futextest 0x02B00000, ptyshell 0x02C00000).
#
# Pre-requisitos: toolchain musl do host (~/.local/tipos-musl) e as libs
# X estaticas do rootfs-extra (libXt, libXaw7, libXmu, libXpm, libXext,
# ncurses/tinfo...).
set -e
HERE=$(cd "$(dirname "$0")/.." && pwd)
SRC=${XTERM_SRC:-/tmp/opencode/xterm}

if [ ! -d "$SRC" ]; then
    git clone --depth 1 https://github.com/ThomasDickey/xterm-snapshots "$SRC"
fi
cd "$SRC"

export PATH="$HOME/.local/tipos-musl/bin:$PATH"
X11INC="$HERE/build/rootfs/include"
X11LIB="$HERE/rootfs-extra/lib"

if [ ! -f Makefile ]; then
    CC=musl-gcc \
    CPPFLAGS="-I$X11INC -I$X11INC/freetype2" \
    LDFLAGS="-static -L$X11LIB" \
        ./configure --x-includes="$X11INC" --x-libraries="$X11LIB" \
            --without-xinerama --disable-desktop --disable-toolbar \
            --disable-luit --disable-sixel
fi

rm -f xterm
make xterm \
    LDFLAGS="-static -Wl,-Ttext-segment=0x02D00000 -L$X11LIB" \
    LIBS="-Wl,--start-group -lutil -lXaw7 -lXmu -lXt -lX11 -lSM -lICE \
          -lX11-xcb -lxcb -lXau -lXdmcp -lXpm -lXext -ltinfo -Wl,--end-group"

mkdir -p "$HERE/userland-tipos/build"
cp xterm "$HERE/userland-tipos/build/xterm.elf"
echo "xterm -> $HERE/userland-tipos/build/xterm.elf"

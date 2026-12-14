#!/bin/bash
# Monta a userland FHS do TipOS num imagem ext2 de 1024 bytes/bloco.
#
# Layout (sem /usr):
#   /bin      binarios do sistema (dash -> sh, Xorg, fvwm, xterm, graphy...)
#   /lib      bibliotecas (musl libc.a, libX11, libXt, libXm, libXpm...)
#   /include  headers C POSIX (musl) + headers TipOS em /include/tipos
#   /etc      configuracao (profile, passwd, X11, FVWM)
#   /dev /proc /sys  interfaces sinteticas do kernel
#   /tmp      temporarios + /tmp/.X11-unix (socket do X11)
#   /var      logs e estado mutavel
#   /home     usuarios (~/.fvwm, ~/.Xresources)
#   /share    dados readonly (X11/xkb, fontes) — substitui /usr/share
#
# Conteudo extra (Xorg, xkbcomp, fontes, configs) vem de rootfs-extra/.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BUILD="$ROOT/build"
STAGE="$BUILD/rootfs"
IMG="$ROOT/disk.img"
SIZE_MB="${TIPOS_DISK_MB:-64}"
MUSL_PREFIX="${TIPOS_MUSL_PREFIX:-$HOME/.local/tipos-musl}"

rm -rf "$STAGE"
mkdir -p "$STAGE"/{bin,lib,include/tipos,etc,dev,proc,sys,tmp/.X11-unix,var/log,home/user,share/X11}

# ~~ shell POSIX: /bin/sh e symlink real para /bin/dash ~~
if [ -f "$BUILD/dash" ]; then
    install -m 755 "$BUILD/dash" "$STAGE/bin/dash"
    ln -s dash "$STAGE/bin/sh"
else
    echo "AVISO: build/dash ausente — rode tools/build-dash.sh" >&2
fi

# ~~ sleep usado pelo /etc/init (nanosleep real no kernel) ~~
if [ -f "$BUILD/sleep" ]; then
    install -m 755 "$BUILD/sleep" "$STAGE/bin/sleep"
else
    echo "AVISO: build/sleep ausente — rode tools/build-sleep.sh" >&2
fi

# ~~ binarios Mach-O da userland nativa (graphy etc.) ~~
shopt -s nullglob
for f in "$BUILD"/userland/*.macho; do
    n="$(basename "$f" .macho)"
    install -m 755 "$f" "$STAGE/bin/$n"
done
shopt -u nullglob

# ~~ libc e headers musl (links estaticos nao precisam, mas o FHS pede) ~~
if [ -f "$MUSL_PREFIX/lib/libc.a" ]; then
    cp -a "$MUSL_PREFIX/lib/." "$STAGE/lib/"
    cp -a "$MUSL_PREFIX/include/." "$STAGE/include/"
fi
cp -a "$ROOT/src/userland/include/." "$STAGE/include/tipos/"

# ~~ smoke ELF opcional: exercita o loader no boot via /bin/HELLO ~~
if [ "${TIPOS_SMOKE_ELF:-0}" = "1" ] && [ -f "$BUILD/smoke-elf" ]; then
    install -m 755 "$BUILD/smoke-elf" "$STAGE/bin/HELLO"
fi

# ~~ configuracao basica ~~
cat > "$STAGE/etc/profile" <<'EOF'
# TipOS — fonte: /etc/profile (carregado pelo dash quando usado como login shell)
export PATH=/bin
export HOME=/home/user
export SHELL=/bin/sh
export LD_LIBRARY_PATH=/lib
export DISPLAY=:0
EOF

cat > "$STAGE/etc/passwd" <<'EOF'
root:x:0:0:root:/home/user:/bin/sh
user:x:1000:1000:user:/home/user:/bin/sh
EOF

cat > "$STAGE/etc/tipos-release" <<EOF
NAME=TipOS
ID=tipos
VERSION=X11-FHS-1.0
HOME_LAYOUT=unified-no-usr
EOF

# ~~ runtime X11 EMBUTIDO no repositório (assets/x11-runtime.tar.gz) ~~
# Contém os 4 executáveis (XORG, FVWM, XTERM, xkbcomp), fontes, XKB,
# xorg.conf e libs/headers. Nenhuma cópia manual do pendrive é necessária.
RUNTIME_ARCHIVE="$ROOT/assets/x11-runtime.tar.gz"
if [ -f "$RUNTIME_ARCHIVE" ]; then
    tar xzf "$RUNTIME_ARCHIVE" -C "$STAGE"
fi

# ~~ overlay local opcional: substitui/estende o runtime embutido ~~
if [ -d "$ROOT/rootfs-extra" ]; then
    cp -a "$ROOT/rootfs-extra/." "$STAGE/"
fi
rm -f "$STAGE/README.md"   # doc do overlay nao faz parte da FHS

# ~~ imagem ext2: o VFS do kernel prefere ext2 e exige blocos de 1024 ~~
rm -f "$IMG"
mke2fs -q -F -t ext2 -b 1024 -I 128 -m 0 \
       -O '^resize_inode,^dir_index' -L TipOS \
       -d "$STAGE" "$IMG" "${SIZE_MB}M"

echo "rootfs pronta: $IMG ($(du -h "$IMG" | cut -f1))"
echo "symlinks:"
find "$STAGE" -type l -printf '  %p -> %l\n' | sort

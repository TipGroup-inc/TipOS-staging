#!/bin/bash
# Compila o dash real (Debian Almquist Shell) como ELF estatico musl.
# Destino: build/dash — o build-rootfs.sh instala como /bin/dash e /bin/sh.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${TIPOS_CACHE:-$HOME/.cache/tipos-musl}"
DASH_VER="${TIPOS_DASH_VER:-0.5.12}"
SRC="$CACHE/dash-$DASH_VER"

MUSL_PREFIX="${TIPOS_MUSL_PREFIX:-$HOME/.local/tipos-musl}"
mkdir -p "$CACHE"
bash "$ROOT/tools/setup-musl.sh"
export PATH="$MUSL_PREFIX/bin:$PATH"

if [ ! -f "$CACHE/dash_${DASH_VER}.orig.tar.gz" ]; then
    echo "baixando dash $DASH_VER"
    curl -fsSL -o "$CACHE/dash_${DASH_VER}.orig.tar.gz" \
        "http://deb.debian.org/debian/pool/main/d/dash/dash_${DASH_VER}.orig.tar.gz"
fi

if [ ! -f "$SRC/configure" ]; then
    mkdir -p "$CACHE"
    tar xf "$CACHE/dash_${DASH_VER}.orig.tar.gz" -C "$CACHE"
fi

mkdir -p "$ROOT/build"
cd "$SRC"

# -static obrigatorio: o loader do kernel so aceita ELF estatico.
if [ ! -f config.status ]; then
    CC="musl-gcc -static" ./configure --prefix="$CACHE/dash-install" > "$ROOT/build/dash-configure.log" 2>&1
fi
make -j"$(nproc)" > "$ROOT/build/dash-make.log" 2>&1

cp src/dash "$ROOT/build/dash"
strip -s "$ROOT/build/dash" 2>/dev/null || true
echo "dash pronto: $ROOT/build/dash ($(file -b "$ROOT/build/dash"))"

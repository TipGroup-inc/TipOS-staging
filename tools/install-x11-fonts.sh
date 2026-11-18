#!/bin/bash
# Instala as fontes core do Xorg no overlay da rootfs.
# O Xorg tem no binario: ${prefix}/share/fonts/X11/{misc,TTF,OTF,Type1,100dpi,75dpi}
# e /home/vinberkuko/tipos-musl/prefix/share/fonts/X11/encodings/encodings.dir.
# O fixpath() do kernel transforma isso em /share/fonts/X11/... .
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC_MISC="${TIPOS_FONT_MISC:-/usr/share/fonts/misc}"
SRC_ENC="${TIPOS_FONT_ENC:-/usr/share/fonts/encodings}"
DST="$ROOT/rootfs-extra/share/fonts/X11"

for src in "$SRC_MISC" "$SRC_ENC"; do
    [ -d "$src" ] || { echo "fonte nao encontrada: $src" >&2; exit 1; }
done

mkdir -p "$DST"/{misc,encodings,TTF,OTF,Type1,100dpi,75dpi}
cp -a "$SRC_MISC/." "$DST/misc/"
cp -a "$SRC_ENC/." "$DST/encodings/"

[ -f "$DST/misc/fonts.dir" ] || (cd "$DST/misc" && mkfontdir .)
[ -f "$DST/encodings/encodings.dir" ] || (cd "$DST/encodings" && mkfontdir .)

echo "fontes instaladas em $DST"
find "$DST" -maxdepth 2 -name 'fonts.dir' -o -name 'encodings.dir' | sort

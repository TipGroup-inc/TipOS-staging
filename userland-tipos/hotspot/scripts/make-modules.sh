#!/bin/sh
# TipOS :: gera o jimage /lib/modules (classes do java.base) que o OvsbK
# embute no initramfs.
#
# Caminho RÁPIDO: extrai as classes do jimage do JDK do host (mesma versão
# do nosso src) e remonta com make-jimage.py. O caminho antigo recompilava
# o JDK com javac - horas - e o resultado do java.base é idêntico (7464
# arquivos). Medido: extract ~1 s + montagem ~2 s.
#
# Uso: make-modules.sh [saida] [modulos]
#   make-modules.sh                     -> build/modules com java.base
#   make-modules.sh build/modules java.base,java.xml
set -e
JAVA_HOME_26=${JAVA_HOME_26:-$(echo "$HOME"/opt/jdk-26* | awk '{print $1}')}
OUT=${1:-build/modules}
MODS=${2:-java.base}
HERE=$(dirname "$0")

# /tmp do host pode ser tmpfs pequeno (a extracao tem ~200 MB): usa o
# build/ do repo por padrao.
mkdir -p build/tmp
TMP=$(mktemp -d "${TIPOS_TMP:-build/tmp}/mod.XXXXXX")
trap 'rm -rf "$TMP"' EXIT

"$JAVA_HOME_26/bin/jimage" extract --dir "$TMP/all" "$JAVA_HOME_26/lib/modules"
mkdir -p "$TMP/tree"
for m in $(echo "$MODS" | tr ',' ' '); do
  if [ -d "$TMP/all/$m" ]; then
    cp -a "$TMP/all/$m" "$TMP/tree/$m"
  else
    echo "make-modules: modulo '$m' nao existe no JDK do host" >&2
    exit 1
  fi
done
# Hello.class de exemplo (fonte em userland-tipos/home/Hello.java)
HELLO_SRC="$HERE/../../home/Hello.java"
if [ -f "$HELLO_SRC" ]; then
  mkdir -p "$TMP/hello"
  "$JAVA_HOME_26/bin/javac" --patch-module java.base="$(dirname "$HELLO_SRC")" \
    -d "$TMP/hello" "$HELLO_SRC"
  cp "$TMP/hello/java/lang/Hello.class" "$TMP/tree/java.base/java/lang/Hello.class"
fi
python3 "$HERE/make-jimage.py" "$TMP/tree" "$OUT"

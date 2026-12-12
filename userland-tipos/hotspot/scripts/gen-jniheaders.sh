#!/bin/sh
# TipOS :: gera os headers JNI do java.base a partir do src.zip do JDK 26.
# Mesmo esquema do BataraOS: o build hosted do OpenJDK gera esses headers
# no configure/make; aqui é reproduzido localmente com javac -h sobre o
# módulo java.base inteiro.
#   ./userland-tipos/hotspot/scripts/gen-jniheaders.sh [src.zip] [saida]
set -e
JAVA_HOME_26=${JAVA_HOME_26:-$(echo "$HOME"/opt/jdk-26* | awk '{print $1}')}
SRC_ZIP=${1:-$JAVA_HOME_26/lib/src.zip}
OUT=${2:-build/javabase/jniheaders}
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/src" "$TMP/classes" "$OUT"
unzip -q "$SRC_ZIP" 'java.base/*' -d "$TMP/src"
"$JAVA_HOME_26/bin/javac" --module-source-path "$TMP/src" -d "$TMP/classes" \
  -h "$OUT" --module java.base --release 26 > "$TMP/javac.log" 2>&1 || {
    tail -40 "$TMP/javac.log"; exit 1; }
# javac -h coloca os headers em <OUT>/java.base
if [ -d "$OUT/java.base" ]; then
  mv "$OUT"/java.base/*.h "$OUT"/ && rmdir "$OUT/java.base"
fi
echo "jniheaders: $(ls "$OUT"/*.h | wc -l) headers em $OUT"

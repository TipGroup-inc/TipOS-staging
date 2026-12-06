#!/bin/bash
# Compila o sleep minimalista do init como ELF estatico musl.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MUSL_PREFIX="${TIPOS_MUSL_PREFIX:-$HOME/.local/tipos-musl}"
export PATH="$MUSL_PREFIX/bin:$PATH"
mkdir -p "$ROOT/build"
musl-gcc -static -Os -o "$ROOT/build/sleep" "$ROOT/tools/sleep.c"
strip -s "$ROOT/build/sleep" 2>/dev/null || true
echo "sleep pronto: $ROOT/build/sleep ($(file -b "$ROOT/build/sleep"))"

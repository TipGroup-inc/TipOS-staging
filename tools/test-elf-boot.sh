#!/bin/bash
# Verifica no QEMU se um ELF musl estatico roda a partir da rootfs ext2.
# O shell_init executa /bin/HELLO no boot; o binario imprime TIPOS_ELF_OK.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build
MUSL_PREFIX="${TIPOS_MUSL_PREFIX:-$HOME/.local/tipos-musl}"
export PATH="$MUSL_PREFIX/bin:$PATH"

musl-gcc -static -Os -o build/smoke-elf tools/smoke-elf.c
strip -s build/smoke-elf 2>/dev/null || true

# SEM /bin/sh: queremos exercitar o loader com um ELF de saida observavel.
TIPOS_SMOKE_ELF=1 bash tools/build-rootfs.sh

[ -f TipOS.iso ] || { echo "TipOS.iso falta: rode make iso" >&2; exit 1; }

LOG=build/elf-boot.log
: > "$LOG"
timeout 25 qemu-system-x86_64 -boot order=d -cdrom TipOS.iso -m 512M \
    -no-reboot -drive file=disk.img,format=raw,index=0 \
    -serial "file:$LOG" -display none > build/qemu-elf.out 2>&1 || true

echo "=== trecho do boot ==="
grep -aE 'VFS|exec:|TIPOS_ELF_OK|OvsbMkM Kernel Console' "$LOG" | head -20
grep -aq 'TIPOS_ELF_OK' "$LOG"
echo "PASS: ELF executou dentro do guest a partir da rootfs ext2"

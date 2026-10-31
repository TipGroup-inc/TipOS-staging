#!/bin/bash
# Testa o resolvedor de symlinks do ext2_new.zig contra imagens ext2 reais.
# Roda no host (zig test -lc), sem QEMU: as callbacks ATA leem o arquivo.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build

# o teste da FHS usa o disk.img real; gera se ainda nao existir
if [ ! -f disk.img ]; then
    bash tools/build-dash.sh
    bash tools/build-rootfs.sh
fi

# fixture: alvos relativos, com '..', absolutos e cadeia de symlinks
FIX=build/linktest-root
IMG=build/linktest.img
rm -rf "$FIX" "$IMG"
mkdir -p "$FIX/a/b"
printf 'alvo\n' > "$FIX/a/b/alvo.txt"
ln -s a/b "$FIX/link1"
ln -s ../a "$FIX/link2"
ln -s link1/alvo.txt "$FIX/chain"
ln -s /a/b/alvo.txt "$FIX/absolute"
mke2fs -q -F -t ext2 -b 1024 -I 128 -m 0 \
       -O '^resize_inode,^dir_index' -d "$FIX" "$IMG" 16M 2>/dev/null

zig test -lc -O ReleaseSafe OvsbMk/fs/test_link_resolve.zig
zig test -lc -O ReleaseSafe OvsbMk/fs/test_ext2_symlink.zig

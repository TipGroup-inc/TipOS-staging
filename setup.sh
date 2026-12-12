#!/bin/bash
# Setup automático do TipOS
# Uso: ./setup.sh
#
# O kernel atual é o OvsbK (Rust, no_std): precisa de cargo + o target
# x86_64-unknown-none, nasm e as ferramentas da ISO (grub, xorriso).
# O kernel legado OvsbMk (C/Zig) saiu do repo em 2026-12-12.

echo "════════════════════════════════════════════"
echo "🚀 SETUP DO TipOS"
echo "════════════════════════════════════════════"

# 1. Dependências do host
echo "📦 [1/2] Verificando dependências..."
DEPS="gcc nasm qemu-system-x86 mtools grub2-common xorriso"
for dep in $DEPS; do
    if ! command -v $dep &> /dev/null; then
        sudo apt install -y $dep
    else
        echo "✅ $dep"
    fi
done

# 2. Rust (o kernel OvsbK é no_std)
echo "📦 [2/2] Verificando Rust..."
if ! command -v cargo &> /dev/null; then
    echo "⚠️  cargo não encontrado: instale o Rust em https://rustup.rs"
else
    echo "✅ cargo $(cargo --version)"
    rustup target add x86_64-unknown-none 2>/dev/null || true
fi

echo "════════════════════════════════════════════"
echo "✅ SETUP COMPLETO!"
echo "════════════════════════════════════════════"
echo ""
echo "Para compilar tudo:"
echo "  make all disk.img userland"
echo ""
echo "Para rodar:"
echo "  make run"

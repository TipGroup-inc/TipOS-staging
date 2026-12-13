#!/bin/sh
# TipOS :: milestone 1 - prepara a arvore jdk26u com o OS "tipos".
#
# Mesmo esquema do BataraOS (hotspot/patches/setup-batara-tree.sh), mas
# com TIPOS_ONLY e a ABI NATIVA do TipOS (int 0x80), sem camada Linux.
# Idempotente. Aplica em $JDK_SRC (default ~/opt/jdk26u-tipos):
#   - macros.hpp: TIPOS_ONLY/NOT_TIPOS
#   - os/tipos/globals_tipos.hpp (RUNTIME_OS_FLAGS)
#   - os/tipos/os_tipos.hpp (minimo)
#   - os/tipos/include/jvm_md.h + defs.S.inc (do posix)
#   - forbiddenFunctions_tipos.hpp
#   - os_cpu/tipos_x86/*: derivados de linux_x86
#   - copia os fontes de os_tipos/ e os_cpu/ deste repo
#
# Uso:
#   cp -a ~/opt/jdk26u ~/opt/jdk26u-tipos     # arvore separada da Batara!
#   ./userland-tipos/hotspot/patches/setup-tipos-tree.sh
set -e
JDK_SRC="${JDK_SRC:-$HOME/opt/jdk26u-tipos}"
HS="$JDK_SRC/src/hotspot"
# Este script mora em hotspot/patches: um nivel acima e o hotspot/.
REPO="$(cd "$(dirname "$0")/.." && pwd)"
[ -d "$HS/share" ] || { echo "fonte jdk26u ausente em $JDK_SRC (copie a arvore primeiro)"; exit 1; }

# 1. macros.hpp: bloco TIPOS (idempotente)
if ! grep -q 'TIPOS_ONLY' "$HS/share/utilities/macros.hpp"; then
    awk '
    /^#ifdef LINUX$/ && !done {
        print "#ifdef TIPOS"
        print "#define TIPOS_ONLY(code) code"
        print "#define NOT_TIPOS(code)"
        print "#else"
        print "#define TIPOS_ONLY(code)"
        print "#define NOT_TIPOS(code) code"
        print "#endif"
        print ""
        done=1
    }
    { print }
    ' "$HS/share/utilities/macros.hpp" > "$HS/share/utilities/macros.hpp.tmp"
    mv "$HS/share/utilities/macros.hpp.tmp" "$HS/share/utilities/macros.hpp"
    echo "macros.hpp: TIPOS_ONLY adicionado"
fi

# 2. os/tipos
mkdir -p "$HS/os/tipos/include"
cat > "$HS/os/tipos/globals_tipos.hpp" <<'EOF'
#ifndef OS_TIPOS_GLOBALS_TIPOS_HPP
#define OS_TIPOS_GLOBALS_TIPOS_HPP

// TipOS: flags de plataforma (bring-up single-core, sem large pages).
#define RUNTIME_OS_FLAGS(develop, develop_pd, product, product_pd, range, constraint)

define_pd_global(size_t, PreTouchParallelChunkSize, 4 * M);
define_pd_global(bool, UseLargePages, false);
define_pd_global(bool, UseLargePagesIndividualAllocation, false);
define_pd_global(bool, UseThreadPriorities, true);

#endif // OS_TIPOS_GLOBALS_TIPOS_HPP
EOF

cat > "$HS/os/tipos/os_tipos.hpp" <<'EOF'
#ifndef OS_TIPOS_OS_TIPOS_HPP
#define OS_TIPOS_OS_TIPOS_HPP

// TipOS: a camada os vive em userland-tipos/hotspot/os_tipos/os_tipos.cpp
// e chama a ABI nativa (int 0x80) via tipos_libc. Nenhum syscall Linux.
// Este header existe para a cadeia OS_HEADER(os); manter minimo.

#endif // OS_TIPOS_OS_TIPOS_HPP
EOF

# 2b. jvm_md.h: o do posix (constantes; simbolos vem do tipos_libc)
cp "$HS/os/posix/include/jvm_md.h" "$HS/os/tipos/include/jvm_md.h"

# 2c. typo upstream no jvmtiEnter.xsl (mesmo do Batara)
sed -i 's/<xsl:choose>g/<xsl:choose>/' "$HS/share/prims/jvmtiEnter.xsl"

# 2d. defs.S.inc (constantes p/ o asm arch-level) vem do posix
cp "$HS/os/posix/defs.S.inc" "$HS/os/tipos/defs.S.inc"

# 2e. forbiddenFunctions: branch TIPOS antes do BATARA (ou do _WINDOWS)
FF="$HS/share/utilities/forbiddenFunctions.hpp"
if ! grep -q 'forbiddenFunctions_tipos' "$FF"; then
    if grep -q '^#ifdef BATARA$' "$FF"; then
        sed -i 's|^#ifdef BATARA$|#ifdef TIPOS\n#include "forbiddenFunctions_tipos.hpp"\n#elif defined(BATARA)|' "$FF"
    else
        awk '
        /^#ifdef _WINDOWS$/ && !done {
            print "#ifdef TIPOS"
            print "#include \"forbiddenFunctions_tipos.hpp\""
            print "#elif defined(_WINDOWS)"
            done=1
            next
        }
        { print }
        ' "$FF" > "$FF.tmp" && mv "$FF.tmp" "$FF"
    fi
fi
cat > "$HS/os/tipos/forbiddenFunctions_tipos.hpp" <<'EOF'
#ifndef OS_TIPOS_FORBIDDENFUNCTIONS_TIPOS_HPP
#define OS_TIPOS_FORBIDDENFUNCTIONS_TIPOS_HPP

#include "utilities/compilerWarnings.hpp"
#include <stddef.h>

// TipOS freestanding: libc do host nao existe; os::*/tipos_libc e o caminho.
FORBID_C_FUNCTION(char* strndup(const char*, size_t), noexcept, "use os::strdup");
FORBID_C_FUNCTION(int posix_memalign(void**, size_t, size_t), noexcept, "use os::malloc");
FORBID_C_FUNCTION(void* aligned_alloc(size_t, size_t), noexcept, "use os::malloc");

#endif // OS_TIPOS_FORBIDDENFUNCTIONS_TIPOS_HPP
EOF

# 2f. globalDefinitions_gcc.hpp: TIPOS entra nos ramos de plataforma
# (g_isnan, finiteness...). O Batara já pode ter acrescentado o dele.
GD="$HS/share/utilities/globalDefinitions_gcc.hpp"
if ! grep -q 'defined(TIPOS)' "$GD"; then
    sed -i '/^#elif defined(LINUX) || defined(_ALLBSD_SOURCE) || defined(_AIX)/s/$/ || defined(TIPOS)/' "$GD"
fi

# 2g. permitForbiddenFunctions: branch TIPOS (vazio, como o da Batara)
PF="$HS/share/utilities/permitForbiddenFunctions.hpp"
cat > "$HS/os/tipos/permitForbiddenFunctions_tipos.hpp" <<'EOF'
#ifndef OS_TIPOS_PERMITFORBIDDENFUNCTIONS_TIPOS_HPP
#define OS_TIPOS_PERMITFORBIDDENFUNCTIONS_TIPOS_HPP
// TipOS freestanding: nada a permitir alem do que tipos_libc resolve.
#endif
EOF
if ! grep -q 'permitForbiddenFunctions_tipos' "$PF"; then
    if grep -q '^#ifdef BATARA$' "$PF"; then
        sed -i 's|^#ifdef BATARA$|#ifdef TIPOS\n#include "permitForbiddenFunctions_tipos.hpp"\n#elif defined(BATARA)|' "$PF"
    else
        awk '
        /^#ifdef _WINDOWS$/ && !done {
            print "#ifdef TIPOS"
            print "#include \"permitForbiddenFunctions_tipos.hpp\""
            print "#elif defined(_WINDOWS)"
            done=1
            next
        }
        { print }
        ' "$PF" > "$PF.tmp" && mv "$PF.tmp" "$PF"
    fi
fi

# 2g2. metaspaceSettings.hpp: o nó de metaspace default é 64 MB no LP64
# (metade da nossa arena inteira!). No TipOS usa 1 root chunk (16 MB).
MS="$HS/share/memory/metaspace/metaspaceSettings.hpp"
if ! grep -q 'TIPOS' "$MS"; then
    sed -i 's|chunklevel::MAX_CHUNK_WORD_SIZE \* NOT_LP64(1) LP64_ONLY(4); // 16MB (32-bit) / 64MB (64-bit)|chunklevel::MAX_CHUNK_WORD_SIZE * NOT_LP64(1) LP64_ONLY(1); // 16MB no TipOS|' "$MS"
fi

# 2g3. compilerOracle.cpp: o default ASSERT "MemLimit,*.*,1G~crash" nao
# parseia nesta arvore (o parser nao entende sufixo de unidade) e derruba
# o fastdebug. 0 = desligado.
CO="$HS/share/compiler/compilerOracle.cpp"
if grep -q '"MemLimit,\*\.\*,1G~crash"' "$CO"; then
    sed -i 's|    "MemLimit,\*\.\*,1G~crash",|    // TipOS: sem o default de MemLimit (parser sem sufixo de unidade).|' "$CO"
fi

# 2h. headers de plataforma (spin/single-core): nossos, se existirem
if [ -d "$REPO/os_tipos/platform" ]; then
    cp "$REPO/os_tipos/platform/"*.hpp "$HS/os/tipos/" 2>/dev/null || true
fi

# 3. os_cpu/tipos_x86: copia arch-level de linux_x86, renomeia guards/includes
mkdir -p "$HS/os_cpu/tipos_x86"
for f in "$HS"/os_cpu/linux_x86/*.hpp; do
    base=$(basename "$f")
    new=$(echo "$base" | sed 's/linux_x86/tipos_x86/')
    sed -e 's/LINUX_X86/TIPOS_X86/g' \
        -e 's/linux_x86/tipos_x86/g' \
        -e 's/Linux/TipOS/g' \
        "$f" > "$HS/os_cpu/tipos_x86/$new"
done
echo "os_cpu/tipos_x86: $(ls "$HS/os_cpu/tipos_x86" | wc -l) headers"

# 3b. fontes arch-level escritos para o TipOS (deste repo)
for f in "$REPO"/os_tipos/os_cpu/*.cpp "$REPO"/os_tipos/os_cpu/*.S; do
    [ -e "$f" ] || continue
    cp "$f" "$HS/os_cpu/tipos_x86/"
done

echo "arvore TIPOS pronta em $JDK_SRC"

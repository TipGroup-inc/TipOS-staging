#!/bin/bash
# Prepara um toolchain musl local (sem root) a partir dos .deb do Debian.
# O kernel roda ELF musl estatico (Xorg, HELLO, dash), entao precisamos
# apenas dos headers + libc.a + crt*.o + specs do musl-gcc.
set -euo pipefail

PREFIX="${TIPOS_MUSL_PREFIX:-$HOME/.local/tipos-musl}"
CACHE="${TIPOS_CACHE:-$HOME/.cache/tipos-musl}"
DEBVER="${TIPOS_MUSL_DEBVER:-1.2.6-2}"
BASE="http://deb.debian.org/debian/pool/main/m/musl"

if [ -x "$PREFIX/bin/musl-gcc" ] && [ -f "$PREFIX/lib/libc.a" ]; then
    echo "musl toolchain ja presente: $PREFIX"
    exit 0
fi

mkdir -p "$PREFIX/bin" "$PREFIX/lib" "$PREFIX/include" "$CACHE/root"

for deb in "musl-dev_${DEBVER}_amd64.deb" "musl-tools_${DEBVER}_amd64.deb"; do
    if [ ! -f "$CACHE/$deb" ]; then
        echo "baixando $deb"
        curl -fsSL -o "$CACHE/$deb" "$BASE/$deb"
    fi
    unpack="$CACHE/unpack-${deb%.deb}"
    if [ ! -d "$unpack/usr" ]; then
        mkdir -p "$unpack"
        ( cd "$unpack" && ar x "$CACHE/$deb" && tar xf data.tar.* )
    fi
    cp -a "$unpack/usr/." "$CACHE/root/usr/"
done

cp -a "$CACHE/root/usr/include/x86_64-linux-musl/." "$PREFIX/include/"
cp -a "$CACHE/root/usr/lib/x86_64-linux-musl/." "$PREFIX/lib/"

# Os specs do Debian usam caminhos absolutos /usr/...; reescreve pro prefix local.
sed -e "s|/usr/include/x86_64-linux-musl|$PREFIX/include|g" \
    -e "s|/usr/lib/x86_64-linux-musl|$PREFIX/lib|g" \
    "$CACHE/root/usr/lib/x86_64-linux-musl/musl-gcc.specs" > "$PREFIX/lib/musl-gcc.specs"

cat > "$PREFIX/bin/musl-gcc" <<EOF
#!/bin/sh
exec gcc "\$@" -specs "$PREFIX/lib/musl-gcc.specs"
EOF
chmod +x "$PREFIX/bin/musl-gcc"

echo "musl toolchain pronto: $PREFIX"

#!/bin/sh
# TipOS :: converte o logo (webp) no array XRGB u32 little-endian que o
# kernel desenha no framebuffer no boot.
#
# Requer ImageMagick (magick ou convert) + python3. O arquivo gerado é
# commitado, então o build normal não precisa disso:
#   ./tools/convert-logo.sh
set -e
SRC=${1:-tipOSLogo.webp}
OUT=${2:-OvsbK/src/drivers/logo_384.rgb32}
TMP=$(mktemp "${TMPDIR:-/tmp}/logo.XXXXXX.ppm")
trap 'rm -f "$TMP"' EXIT

if command -v magick >/dev/null 2>&1; then
  magick "$SRC" "$TMP"
elif command -v convert >/dev/null 2>&1; then
  convert "$SRC" "$TMP"
else
  echo "convert-logo: precisa do ImageMagick (magick/convert)" >&2
  exit 1
fi

python3 - "$TMP" "$OUT" <<'PY'
import sys
ppm, out = sys.argv[1], sys.argv[2]
data = open(ppm, "rb").read()
# P6\n<w> <h>\n<max>\n<pixels>
parts = data.split(b"\n", 3)
assert parts[0] == b"P6", "esperava PPM P6"
w, h = map(int, parts[1].split())
pix = parts[3]
assert len(pix) >= w * h * 3
buf = bytearray(w * h * 4)
for i in range(w * h):
    r, g, b = pix[3 * i], pix[3 * i + 1], pix[3 * i + 2]
    v = (r << 16) | (g << 8) | b
    buf[4 * i:4 * i + 4] = v.to_bytes(4, "little")
open(out, "wb").write(buf)
print(f"convert-logo: {w}x{h} -> {out} ({len(buf)} bytes)")
PY

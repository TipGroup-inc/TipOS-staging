import struct
import os
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
src = os.environ.get("XORG_SRC", os.path.join(ROOT, "build", "XORG"))
dst = os.environ.get("XORG_DST", os.path.join(ROOT, "rootfs-extra", "bin", "XORG"))
d = bytearray(open(src, "rb").read())

BASE = 0x40000000
sh_off = d.find(b"/bin/sh\x00")
assert sh_off > 0
sh_va = BASE + sh_off
run_off = 0x131B3D          # nm: RunXkbComp
free_va = 0x24FAE0          # nm: free
text_lo, text_hi = 0x55180, 0x55180 + 0x21512E

# patch 3: "/bin/sh\0" -> "def\0\0\0\0\0" (string sacrificada)
d[sh_off:sh_off + 8] = b"def\x00\x00\x00\x00\x00"

# patch 2: entrada de RunXkbComp -> movabs rax,&"def"; ret
d[run_off:run_off + 11] = b"\x48\xb8" + struct.pack("<Q", sh_va) + b"\xc3"

# patch 4: NOP todo `call free` na faixa de codigo xkb
n = 0
for i in range(text_lo, text_hi - 5):
    if d[i] == 0xE8:
        rel = struct.unpack_from("<i", d, i + 1)[0]
        if i + 5 + rel == free_va and 0x130000 <= i <= 0x160000:
            d[i:i + 5] = b"\x0f\x1f\x44\x00\x00"
            n += 1

open(dst, "wb").write(d)
print(f"sh_off={sh_off:#x} sh_va={sh_va:#x} run_off={run_off:#x} calls_nop={n}")
print(f"bytes iniciais RunXkbComp: {bytes(d[run_off:run_off+12]).hex(' ')}")

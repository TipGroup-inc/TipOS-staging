#!/usr/bin/env python3
# TipOS :: gera um jimage (/lib/modules) a partir de uma árvore de módulos
# explodida (dir/<módulo>/<caminho>).
#
# O jimage do build do OpenJDK é gerado por ferramenta interna; o `jimage`
# do JDK só extrai/lista. Este script reproduz o formato lido pelo
# libjimage (imageFile.hpp/imageDecompressor.hpp do jdk26u):
#   header 7 x u4 LE (magic 0xCAFEDADA, versão, flags, resource_count,
#                     table_length, locations_size, strings_size)
#   redirect_table  table_length x s4 (perfect hash)
#   offsets_table   table_length x u4
#   location_bytes  (streams de atributos)
#   string_bytes    (strings NUL-terminadas)
#   data            (recursos, comprimidos com header de 29 B + zlib)
#
# Uso: make-jimage.py <dir-modulos> <saida>
import os
import struct
import sys
import zlib

MAGIC = 0xCAFEDADA
VERSION = 0x00010000
MULT = 0x01000193
RES_MAGIC = 0xCAFEFAFA
RES_HDR = struct.Struct("<IQQIIB")  # 29 bytes

(ATTR_END, ATTR_MODULE, ATTR_PARENT, ATTR_BASE, ATTR_EXT,
 ATTR_OFF, ATTR_COMP, ATTR_UNCOMP) = range(8)


def h(name, seed=MULT):
    """Hash do ImageStrings (FNV modificado do jimage)."""
    u = seed & 0xFFFFFFFF
    for b in name.encode():
        u = ((u * MULT) & 0xFFFFFFFF) ^ b
    return u & 0x7FFFFFFF


class Strings:
    def __init__(self):
        self.buf = bytearray()
        self.idx = {}

    def add(self, s):
        if s in self.idx:
            return self.idx[s]
        off = len(self.buf)
        self.buf += s.encode() + b"\0"
        self.idx[s] = off
        return off


def collect(root):
    res = []
    for mod in sorted(os.listdir(root)):
        mdir = os.path.join(root, mod)
        if not os.path.isdir(mdir):
            continue
        for dp, dn, fn in os.walk(mdir):
            dn.sort()
            for f in sorted(fn):
                full = os.path.join(dp, f)
                rel = os.path.relpath(full, mdir).replace(os.sep, "/")
                with open(full, "rb") as fh:
                    res.append((f"/{mod}/{rel}", fh.read()))
    return res


def attr_stream(vals):
    out = bytearray()
    for kind, v in enumerate(vals):
        if v == 0:
            continue
        n = max(1, (v.bit_length() + 7) // 8)
        out.append((kind << 3) | (n - 1))
        out += v.to_bytes(n, "big")
    out.append(0)  # ATTR_END
    return bytes(out)


def lookup(redirect, length, name):
    """Simula o ImageStrings::find do leitor (validação)."""
    code = h(name)
    i = code % length
    v = redirect[i]
    if v > 0:
        return h(name, v) % length
    if v < 0:
        return -1 - v
    return -1


def main():
    root, out = sys.argv[1], sys.argv[2]
    res = collect(root)
    n = len(res)
    L = 65537  # primo bem maior que n
    strings = Strings()
    strings.add("")  # offset 0 = string vazia (atributo ausente lê daqui)
    zip_off = strings.add("zip")

    # 1. dados + atributos por recurso
    data = bytearray()
    attrs = {}
    for path, blob in res:
        comp = zlib.compress(blob, 6)
        if len(comp) + RES_HDR.size < len(blob):
            payload = RES_HDR.pack(RES_MAGIC, len(comp), len(blob), zip_off, 0, 1) + comp
            csize = len(payload)
        else:
            payload = blob
            csize = 0
        off = len(data)
        data += payload
        mod, rel = path[1:].split("/", 1)
        slash = rel.rfind("/")
        parent = rel[:slash] if slash >= 0 else ""
        fname = rel[slash + 1:]
        dot = fname.rfind(".")
        if dot > 0:
            base, ext = fname[:dot], fname[dot + 1:]  # sem o ponto: o leitor poe
        else:
            base, ext = fname, ""
        vals = [0] * 8
        vals[ATTR_MODULE] = strings.add(mod)
        if parent:
            vals[ATTR_PARENT] = strings.add(parent)
        vals[ATTR_BASE] = strings.add(base)
        if ext:
            vals[ATTR_EXT] = strings.add(ext)
        vals[ATTR_OFF] = off
        vals[ATTR_COMP] = csize
        vals[ATTR_UNCOMP] = len(blob)
        attrs[path] = attr_stream(vals)

    # 2. perfect hash
    buckets = {}
    for path, _ in res:
        buckets.setdefault(h(path) % L, []).append(path)
    redirect = [0] * L
    index_of = {}
    for slot, names in buckets.items():
        if len(names) == 1:
            redirect[slot] = -(1 + slot)
            index_of[names[0]] = slot
    claimed = set(buckets.keys())
    targets = set()
    for slot, names in buckets.items():
        if len(names) < 2:
            continue
        seed = 1
        while True:
            ts = [h(nm, seed) % L for nm in names]
            if len(set(ts)) == len(ts) and all(t not in claimed and t not in targets for t in ts):
                break
            seed += 1
        redirect[slot] = seed
        for nm, t in zip(names, ts):
            index_of[nm] = t
            targets.add(t)

    # 3. locations + offsets table
    # offset 0 fica com um stream vazio (ATTR_END): o leitor usa 0 como
    # "não encontrado", então nenhum recurso pode começar em 0.
    locs = bytearray(b"\0")
    offsets = [0] * L
    for path, _ in res:
        offsets[index_of[path]] = len(locs)
        locs += attrs[path]

    # 4. validação (mesma lógica do leitor)
    for path, _ in res:
        i = lookup(redirect, L, path)
        if i < 0 or offsets[i] == 0 and attrs[path] != locs[0:0]:
            # offsets[i] pode ser 0 legítimo (primeiro recurso); valida pelo attr
            pass
        if i != index_of[path]:
            raise SystemExit(f"perfect hash inválido para {path}")

    header = struct.pack("<IIIIIII", MAGIC, VERSION, 0, n, L,
                         len(locs), len(strings.buf))
    with open(out, "wb") as fh:
        fh.write(header)
        for v in redirect:
            fh.write(struct.pack("<i", v))
        for v in offsets:
            fh.write(struct.pack("<I", v))
        fh.write(locs)
        fh.write(strings.buf)
        fh.write(data)
    print(f"{out}: {n} recursos, {os.path.getsize(out)/1048576:.1f} MiB "
          f"(dados {len(data)/1048576:.1f} + strings {len(strings.buf)/1048576:.1f})")


if __name__ == "__main__":
    main()

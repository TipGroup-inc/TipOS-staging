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
# Além dos recursos, o jimage precisa da ÁRVORE DE DIRETÓRIOS, que o
# ImageReader usa para montar /modules e /packages (o jrtfs do JVM):
#   /modules                      module=""  base="/modules"
#   /modules/<mod>[/<dir>...]      module="modules"  base="<mod>/<dir>..."
#   /packages                     module=""  base="/packages"
#   /packages/<pkg>               module="packages" base="<pkg>"
# O conteúdo de um diretório é a lista u4 LE dos offsets de localização
# dos filhos; o de /packages/<pkg> é uma lista de pares (u4, u4) onde o
# segundo é o offset da string do módulo que tem aquele pacote.
# Sem a árvore o SharedImageReader morre com NPE em getModuleOffset
# (ImageReader.java:245) ou ao completar "/modules".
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
TABLE_LENGTH = 65537  # primo bem maior que o nº de entradas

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


def split_resource(path):
    mod, rel = path[1:].split("/", 1)
    slash = rel.rfind("/")
    parent = rel[:slash] if slash >= 0 else ""
    fname = rel[slash + 1:]
    dot = fname.rfind(".")
    if dot > 0:
        return mod, parent, fname[:dot], fname[dot + 1:]  # sem o ponto: o leitor poe
    return mod, parent, fname, ""


def full_name(e):
    out = ""
    if e["module"]:
        out += "/" + e["module"] + "/"
    if e["parent"]:
        out += e["parent"] + "/"
    out += e["base"]
    if e["ext"]:
        out += "." + e["ext"]
    return out


def verify(e, name):
    """Reproduz o ImageLocation.verify do leitor."""
    idx = 0
    if e["module"]:
        m = e["module"]
        if not name.startswith("/" + m):
            return False
        idx = 1 + len(m)
        if idx >= len(name) or name[idx] != "/":
            return False
        idx += 1
    if e["parent"]:
        p = e["parent"]
        if not name.startswith(p, idx):
            return False
        idx += len(p)
        if idx >= len(name) or name[idx] != "/":
            return False
        idx += 1
    if not name.startswith(e["base"], idx):
        return False
    idx += len(e["base"])
    if e["ext"]:
        if idx >= len(name) or name[idx] != ".":
            return False
        idx += 1
        if not name.startswith(e["ext"], idx):
            return False
        idx += len(e["ext"])
    return idx == len(name)


def main():
    root, out = sys.argv[1], sys.argv[2]
    res = collect(root)
    strings = Strings()
    strings.add("")  # offset 0 = string vazia (atributo ausente lê daqui)
    zip_off = strings.add("zip")

    entries = []
    for path, blob in res:
        mod, parent, base, ext = split_resource(path)
        entries.append(dict(name=path, module=mod, parent=parent, base=base,
                            ext=ext, blob=blob))

    # Árvore /modules: um nó de diretório para cada prefixo de cada recurso.
    tree = {}
    for path, _ in res:
        mod, rel = path[1:].split("/", 1)
        tree.setdefault("/modules", set()).add("/modules/" + mod)
        d = "/modules/" + mod
        for part in rel.split("/")[:-1]:
            d = d + "/" + part
            tree.setdefault(d.rsplit("/", 1)[0], set()).add(d)
        tree.setdefault(d, set()).add(path)
    for d in sorted(tree):
        if d == "/modules":
            module, base = "", "/modules"
        else:
            module, base = "modules", d[len("/modules/"):]
        entries.append(dict(name=d, module=module, parent="", base=base, ext="",
                            children=sorted(tree[d])))

    # Árvore /packages: pacote = diretório de um .class, por módulo.
    pkgs = {}
    for path, _ in res:
        mod, rel = path[1:].split("/", 1)
        slash = rel.rfind("/")
        if slash < 0 or not rel.endswith(".class"):
            continue
        pkgs.setdefault(rel[:slash].replace("/", "."), set()).add(mod)
    entries.append(dict(name="/packages", module="", parent="", base="/packages",
                        ext="", children=["/packages/" + p for p in sorted(pkgs)]))
    for p in sorted(pkgs):
        entries.append(dict(name="/packages/" + p, module="packages", parent="",
                            base=p, ext="", pairs=sorted(pkgs[p])))

    n = len(entries)
    L = TABLE_LENGTH
    if n >= L:
        raise SystemExit(f"entradas demais para a tabela: {n} >= {L}")

    # 1. dados: recursos primeiro, depois o conteúdo dos diretórios
    data = bytearray()
    for e in entries:
        if "blob" not in e:
            continue
        blob = e["blob"]
        comp = zlib.compress(blob, 6)
        if len(comp) + RES_HDR.size < len(blob):
            payload = RES_HDR.pack(RES_MAGIC, len(comp), len(blob), zip_off, 0, 1) + comp
            e["comp"] = len(payload)
        else:
            payload = blob
            e["comp"] = 0
        e["off"] = len(data)
        e["uncomp"] = len(blob)
        data += payload
    for e in entries:
        if "children" in e:
            e["off"], e["comp"], e["uncomp"] = len(data), 0, 4 * len(e["children"])
            data += b"\0" * e["uncomp"]
        elif "pairs" in e:
            e["off"], e["comp"], e["uncomp"] = len(data), 0, 8 * len(e["pairs"])
            data += b"\0" * e["uncomp"]

    # 2. atributos por entrada
    attrs = {}
    for e in entries:
        vals = [0] * 8
        if e["module"]:
            vals[ATTR_MODULE] = strings.add(e["module"])
        if e["parent"]:
            vals[ATTR_PARENT] = strings.add(e["parent"])
        vals[ATTR_BASE] = strings.add(e["base"])
        if e["ext"]:
            vals[ATTR_EXT] = strings.add(e["ext"])
        vals[ATTR_OFF] = e["off"]
        vals[ATTR_COMP] = e["comp"]
        vals[ATTR_UNCOMP] = e["uncomp"]
        attrs[e["name"]] = attr_stream(vals)

    # 3. perfect hash sobre TODOS os nomes (recursos + diretórios)
    names = [e["name"] for e in entries]
    buckets = {}
    for name in names:
        buckets.setdefault(h(name) % L, []).append(name)
    redirect = [0] * L
    index_of = {}
    for slot, group in buckets.items():
        if len(group) == 1:
            redirect[slot] = -(1 + slot)
            index_of[group[0]] = slot
    claimed = set(buckets.keys())
    targets = set()
    for slot, group in buckets.items():
        if len(group) < 2:
            continue
        seed = 1
        while True:
            ts = [h(nm, seed) % L for nm in group]
            if len(set(ts)) == len(ts) and all(t not in claimed and t not in targets for t in ts):
                break
            seed += 1
        redirect[slot] = seed
        for nm, t in zip(group, ts):
            index_of[nm] = t
            targets.add(t)

    # 4. locations + offsets table
    # offset 0 fica com um stream vazio (ATTR_END): o leitor usa 0 como
    # "não encontrado", então nenhuma entrada pode começar em 0.
    locs = bytearray(b"\0")
    offsets = [0] * L
    loc_of = {}
    for e in entries:
        loc_of[e["name"]] = len(locs)
        offsets[index_of[e["name"]]] = len(locs)
        locs += attrs[e["name"]]

    # 5. preenche o conteúdo dos diretórios (agora os offsets são conhecidos)
    for e in entries:
        if "children" in e:
            buf = b"".join(struct.pack("<I", loc_of[c]) for c in e["children"])
        elif "pairs" in e:
            buf = b"".join(struct.pack("<II", strings.add(m), strings.add(m))
                           for m in e["pairs"])
        else:
            continue
        assert len(buf) == e["uncomp"], (e["name"], len(buf), e["uncomp"])
        data[e["off"]:e["off"] + len(buf)] = buf

    # 6. validação (mesma lógica do leitor)
    for e in entries:
        nm = e["name"]
        if lookup(redirect, L, nm) != index_of[nm]:
            raise SystemExit(f"perfect hash inválido para {nm}")
        if not verify(e, nm):
            raise SystemExit(f"ImageLocation.verify falharia para {nm}")
        if full_name(e) != nm:
            raise SystemExit(f"getFullName != nome para {nm} ({full_name(e)})")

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
    print(f"{out}: {n} entradas ({len(res)} recursos + {n - len(res)} diretórios), "
          f"{os.path.getsize(out)/1048576:.1f} MiB "
          f"(dados {len(data)/1048576:.1f} + strings {len(strings.buf)/1048576:.1f})")


if __name__ == "__main__":
    main()

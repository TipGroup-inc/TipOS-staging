#!/usr/bin/env python3
"""Gera a tabela nome->ponteiro dos simbolos globais linkados estaticamente.

Uso: gen-jni-native-table.py saida.cpp obj1.o obj2.o ...

No link estatico freestanding nao existe dlsym: o NativeLookup do HotSpot
pede o simbolo Java_pkg_Classe_metodo via os::dll_lookup do "process
handle" padrao, e o javaClasses pede JNU_NewStringPlatform, o verifier
pede VerifyClassForMajorVersion etc. A tabela gerada aqui responde todos
os simbolos globais dos objetos do java.base.

Mesma ideia do BataraOS (scripts/gen-jni-native-table.py).
"""
import subprocess
import sys

out = sys.argv[1]
objs = sys.argv[2:]

names = set()
for obj in objs:
    try:
        res = subprocess.run(["nm", "-g", "--defined-only", obj],
                             capture_output=True, text=True, check=False)
    except FileNotFoundError:
        continue
    for line in res.stdout.splitlines():
        parts = line.split()
        if len(parts) >= 3 and parts[1] in ("T", "W"):
            names.add(parts[2])

names = sorted(names)
with open(out, "w") as f:
    f.write("// gerado por scripts/gen-jni-native-table.py -- nao editar\n")
    f.write("#include <stdint.h>\n\n")
    f.write('extern "C" {\n')
    for n in names:
        f.write(f"void {n}();\n")
    f.write("}\n\n")
    f.write("struct TiposJniNative { const char* name; void* fn; };\n")
    f.write('extern "C" const TiposJniNative tipos_jni_natives[] = {\n')
    for n in names:
        f.write(f'  {{ "{n}", (void*)&{n} }},\n')
    f.write("};\n")
    f.write(f'extern "C" const unsigned long tipos_jni_natives_count = {len(names)}UL;\n')

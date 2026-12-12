#!/usr/bin/env python3
# BataraOS :: gera build/hotspot/all-srcs.mk com a lista COMPLETA de fontes
# do libjvm, refletindo make/hotspot/lib/{CompileJvm,JvmFeatures,JvmFlags}.gmk
# para o nosso feature set:
#   compiler1+2, serial+g1+parallel+epsilon, jvmti/services/management/nmt/
#   vm-structs (defaults=1 em macros.hpp);
#   SEM zgc/shenandoah/jfr/jvmci/cds/aot/zero.
# Raizes: share, os/batara, cpu/x86, os_cpu/batara_x86, gensrc (adfiles+jvmti).
import os, sys

HS = os.path.expanduser(sys.argv[1] if len(sys.argv) > 1 else "~/opt/jdk26u/src/hotspot")
GEN = sys.argv[2] if len(sys.argv) > 2 else "build/hotspot/gensrc"
OUT = sys.argv[3] if len(sys.argv) > 3 else "build/hotspot/all-srcs.mk"

EXCLUDE_DIRS = {"adlc", "jvmci", "precompiled", "zero"}
EXCLUDE_PATTERNS = ["jfr", "cds/", "gc/z", "gc/shenandoah", "x86_32", "/zero/"]
EXCLUDE_FILES = {
    "args.cc", "compilerEvent.cpp", "jvmciCodeInstaller_x86.cpp",
    "aotCodeCache.cpp", "classLoaderDataShared.cpp", "classLoaderExt.cpp",
    "systemDictionaryShared.cpp", "trainingData.cpp",
}

def excluded(rel):
    parts = rel.split("/")
    if any(d in EXCLUDE_DIRS for d in parts[:-1]):
        return True
    if os.path.basename(rel) in EXCLUDE_FILES:
        return True
    return any(p in rel for p in EXCLUDE_PATTERNS)

srcs = []
for root in ["share", "os/batara", "cpu/x86", "os_cpu/batara_x86"]:
    base = os.path.join(HS, root)
    for dirpath, dirnames, filenames in os.walk(base):
        dirnames[:] = [d for d in dirnames if d not in EXCLUDE_DIRS]
        for f in sorted(filenames):
            if not f.endswith(".cpp"):
                continue
            rel = os.path.relpath(os.path.join(dirpath, f), HS)
            if not excluded(rel):
                srcs.append(rel)

# sources gerados (adfiles do adlc + jvmtiEnter)
for sub in ["adfiles", "jvmtifiles"]:
    g = os.path.join(GEN, sub)
    if os.path.isdir(g):
        for f in sorted(os.listdir(g)):
            if f.endswith(".cpp"):
                srcs.append(f"gensrc/{sub}/{f}")

srcs.sort()
os.makedirs(os.path.dirname(OUT), exist_ok=True)
with open(OUT, "w") as fh:
    fh.write("# GERADO por scripts/gen-jvm-srcs.py — nao editar a mao\n")
    fh.write("FULLSRCS := \\\n")
    fh.write(" \\\n".join("  " + s for s in srcs))
    fh.write("\n")
print(f"{OUT}: {len(srcs)} fontes")

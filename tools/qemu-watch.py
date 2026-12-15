#!/usr/bin/env python3
# TipOS :: roda o QEMU com o serial num log e mata o processo ASSIM que um
# padrão (regex) aparece na saída, em vez de esperar um timeout fixo.
#
# Uso:
#   tools/qemu-watch.py --log build/X.log --padrao 'desktop no ar' --padrao 'PANIC' -- \
#       qemu-system-x86_64 -boot order=d -cdrom TipOS.iso -m 1024M -no-reboot \
#       -drive file=build/disk-test.img,format=raw,index=0
#
# O harness injeta "-serial file:<log>" e, por padrão, "-display none"
# (use --display para deixar o QEMU abrir janela). Códigos de saída:
#   0 = padrão encontrado (QEMU morto)
#   1 = QEMU terminou sozinho sem casar nenhum padrão
#   2 = limite de segurança estourado
import argparse
import os
import re
import signal
import subprocess
import sys
import time

QEMU = "qemu-system-x86_64"


def parse_args():
    ap = argparse.ArgumentParser(description="Mata o QEMU quando o padrão aparece no log.")
    ap.add_argument("--log", required=True, help="arquivo do serial (criado do zero)")
    ap.add_argument("--padrao", action="append", required=True,
                    help="regex procurada no log (pode repetir)")
    ap.add_argument("--limite", type=float, default=900,
                    help="limite de segurança em segundos (padrão 900)")
    ap.add_argument("--display", action="store_true", help="não passar -display none")
    ap.add_argument("--manter-log", action="store_true", help="não apagar o log antes")
    ap.add_argument("cmd", nargs=argparse.REMAINDER,
                    help="comando do QEMU (após --)")
    return ap.parse_args()


def main():
    a = parse_args()
    cmd = a.cmd
    if cmd and cmd[0] == "--":
        cmd = cmd[1:]
    if not cmd:
        cmd = [QEMU]

    pats = [re.compile(p.encode()) for p in a.padrao]

    if not a.manter_log and os.path.exists(a.log):
        os.unlink(a.log)

    argv = list(cmd) + ["-serial", f"file:{a.log}"]
    if not a.display:
        argv += ["-display", "none"]

    proc = subprocess.Popen(argv)
    inicio = time.time()
    pos = 0
    buf = b""

    def matar():
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()

    try:
        while True:
            if proc.poll() is not None:
                break
            if time.time() - inicio > a.limite:
                matar()
                print(f"qemu-watch: limite de {a.limite:.0f}s estourado", file=sys.stderr)
                return 2
            try:
                with open(a.log, "rb") as fh:
                    fh.seek(pos)
                    novo = fh.read()
                    pos += len(novo)
            except FileNotFoundError:
                novo = b""
            if novo:
                buf += novo
                if len(buf) > 1 << 20:  # mantém só a cauda: o suficiente p/ regex
                    buf = buf[-(1 << 20):]
                for pat in pats:
                    m = pat.search(buf)
                    if m:
                        linha = buf[:m.end()].rsplit(b"\n", 1)[-1]
                        texto = linha.decode(errors="replace").strip()
                        matar()
                        print(f"qemu-watch: casou {pat.pattern.decode()!r}: {texto}")
                        return 0
            time.sleep(0.25)
        return 1
    except KeyboardInterrupt:
        matar()
        return 130
    finally:
        matar()


if __name__ == "__main__":
    sys.exit(main())

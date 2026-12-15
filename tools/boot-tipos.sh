#!/usr/bin/env bash
# TipOS :: sobe o TipOS no QEMU com linhas extras no /etc/init e para assim
# que um padrão aparece no serial (via tools/qemu-watch.py).
#
# Cuida dos tropeços da receita manual:
#   - sempre restaura o /etc/init (trap), mesmo se interrompido;
#   - reconstrói o kernel (o /etc/init entra via include_bytes!);
#   - recria a ISO (o make não vê mudança no etc-init sozinho);
#   - mata o QEMU no padrão em vez de esperar timeout fixo.
#
# Uso:
#   tools/boot-tipos.sh --linha 'java diag/Diag' --padrao 'D:FIM'
#   tools/boot-tipos.sh --linha 'java ...' --log build/x.log
#
# Padrões padrão: 'desktop no ar' e 'PANIC'. Tudo depois de -- vai pro QEMU.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

LOG=build/boot.log
LIMITE=()
PADROES=()
LINHAS=()
QEMU_EXTRA=()

while [ $# -gt 0 ]; do
  case "$1" in
    --padrao) PADROES+=(--padrao "$2"); shift 2 ;;
    --linha) LINHAS+=("$2"); shift 2 ;;
    --limite) LIMITE=(--limite "$2"); shift 2 ;;
    --log) LOG=$2; shift 2 ;;
    --) shift; QEMU_EXTRA=("$@"); break ;;
    *) echo "uso: $0 [--padrao R] [--linha L] [--limite S] [--log ARQ] [-- qemu args]" >&2; exit 2 ;;
  esac
done
if [ ${#PADROES[@]} -eq 0 ]; then
  PADROES=(--padrao 'desktop no ar' --padrao 'PANIC')
fi

INIT=userland-tipos/etc-init
BAK=$(mktemp)
cp "$INIT" "$BAK"
trap 'cp "$BAK" "$INIT"; rm -f "$BAK"' EXIT INT TERM

if [ ${#LINHAS[@]} -gt 0 ]; then
  python3 - "$INIT" "${LINHAS[@]}" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
extra = "".join(l + "\n@delay 100\n" for l in sys.argv[2:])
if "xstart" not in s:
    sys.exit("etc-init sem 'xstart': não sei onde injetar")
open(p, "w").write(s.replace("xstart", extra + "xstart", 1))
PY
fi

make kernel >/dev/null
rm -f TipOS.iso
TMPDIR=$PWD/build/tmp make iso >/dev/null
echo "boot-tipos: ISO pronta, subindo QEMU (log: $LOG)"

# Restaura o etc-init antes de esperar o QEMU (o trap cobre interrupções).
cp "$BAK" "$INIT"

QEMU=(qemu-system-x86_64 -boot order=d -cdrom TipOS.iso -m 1024M -no-reboot
      -drive file=build/disk-test.img,format=raw,index=0)
tools/qemu-watch.py --log "$LOG" "${LIMITE[@]}" "${PADROES[@]}" -- "${QEMU[@]}" "${QEMU_EXTRA[@]}"

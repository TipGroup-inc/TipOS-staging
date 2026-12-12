# Requisitos do desktop (X + fvwm + st) — TipOS / kernel Rust OvsbK

Atualizado em 2026-12-12, depois do carregamento dinâmico de ELF.
Histórico: até então o desktop exigia ~896 MiB porque os ELFs são
linkados em endereços fixos altos (FvwmPager termina em ~0x354908e0).

## Resumo

| Recurso | Mínimo | Recomendado | Por quê |
|---|---|---|---|
| RAM | **~240 MiB** (medido) | **1024 MiB** | O kernel (base 0x08000000 + initramfs de ~72 MiB) precisa caber no GRUB; o desktop em si usa mapeamento dinâmico |
| Vídeo | VESA/VBE linear framebuffer (QEMU `-vga std`) | idem, 1024x768x32 | Xfbdev abre `/dev/fb0` e faz `mmap` |
| Entrada | PS/2 ou evdev (`/dev/input/event0/1`) | idem | Xfbdev com `-mouse evdev -keybd evdev` |
| Disco | opcional para o desktop | idem | o desktop vive no initramfs |

O `Makefile` usa `RUN_RAM ?= 1024M`. Dá pra rodar com 240M, mas a folga
some (veja abaixo).

## Carregamento dinâmico de ELF

Os ELFs do desktop são ET_EXEC em endereços fixos:

```
st           0x20000000   (512 MiB)
xwallpaper   0x31A00000   (~794 MiB)
fvwm         0x32000000   (800 MiB)
FvwmIconMan  0x33000000   (~816 MiB)
FvwmPager    0x35000000   (~853 MiB, termina em 0x354908e0)
dyn slots    0x10000000   (256 MiB)
```

Antes, o kernel dependia do identity map de 1 GB: o vaddr tinha que ser
RAM física. Agora (`paging::ensure_dynamic_range`), quando o segmento cai
acima do limite de RAM real, o loader aloca frames físicos baixos
(`frames.rs`) e mapeia `vaddr → frame` em páginas de 4 KB. Como o espaço
de endereço é único e compartilhado, o kernel e o user enxergam o mesmo
vaddr mapeado igual.

O pool de frames vem de RAM que ninguém mais usa:
- acima do heap do kernel (~202 MiB) até a arena de stacks de kernel (224 MiB);
- a folga baixa entre o fim do X (~8,6 MiB) e 0x02000000 (32 MiB).

Abaixo do limite de RAM o caminho é o de sempre (identity map, sem custo).

## Limiar medido

Boot headless com o log serial (fvwm, módulos, st, xwallpaper):

| `-m` | resultado |
|---|---|
| 230M / 232M | nada no serial: **o GRUB não carrega o kernel** |
| 240M | desktop completo (fvwm + FvwmPager + FvwmIconMan + st + xevtest) |
| 248M / 256M | desktop completo |
| 1024M | desktop completo (caminho identity puro) |

A meta da equipe é 230 MB: faltam ~10 MiB, e o gargalo agora é o GRUB
carregando o kernel em 0x08000000 (128 MiB) + ~72 MiB de imagem. Caminhos
pra fechar: enxugar o initramfs ou reposicionar a base do kernel.
Ver `low-spec-target.md`.

## Como saber se é RAM

O serial é a fonte da verdade:

```bash
make run-test
grep -E 'Fase 4 ~ RAM|desktop no ar|MAP-ENOMEM' build/boot.log
```

- Nada no serial (nem `BK`) = o GRUB não carregou o kernel: RAM baixa demais ou ISO inválida.
- `Fase 4 ~ RAM: ... ~ POUCA!` = abaixo do piso medido.
- `MAP-ENOMEM` = o pool de frames dinâmicos acabou.

Screenshot sem janela gráfica:

```bash
qemu-system-x86_64 -boot order=d -cdrom TipOS.iso -m 240M \
  -display none -monitor unix:/tmp/mon,server,nowait &
sleep 25
echo 'screendump /tmp/shot.ppm' | socat - unix-connect:/tmp/mon
```

## O que NÃO é o problema

- **Config do fvwm**, cores pastel/colorsets e wallpaper: carregam.
- **Fontes/XKB**: os warnings de `scanForPixmap` são ícones PNG que não
  estão no initramfs; não impedem o desktop.

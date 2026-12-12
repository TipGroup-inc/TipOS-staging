# Requisitos do desktop (X + fvwm + st) — TipOS / kernel Rust OvsbK

Atualizado em 2026-12-12, depois do carregamento dinâmico de ELF, da
mudança da base do kernel e do enxugamento do initramfs. Histórico: até
então o desktop exigia ~896 MiB porque os ELFs são linkados em
endereços fixos altos (FvwmPager termina em ~0x354908e0).

## Resumo

| Recurso | Mínimo | Recomendado | Por quê |
|---|---|---|---|
| RAM | **~200 MiB** (medido, com a JVM embutida) | **1024 MiB** | O kernel (base 0x06800000 + initramfs enxuto) precisa caber no GRUB; o desktop usa mapeamento dinâmico |
| Vídeo | VESA/VBE linear framebuffer (QEMU `-vga std`) | idem, 1024x768x32 | Xfbdev abre `/dev/fb0` e faz `mmap` |
| Entrada | PS/2 ou evdev (`/dev/input/event0/1`) | idem | Xfbdev com `-mouse evdev -keybd evdev` |
| Disco | opcional para o desktop | idem | o desktop vive no initramfs |

O `Makefile` usa `RUN_RAM ?= 1024M`. Dá pra rodar com `-m 200M`, mas a
folga some.

## Por que ~200 MiB cabe

Os ELFs do desktop são ET_EXEC em endereços fixos:

```
st           0x20000000   (512 MiB)
xwallpaper   0x31A00000   (~794 MiB)
fvwm         0x32000000   (800 MiB)
FvwmIconMan  0x33000000   (~816 MiB)
FvwmPager    0x35000000   (~853 MiB, termina em 0x354908e0)
dyn slots    0x10000000   (256 MiB)
```

O kernel não precisa que exista RAM física nesses vaddrs: quando um
segmento cai acima do limite de RAM real, o loader aloca frames físicos
baixos (`frames.rs`) e mapeia `vaddr → frame` em páginas de 4 KB
(`paging::ensure_dynamic_range`). Como o espaço de endereço é único e
compartilhado, kernel e user enxergam o mesmo vaddr mapeado igual.

O pool de frames vem de RAM que ninguém mais usa:
- acima das stacks de kernel (0xA0080000) até o limite de RAM;
- a folga baixa entre o fim do X (~8,6 MiB) e 0x02000000 (32 MiB).

Abaixo do limite de RAM o caminho é o de sempre (identity map, sem custo).

## Layout físico atual (2026-12-12)

```
  0x00400000  Xfbdev + brk
  0x02100000  ELFs de teste do OvsbOs (endereços fixos)
  0x03000000  tipsh
  0x04000000  stacks de usuário (4 MB de slots)
  0x04400000  arena anônima (36 MB)
  0x06800000  KERNEL (linker.ld) ~ imagem enxuta + bss + heap
  0x0A000000  stacks de kernel (512 KB) -> frames -> limite de RAM
```

## Limiar medido

Boot headless com o log serial (fvwm, módulos, st, xwallpaper):

| `-m` | resultado |
|---|---|
| 168M / 176M / 192M | nada no serial: **o GRUB não carrega o kernel** |
| 200M | desktop completo (o /bin/jvm de 14 MB embutido custa ~16 MB de piso; sem ele 184M) |
| 208M / 240M / 256M | desktop completo |
| 1024M | desktop completo (caminho identity puro) |

Antes das mudanças de 2026-12-12 o piso era 896 MiB.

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
qemu-system-x86_64 -boot order=d -cdrom TipOS.iso -m 200M \
  -display none -monitor unix:/tmp/mon,server,nowait &
sleep 25
echo 'screendump /tmp/shot.ppm' | socat - unix-connect:/tmp/mon
```

## O que NÃO é o problema

- **Config do fvwm**, cores pastel/colorsets e wallpaper: carregam.
- **Fontes/XKB**: os warnings de `scanForPixmap` são ícones PNG que não
  estão no initramfs; não impedem o desktop.

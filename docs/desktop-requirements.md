# Requisitos do desktop (X + fvwm + st) — TipOS / kernel Rust OvsbK

Documento nascido de um boot de verdade: `make run` subia o kernel, o X
aparecia só com o cursor e uma tela verde/estranha, e o fvwm nunca
desenhava. Não era bug do fvwm nem da config pastel — era **RAM a menos
pro userland**. Investigação em 2026-12-05.

## Resumo (o requisito)

| Recurso | Mínimo | Recomendado | Por quê |
|---|---|---|---|
| RAM | **896 MiB** | **1024 MiB (1 GiB)** | ELFs do desktop têm segmentos `PT_LOAD` em endereços fixos até ~0x354908e0 |
| Vídeo | VESA/VBE linear framebuffer (QEMU `-vga std`) | idem, 1024x768x32 | Xfbdev abre `/dev/fb0` e faz `mmap` |
| Entrada | PS/2 ou evdev (`/dev/input/event0/1`) | idem | Xfbdev com `-mouse evdev -keybd evdev` |
| Disco | opcional para o desktop; `disk.img` ext2 | idem | rootfs/extra; o desktop vive no initramfs |

O `Makefile` já usa `RUN_RAM ?= 1024M` em `run`, `run-curses` e
`run-test`. Se você reduzir a RAM, o desktop quebra do jeito descrito
abaixo.

## O que exatamente quebra

Os binários do desktop foram linkados (no build do OvsbOs) em endereços
fixos e altos, porque o kernel Rust ainda usa **um único PML4 global**
(sem CR3 por processo). Os endereços não colidem entre si, mas exigem RAM
física naquelas faixas:

```
Xfbdev       0x0000000000400000 .. ~0x008a11c0   (~8 MiB)
st           0x0000000020000000 .. 0x20405440    (512 MiB)
xwallpaper   0x0000000031a00000 .. 0x31d004c0
xfocus       0x0000000031400000 .. 0x316ef960
fvwm         0x0000000032000000 .. 0x32516180    (~800 MiB)
FvwmIconMan  0x0000000033000000 .. 0x33462be0
FvwmPager    0x0000000035000000 .. 0x354908e0    (~853 MiB)
```

O kernel mapeia identidade os primeiros 1 GiB e **não consulta o mapa de
memória do Multiboot2** para limitar acessos. Se a máquina tem menos RAM
que o endereço de destino, o loader e o próprio programa escrevem em
memória física inexistente: a escrita é descartada, nada dá exceção e o
processo "some" silenciosamente.

Com `-m 512M`, por exemplo:

- `Xfbdev` (0x400000) sobe → é o cursor do X na tela;
- `xwallpaper` (0x31a00000 ≈ 794 MiB) não carrega → sem papel de parede;
- `fvwm` (0x32000000 = 800 MiB) não carrega → sem barra, sem menu, sem
  decoração;
- `st` (0x20000000 = 512 MiB, exatamente o fim da RAM) não carrega.

Resultado visual: cursor do X sobre a tela do kernel (o test pattern de
barras/gradiente do driver VESA), que é a "tela verde" reportada.

### Limiar medido

Boot headless com o log serial (`Fase 4`, fvwm, FvwmPager, xwallpaper):

| `-m` | fvwm | FvwmPager | xwallpaper |
|---|---|---|---|
| 512M | não | não | não |
| 768M | não | não | não |
| 896M | sim | sim | sim |
| 960M | sim | sim | sim |
| 1024M | sim | sim | sim |

896 MiB é o menor valor testado que comporta o fim do `FvwmPager`
(~0x354908e0). 1024M é a folga confortável e o padrão do Makefile.

## Como saber se é isso (diagnóstico)

O serial é a fonte da verdade; a tela pode enganar.

```bash
make run-test                       # boota headless com 1024M
grep -E 'Fase 4 ~ RAM|fvwm|FvwmPager|xwallpaper' build/boot.log
```

- `Fase 4 ~ RAM: 512 MiB ~ POUCA! ...` → é exatamente este problema.
- `Fase 4 ~ RAM: 1024 MiB ~ ok, cabe o desktop` → RAM ok; se ainda não
  desenhar, o problema é outro (X, xkb, fonte, config do fvwm).
- Sem nenhuma linha `[fvwm]` no log = fvwm não carregou (ou morreu antes
  de logar).
- `xwallpaper: ok, fundo instalado` = X está de pé e aceitando clientes.

Screenshot sem abrir janela gráfica:

```bash
qemu-system-x86_64 -boot order=d -cdrom TipOS.iso -m 512M \
  -display none -monitor unix:/tmp/mon,server,nowait &
sleep 25
echo 'screendump /tmp/shot.ppm' | socat - unix-connect:/tmp/mon
```

Com 512M o `screendump` mostra o test pattern do kernel; com 1024M mostra
as janelas com as cores pastel.

## O que NÃO é o problema

- **Config do fvwm**: ela carrega (o log mostra `FvwmIconMan` e
  `FvwmPager` subindo) quando há RAM.
- **Cores pastel/colorsets**: são aplicadas; só não aparecem se o fvwm
  não carregar.
- **Wallpaper**: `xwallpaper` funciona com RAM suficiente.
- **Fontes/XKB**: os warnings de `scanForPixmap` são por ícones PNG que
  não estão no initramfs; não impedem o desktop.

## Caminhos de correção possíveis (futuro)

1. **Agora:** exigir 1 GiB no QEMU (feito no Makefile) e avisar no serial
   quando a RAM for menor (feito no `kmain`).
2. **Depois:** relinkar o userland em endereços mais baixos (espaço
   compartilhado menor), reduzindo o requisito.
3. **Depois:** CR3 por processo + loader POSIX de verdade, aí os ELFs
   podem ser PIE/ET_DYN e o requisito de RAM some.
4. **Sempre:** ler o mapa de memória do Multiboot2 e recusar carregar um
   segmento acima da RAM disponível, com mensagem clara em vez de
   silêncio.

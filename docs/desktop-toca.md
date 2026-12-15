# Toca Desktop no TipOS

O [Toca](https://github.com/TipGroup-inc/toca-desktop) é o ambiente gráfico
nativo do TipOS: gerenciador de janelas, painel, menu, notificações e apps,
tudo em um processo que fala X11 direto pelo socket (sem libX11). É a
alternativa ao desktop legado `xstart` (Xfbdev + fvwm + xterm).

## Onde está integrado

| Peça | Caminho |
|---|---|
| Binários de entrada | `userland-tipos/build/toca.elf`, `toca-notifica.elf`, `toca-sonda.elf` |
| Embedding no kernel | `OvsbK/build.rs` (env `TIPOS_TOCA*`) e `OvsbK/src/kernel/initramfs.rs` (`/bin/toca`, `/bin/toca-notifica`, `/bin/toca-sonda`) |
| Comando do shell | `tocastart` em `userland-tipos/shell/main.c` |
| Tela de boot | `userland-tipos/shell/splash.h` (gerado por `toca-desktop/tools/gerar_splash.py`) |

O `xstart` continua sendo o desktop padrão do `/etc/init`; o Toca sobe
quando o `etc-init` chama `tocastart` (é assim que se testa hoje: injeta a
linha, builda a ISO e restaura).

## Como compilar

```sh
# no toca-desktop (precisa de zig, Pillow com FreeType e Noto Sans)
make FONTES_NOTO=/caminho/noto
make tipos          # copia os .elf para ../TipOS-staging/userland-tipos/build/

# no TipOS-staging
make kernel && make iso
```

Depois, no boot: `tocastart` no console do tipsh (ou no `/etc/init`).

## Mapa de endereços (importa!)

Os binários são ET_EXEC com endereço fixo:

- `toca` 0x28000000, `toca-notifica` 0x2A000000, `toca-sonda` 0x2B000000.

O layout atual do TipOS deixa a **arena anônima** em `0x06000000`–`0x20000000`
(416 MB) e o kernel em `0x20000000`. A **região de frames** do kernel começa em
`0x2C000000` justamente para não cair em cima do Toca (ver
`frames::add_region` em `OvsbK/src/kernel/main.rs`). Se os binários mudarem de
base, essa região precisa ser revista.

## Patches de kernel do Toca

Os patches de `toca-desktop/integracao/por-branch/` foram escritos contra um
commit antigo do upstream. Nesta árvore (2026-12-15) foram aplicados:

- `kernel-fpu-sse-por-processo` (salva XMM/MXCSR na troca de contexto)
- `kernel-mlfq-envelhecimento-20ms` (E/S não fica 1 s parada)
- `kernel-munmap-parcial`
- `kernel-reboot` (`reboot(2)` para desligar/reiniciar)

Pendentes (conflitam com o nosso código mais novo):

- `kernel-socket-32k` — desempenho (buffer de 32 KB por endpoint; sem ele o
  upload de imagem é lento). Exige a refatoração `Endpoint::reset()` junto,
  senão o buffer grande estoura a stack de kernel de 8 KB.
- `kernel-tmpfs-diretorios` — listagem de `/etc` e `/tmp`, subdiretórios no
  `/tmp`, `rename` e `rmdir`; necessário para o app Arquivos e para gravar com
  diretório.

## Estado

Integração montada (binários embutidos, `tocastart` compilando, splash
gerada); falta o boot de validação do Toca como WM.

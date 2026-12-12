# Alvo de baixo recurso: 10 MHz de CPU e 230 MB de RAM

Meta definida em 2026-12-12: fazer o TipOS rodar mirando uma máquina
retrô de **10 MHz** e **230 MB de RAM**. Atualizado no mesmo dia.

## Gerenciador de tarefas (MLFQ) — feito

`OvsbK/src/kernel/process.rs`:

- 3 níveis de prioridade (0 = mais alta), quantum que dobra por nível
  (10/20/40 ms).
- Processo que esgota o quantum **desce** de nível; que solta a CPU
  cedo (I/O, sleep, bloqueio) **sobe**.
- Envelhecimento: quem espera mais de 1 s é tratado como nível 0, pra
  ninguém morrer de fome.
- Escolha em uma passada O(n) só (sem ordenar fila) e sem alocação: é o
  que importa no alvo de 10 MHz.

Ideias seguintes pro alvo de CPU: reduzir o tick do PIT (1000 Hz hoje),
ligar/desligar as checagens de frame do escalonador por um const de
debug e evitar varredura completa da lista quando possível.

## RAM: carregamento dinâmico de ELF — feito

O loader agora mapeia o vaddr do ELF para frames físicos baixos quando o
endereço cai acima da RAM real (`paging::ensure_dynamic_range` +
`frames.rs`, páginas de 4 KB). Abaixo do limite continua identidade.

Resultado medido: o desktop completo **subiu com 240 MB** (antes pedia
896 MB). Detalhes e limiar em `desktop-requirements.md`.

## 230 MB: faltam ~10 MiB

| `-m` | resultado |
|---|---|
| 230M / 232M | GRUB não carrega o kernel (nada no serial) |
| 240M+ | desktop completo |

O gargalo não é mais o desktop: é o **GRUB** carregando o kernel em
0x08000000 (128 MiB) + ~72 MiB de imagem (initramfs incluso). Caminhos:

1. **Enxugar o initramfs** (tirar assets não usados do kernel.elf) ~
   recupera os ~10 MiB direto.
2. **Reposicionar a base do kernel** (ex.: 112 MiB, reduzindo a arena
   anônima de 48 pra 32 MiB) ~ mexe em linker.ld, boot.asm e muitas
   constantes; mais arriscado.
3. Aceitar 240 MB como piso prático e seguir no alvo de 10 MHz.

## Estado atual

- RAM mínima medida do desktop: **240 MiB** (recomendado 1024 MiB).
- MLFQ no lugar e testado com o desktop completo no QEMU.
- 10 MHz: guia de otimização; o MLFQ é O(n) de escolha e sem alocação.

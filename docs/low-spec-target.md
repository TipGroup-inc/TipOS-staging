# Alvo de baixo recurso: 10 MHz de CPU e 230 MB de RAM

Meta definida em 2026-12-12: fazer o TipOS rodar mirando uma máquina
retrô de **10 MHz** e **230 MB de RAM**. O gerenciador de tarefas novo
(MLFQ) já foi feito; o alvo de RAM está **bloqueado** por um motivo
concreto, explicado abaixo.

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

## 230 MB de RAM — bloqueado

O userland do desktop foi linkado em endereços fixos altos:

```
st           0x20000000   (512 MiB)
xwallpaper   0x31A00000   (~794 MiB)
fvwm         0x32000000   (800 MiB)
FvwmIconMan  0x33000000   (~816 MiB)
FvwmPager    0x35000000   (~853 MiB, termina em 0x354908e0)
dyn slots    0x10000000   (256 MiB)
```

Com 230 MB (0x0E600000) esses endereços não existem em RAM. Medi antes:
com 512/768 MB o fvwm/st nem carregam.

**Por que não dá pra relinkar agora:** os binários `Xfbdev`, `fvwm`, `st`,
`FvwmIconMan`, `FvwmPager`, `xwallpaper` e `xfocus` são ET_EXEC (endereço
fixo). As fontes deles (a árvore `xorg-build/`) não estão no `OvsbOs`
nem no histórico do git dele, nem no restante da máquina — só os dados
(`xorg-data/`) foram vendorizados. Sem fonte, não dá pra mudar o
`-Ttext-segment`.

### Caminhos possíveis quando der

1. **Relinkar o userland** (quando as fontes voltarem): mudar as bases
   pro espaço baixo (< 64 MB), manter o kernel em 128 MB e mover os
   dyn slots pra baixo do limite. Depois ajustar as constantes do kernel
   e o mapa em `docs/desktop-requirements.md`.
2. **Mapeamento não-identidade no MMU**: manter os vaddrs altos e mapear
   as páginas pro físico baixo (o kernel e o user compartilham o mesmo
   espaço de endereço, então quem acessa o vaddr vê a mesma página).
   Exige um alocador de frames físicos e tabelas de página por faixa no
   lugar do identity map de 1 GB — é a "Fase" de paginação de verdade.
3. **Só otimizar o kernel** enquanto isso: o alvo de CPU (10 MHz) segue
   avançando; o desktop continua exigindo ≥ 896 MB.

## Estado atual

- RAM mínima do desktop: **896 MiB** (ver `desktop-requirements.md`).
- MLFQ no lugar e testado com o desktop completo no QEMU.
- 10 MHz: guia de otimização; o MLFQ é O(n) de escolha e sem alocação.

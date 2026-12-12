# Alvo de baixo recurso: 10 MHz de CPU e 230 MB de RAM

Meta definida em 2026-12-12: fazer o TipOS rodar mirando uma máquina
retrô de **10 MHz** e **230 MB de RAM**. Atualizado no mesmo dia.

## Resultado: 230 MB batido com folga

O desktop completo sobe com **200 MiB** de RAM (medido, com a JVM embutida;
184 MiB sem ela), contra os ~896 MiB de antes. A meta de 230 MB está cumprida, kyun~ <3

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

## RAM: o que foi feito

1. **Carregamento dinâmico de ELF** (`paging::ensure_dynamic_range` +
   `frames.rs`): vaddr acima da RAM real é mapeado para frames baixos em
   páginas de 4 KB. O espaço de endereço é único, então vale para user e
   kernel.
2. **Initramfs enxuto**: saíram binários que o boot não usa (egl-test
   19 MB, openbox 7 MB, xevtest/xkeypty/xinfo/ximtest ~4,5 MB). O
   kernel.elf foi de ~70 MB para ~38 MB.
3. **Base do kernel de 0x08000000 para 0x06800000**: arena anônima
   48 → 36 MB e stacks de usuário 16 → 4 MB (slots reusados).
4. **Arena de stacks de kernel de 0x0E000000 para 0x0A000000**: ela era
   o piso real de RAM (em 208 MiB o kernel alocava stack em RAM
   inexistente e explodia).

Limiar medido: 192M não boota (GRUB), **200M sobe o desktop**, 1024M
segue igual. Detalhes em `desktop-requirements.md`.

## Próximos passos possíveis (se quiser descer mais)

- Enxugar mais o initramfs (busybox, ELFs de teste, fontes PCF não usadas).
- Baixar mais a base do kernel (exige reduzir a arena anônima, que usa
  ~20 MB no desktop).
- Reduzir o tick do PIT e o custo por troca de contexto para o alvo de
  10 MHz.

## Estado atual

- RAM mínima medida do desktop: **200 MiB** com a JVM embutida (184 sem; recomendado 1024 MiB).
- MLFQ no lugar e testado com o desktop completo no QEMU.

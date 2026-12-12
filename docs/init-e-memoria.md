# /etc/init e gerenciamento de memória (kernel Rust OvsbK)

Como o TipOS inicializa a userland e como a memória do kernel é
devolvida. Atualizado em 2026-12-12.

## /etc/init

O kernel Rust **só spawna** `/bin/tipsh`. Quem orquestra o boot é o
script `/etc/init`, lido e executado pelo tipsh no `_start` (igual ao
desenho antigo do TipOS, em que o `shell_init` lia o `boot.conf`).
Assim dá pra mudar a sequência de boot sem recompilar nada.

Formato, uma linha por comando:

```
# comentario
@delay N        espera aproximada de N ms (cedendo a CPU)
cmd arg ... &   roda em background (fork)
cmd arg ...     roda sincrono
```

O script padrão do TipOS (`userland-tipos/etc-init`, embutido em
`/etc/init` do initramfs) sobe o desktop:

```
echo /etc/init ~ acordando o desktop fofinho, kyun!
@delay 100
xstart
```

- Sem `/etc/init` o shell só fica no prompt (`tipsh#`).
- Falha de uma linha não mata o script; cada comando segue o fluxo
  normal do `run_command`.
- Com o desktop no ar, o X segura o teclado e o shell fica
  estacionado (sem prompt no framebuffer); se o X morrer, a primeira
  tecla devolve o console.

## Memória: o que era e o que mudou

A arena anônima (`anon.rs`, 0x05000000–0x08000000, 48 MB) serve o
`brk`, o `mmap` anônimo/de arquivo e o memfd. Antes (medido no boot do
desktop) ela chegava ao fim do bump com a tabela de blocos cheia:

```
bump=40.6 MB  vivos=7.1 MB  blocos=256/256
```

Depois das mudanças:

```
bump=20.2 MB  vivos=20.1 MB  blocos=292/2048
```

Ou seja: sem lixo no bump, e a tabela agora tem folga.

O que foi feito:

1. **mmap de leitura é zero-copy.** Um arquivo mapeado sem `PROT_WRITE`
   (fontes, xkb, configs) devolve o próprio endereço do initramfs, que
   já está em RAM identity-mapped. Antes cada mmap copiava o arquivo
   inteiro pra arena e ocupava uma entrada da tabela.
2. **Dono por processo + refcount.** Cada PCB tem um bitset dos blocos
   da arena que referencia (`mem_blocks`). O fork copia o bitset e soma
   +1 ref em cada bloco; `exit`/`execve` soltam os seus. Nunca libera a
   memória de outro processo, e o bloco só volta a ser livre quando o
   último dono sai.
3. **Stacks com slots reaproveitáveis.** As arenas de stack de usuário
   (64 KB) e de kernel (8 KB) usam slots livres em vez de bump puro;
   cada processo morto devolvia o slot. Antes a arena acabava sem aviso.
4. **PCB volta pro heap.** No reap (waitpid) o PCB é liberado e os
   ponteiros de filho que apontavam pra ele são limpos.
5. **brk sem zerar 4 MB de uma vez.** O bloco do brk é reservado sem
   zerar e só a faixa exposta é zerada, conforme o processo cresce.
6. **Tabela de blocos com 2048 entradas** (era 256) e diagnóstico no
   ENOMEM: o serial mostra `[anon] ENOMEM bump=... used=... entries=...`.

## Comando `mem` (tipsh)

Mostra o estado ao vivo da arena:

```
tipsh# mem
arena anonima: bump=20217856 vivos=20140032 blocos=292 (de 2048)
```

- `bump`: bytes andados no espaço da arena desde a base;
- `vivos`: soma dos blocos em uso (o que realmente está reservado);
- `blocos`: entradas usadas na tabela.

Se `bump` crescer sem `vivos` acompanhar, há vazamento. Vem da syscall
nativa `meminfo` (31): `meminfo(out[usize;3])`.

## Notas

- O `brk` dos ELFs carregados por `execve` não consome a arena: ele vive
  logo depois da imagem do ELF, com teto `BRK_MAX` (4 MB).
- `mmap` de memfd e de `/dev/dri` ainda não é contabilizado por dono
  (pools compartilhados): é débito conhecido.
- O `mprotect` é no-op no kernel; um mmap de leitura seguido de
  `mprotect(PROT_WRITE)` e escrita alteraria o initramfs. Não acontece
  no userland atual.

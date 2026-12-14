<!-- moe moe kyun <3 -->
# Plano: espaço de endereço por processo (CR3) + COW

> **Status:** primeira etapa implementada (2026-12-14): PML4/PDP/PD/PT por
> processo em `paging.rs`, troca de CR3 no escalonador, `CLONE_VM`
> compartilhando a PML4 (refcount) e fork com cópia profunda das tabelas.
> Os frames mapeados ainda são compartilhados (a arena anônima herda por
> refcount): **COW e futex por espaço continuam pendentes**.
>
> Verificado com o desktop (`desktop=1 EXC=0`) e com a JVM completa
> (`JNI_CreateJavaVM -> 0`, `Hello` imprime a frase, `EXC=0`).

## Por que

Hoje o OvsbK usa **um único PML4** para tudo ("um só espaço de endereço"). Isso
causou, entre outros:

- heap (brk) de fork siblings zerando memória viva (OopMap do C1 zerado) —
  parcialmente corrigido com `brk_sync`;
- crashes sensíveis ao layout (Xfbdev em `doPolyText` com fonte inválida
  `rdi=0xb`; `st` dereferenciando argumento nulo);
- isolamento zero entre processos.

Com PML4 por processo, cada um tem heap/stack/mmap próprios e esses bugs de
sobreposição somem.

## Estado atual que o plano precisa respeitar

- `fork_current` copia a stack do usuário para um endereço novo e **compartilha
  o heap** (mesmo PML4). O HotSpot usa `fork` como **thread**.
- O kernel é mapeado no mesmo espaço (base `0x16000000` no linker).
- `brk` é por PCB com o grupo sincronizado por `brk_base` (`brk_sync`).
- Futex usa só o endereço como chave.
- Muitas coisas (ELF loader, anon arena, pty, VFS) assumem identidade
  físico=virtual em alguns pontos.

## Passos

1. **Kernel em todas as PML4**: cada processo novo recebe uma PML4 com as
   entradas do kernel (metade alta) compartilhadas; só a metade baixa (user) é
   privada.
2. **create_process/execve**: alocar a PML4 do processo no execve (e no fork).
3. **COW no fork**: marcar as páginas do pai read-only + refcount por frame
   físico; o filho mapeia as mesmas páginas read-only; no #PF de escrita,
   copiar o frame. Reaproveita a infra de frames/anon do `paging.rs`.
4. **Threads de verdade**: o HotSpot precisa de fork compartilhando memória.
   Introduzir um `clone` com flag (CLONE_VM) que compartilhe a PML4 (refcount
   na PML4) em vez de COW. `os::create_thread` passa a usar esse caminho.
5. **Troca de CR3 no context switch** (apenas se a PML4 mudou), com o kernel
   sempre mapeado na PML4 de destino. Cuidado com IRQs no meio da troca.
6. **brk/mmap/anon por processo**: sem a necessidade de regiões disjuntas;
   `brk_sync`/`brk_conflict` viram só invariantes de debug.
7. **Futex por espaço**: chave = (pml4/asid, addr) para endereços iguais em
   espaços diferentes não colidirem.
8. **Sinais/stacks/vfork**: revisar entrega de sinal e a stack de kernel.

## Riscos

- Identidade físico=virtual em pontos do loader e de drivers (FB, DMA).
- IRQ durante troca de CR3 (desligar IRQs na janela).
- TLB: recarregar CR3 basta (flush global); INVLPG só quando preciso.
- `fork` de "thread" do HotSpot: sem CLONE_VM a JVM quebra.

## COW: primeira tentativa (2026-12-14) — não commitada

Implementado e testado em árvore (depois revertido):

- `anon::block_refs(addr)`: refs do bloco que contém o endereço.
- `paging::cow_protect(pml4)`: limpa RW nas PDEs/PTEs da faixa anônima.
- `paging::cow_fault(frame)`: no #PF de escrita, divide o bloco de 2 MB numa
  PT read-only; se `block_refs > 1` copia a página para um frame privado, se
  é o último dono só reabilita a escrita. As cópias são rastreadas por
  espaço (lista em `AS_REFS`) e liberadas no fim da árvore.
- fork: protege as duas árvores depois do `mem_inherit`; `CLONE_VM` não é
  protegido.
- `CR0.WP=1`: para escritas do kernel em memória do user (tid em FS:0x30,
  `read()`, clear_tid, zeroing do brk) passarem pelo COW em vez de irem para
  o frame antigo.

### Resultado

- Desktop: `desktop=1 EXC=0` ✓
- JVM (`jvm java/lang/Hello`): **falha determinística** com `#GP`
  (`vec=13`) em `rip=0x26680e53` dentro do jvm, `rax=0xf000d43af0071c6a`,
  `rcx=0xf000d43af000d43a`, `rdi=rbx=0xd09bfc8` (objeto no heap). Mesmos
  registradores com `WP=0` e com `WP=1`.
- Sem COW a mesma JVM passa (`Hello=1`, `EXC=0`).

### O que aprendemos

- Havia deadlock real: `anon::alloc` zerava o bloco com o lock da tabela na
  mão e o handler do COW consultava o mesmo lock. Zerar fora do lock é o
  certo independente do COW.
- `CR0.WP=1` não foi a causa do crash; a corrupção vem do COW em si.
- Não é flakiness de timing: é determinístico.
- `block_refs` conta donos por PCB, não mapeamentos por espaço: threads e
  filhos já execados inflam o número (copias a mais, nunca a menos).

### Suspeitas / próximo passo

- Falta refcount por frame físico (mapcount) para decidir COW com precisão
  e liberar o frame antigo quando o último mapeamento sai.
- `execve` precisa voltar a faixa anônima ao identidade e soltar os blocos
  antigos; sem isso os refs nunca caem e tudo copia para sempre.
- `CLONE_VM|CLONE_VFORK` (vfork/posix_spawn) deveria COMPARTILHAR o espaço
  (semântica do Linux), não COW.
- Instrumentar o handler (contadores + anel de `(cr2, old, new)` despejado
  no crash) antes da próxima tentativa; e talvez proteger só blocos que
  realmente têm refs >= 2.

## Ordem sugerida

1. Infra: PML4 por processo + troca no switch + CLONE_VM (mantendo COW ausente:
   fork ainda copia stack e compartilha heap via a mesma PML4?). **Não** misturar.
2. COW.
3. Futex por espaço.
4. Remover as gambiarras de região disjunta e rodar o desktop + a JVM com JIT.

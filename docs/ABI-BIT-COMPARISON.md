# Comparação bit a bit: manuais vs TipOS (boot X11)

Este documento registra a comparação dos bits de paginação, auxv e TLS com as
fontes autoritativas, e o estado observado no boot do Xorg. Ele existe para a
equipe não repetir a investigação.

## 1. Código de erro de #PF

O manual Intel define os bits do error code: P (bit 0) indica falta de
tradução porque P=0 em algum nível; U/S (bit 2) descreve a **origem** do
acesso (usuário), não a permissão da página; RSVD (bit 3) indica violação de
bit reservado; I/D (bit 4) indica busca de instrução e só é 1 quando
CR4.PAE=1 com EFER.NXE=1 (ou SMEP).[1]

Valor observado repetidamente no boot: `err=0x14`, `CR2=RIP=0x4005E8ED`.
Bit a bit: P=0, W/R=0, U/S=1, RSVD=0, I/D=1. Pela definição acima, a CPU
falhou a caminhada em uma entrada de nível superior — não é falta de permissão
de usuário, não é NX, não é bit reservado.[1]

## 2. Bits das entradas de paginação

O manual Intel especifica P(0), R/W(1), U/S(2), PS(7) e XD/NX(63); uma
PDPTE que referencia uma PD deve ter PS=0, e o bit 63 só é válido com
EFER.NXE=1.[1]

| Entrada | Valor esperado pelo manual | Valor que o kernel escreve | Valor lido no boot |
|---|---|---|---|
| PML4E/PDPTE → próxima tabela | `...007` (P\|RW\|US, PS=0) | `0x07` | `0x01A3FE68` (P=0) e depois `0xF000E2C3` (P=1, US=0, PS=1) |
| PDE → 2 MB huge page | `...087` (P\|RW\|US\|PS) | `0x87` | inconsistente entre rodadas |
| PTE 4 KB | `...007` | `0x07` | normalizada pelo handler |

O valor lido em `PDPT[1]` não é o que o código escreve. A instrumentação do
buddy mostrou `LISTADD`/`LISTREM`/`ALLOC` no frame físico da tabela e um
ponteiro de metadados (`0x01A3FE68`) gravado no offset +8 — exatamente a
entrada 1. Ou seja, a falha está na **propriedade do frame da tabela**, não na
codificação dos bits.

## 3. Registradores de controle

O kernel liga CR4.PAE (bit 5), OSFXSR (9), OSXMMEXCPT (10) e EFER.LME (8),
EFER.NXE (11) e EFER.SCE (0). Isso é compatível com a condição exigida para
o bit I/D do #PF e com o uso do bit NX.[1] Não há divergência de bits aqui.

## 4. Pilha inicial e auxv (SysV AMD64 ABI / musl)

A ABI exige, do endereço baixo para o alto: `argc`, `argv[]`, NULL, `envp[]`,
NULL, `auxv[]`, com `AT_NULL` terminando o vetor.[2] O `setup_linux_user_stack`
do TipOS segue essa ordem após a correção dos terminadores.

Números da ABI: AT_NULL=0, AT_PHDR=3, AT_PHENT=4, AT_PHNUM=5, AT_PAGESZ=6,
AT_BASE=7, AT_UID=11, AT_EUID=12, AT_GID=13, AT_EGID=14, AT_SECURE=23,
AT_RANDOM=25.[2][7] O kernel escrevia `AT_RANDOM` com o tipo **15**
(`AT_PLATFORM`), e não os tipos 11–14. O musl monta `aux[]` varrendo o vetor e
chama `__init_ssp((void *)aux[AT_RANDOM])`; sem o tipo 25 a semente do canary
não é entregue.[6][7] O tipo 25 foi corrigido; os tipos 11–14 seguem ausentes.

O `__init_tp()` do musl chama `__set_thread_area()` → `arch_prctl(ARCH_SET_FS,
TP_ADJ(p))`, com `ARCH_SET_FS = 0x1002`; o kernel já trata 0x1002 e salva o
`fs_base` no PCB.[3][5]

## 5. Conclusão da comparação

Os bits de #PF, CR4/EFER, auxv (exceto 11–14, agora corrigido o 25), ordem da
pilha e ABI de `clone` estão de acordo com os manuais. A única divergência
material e ainda aberta é o **conteúdo da entrada PDPT[1] na tabela viva**:
ela muda para um valor que o código de paginação nunca escreve. Isso é um
problema de alocação/propriedade de frames de tabela, não um bit de
permissão, NX, canary, locale, socket, sinal ou TLS.

Sources:
[1] https://www.intel.com/content/dam/www/public/us/en/documents/manuals/64-ia-32-architectures-software-developer-vol-3a-part-1-manual.pdf — Intel SDM Vol 3A
[2] https://cs61.seas.harvard.edu/site/pdf/x86-64-abi-20210928.pdf — SysV AMD64 ABI
[3] https://git.musl-libc.org/cgit/musl/plain/src/env/__init_tls.c — musl __init_tls
[5] https://git.musl-libc.org/cgit/musl/plain/src/thread/x86_64/clone.s — musl clone.s
[6] https://git.musl-libc.org/cgit/musl/tree/src/env/__libc_start_main.c — musl __libc_start_main
[7] https://github.com/mikecubed/m3OS/blob/main/docs/12-posix-compatibility-layer.md — auxv tags needed by musl

## 6. AT_BASE escrito pelo kernel vs. lido pelo musl

Desmontagem do `_start_c` do Xorg (offset `0x5E903`): o registrador `RDI`
usado como base de relocação vem de `aux[7]` (`AT_BASE`); se for zero, o
código calcula a base por `AT_PHDR`/`_DYNAMIC` e passa a ler endereços de
link-time baixos — que é onde ocorre o `#PF` (`CR2=0x283A0`).

Instrumentação do `execve` confirmou que o kernel grava a pilha corretamente:

```
[auxdump] base=0x40000000 phdr=0x40000040 argc=0x00000006 envc=0x00000006
+0x78=0x00000019 (AT_RANDOM)  +0x88=0x00000007  +0x90=0x40000000 (AT_BASE)
[execve] ok: /bin/XORG newrsp=0x01A2FE68 frame18=0x01A2FE68
```

No `#PF` (PID 2, `RIP=0x4005EA29`) o `RDI` é zero e o valor lido da pilha
não bate com o que o kernel escreveu. Portanto a suspeita remanescente não é
o conteúdo do auxv nem a ausência do tipo 25: é a **coerência entre o
endereço virtual usado pelo usuário e o frame físico escrito pelo kernel**
no mapeamento da pilha do `execve`. A correção de `AT_RANDOM=25` e a
marcação U/S por PTE de 4 KB estão mantidas; esta última inconsistência
continua aberta.

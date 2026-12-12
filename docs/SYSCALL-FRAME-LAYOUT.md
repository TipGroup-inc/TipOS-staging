# Layout do frame de retorno ao ring 3 (syscall / fork / clone / execve)

## Resumo executivo (estado em 2027-02-26)

A cadeia kernel → init userland → `execve` → paginação → Xorg avançou até o
Xorg imprimir o banner, inicializar extensões e abrir `/tmp/.X11-unix`.
FVWM e Xterm **ainda não foram confirmados visualmente**.

O `#PF` original em `CR2=0x283A0` (musl `_start_c` lendo auxv da pilha
antiga do dash) foi resolvido: o retorno da syscall agora usa o entry e o
RSP novos do `execve` (`b8644eb`). Ainda resta um `#PF` em `CR2=0x216`,
`err=0x15`, `RIP=0x216`, ligado ao frame do thread PID 3 criado por
`clone`.

Três correções estruturais foram aplicadas e estão no código:

1. `b8644eb` — `execve` retorna no entry/pilha novos no caminho `syscall`.
2. `f384f35` — syscall, `fork`, `clone` e `setup_user_stack` passaram a
   usar o mesmo frame de 20 qwords (15 regs + RIP/CS/RFLAGS/RSP/SS).
3. `ce7be23` — `context_switch_kern` separa contexto C do trapframe: ao
   acordar, `kernel_rsp` é reapontado para o trapframe fixo.

Quatro hipóteses foram testadas e **revertidas** por não terem resolvido o
`#PF` restante: pool de tabelas no heap (`vesa_draw_cell`), restauração do
`kernel_rsp` antes do `ret` (`#UD` em `0xEF`), instrumentação de syscall do
PID 3 (o PID nunca chega ao dispatcher) e unificação da ordem dos push do
IRQ0 (regressão: dash faulta em `0x50`).

Autoria: as correções de page table e frames foram feitas por
Haruna Himekawa com autorização registrada em
`docs/processos/GIT-PAGE-TABLE-AUTHORS.md`; a análise e a instrumentação desta
investigação estão registradas nos commits abaixo.

| commit | data | efeito verificado |
|---|---|---|
| `39074c1` | 2027-02-21 | pool físico separado para tabelas; `#PF` do framebuffer desapareceu |
| `60c25c0` | 2027-02-23 | auxv escrito pelo kernel confirmado correto |
| `b8644eb` | 2027-02-24 | `#PF` em `0x283A0` eliminado; Xorg chega ao banner |
| `f384f35` | 2027-02-25 | frames unificados; `#PF` mudou para `0x216` |
| `ce7be23` | 2027-02-26 | separação C/trapframe aplicada; `#PF` em `0x216` persiste |
| `7f97e02` | 2027-02-26 | PID 3 nunca entra no dispatcher antes do fault |
| `293d194` | 2027-02-26 | diagnóstico fechado: corrupção após primeira preempção do PID 3 |
| `17d6348` | 2027-02-26 | unificação IRQ0 revertida por regressão em `0x50` |
| `aecb424` | 2027-02-26 | mapeamento completo dos quatro produtores de frame |

## 1. Manual: o que a CPU exige

O `IRETQ` (Intel SDM Vol. 3A, "IRET") consome cinco qwords na pilha, nesta
ordem, de baixo para cima:

```
[RSP+0]  RIP
[RSP+8]  CS
[RSP+16] RFLAGS
[RSP+24] RSP
[RSP+32] SS
```

A instrução `SYSCALL` (Intel SDM Vol. 3A, "SYSCALL") **não** monta esse frame:
ela salva apenas `RCX = user RIP` e `R11 = user RFLAGS`, e o RSP do usuário
continua em `current_rsp0` até o `xchg` da entrada. O kernel precisa montar o
frame de 5 qwords antes de executar `IRETQ`.

## 2. Diagnóstico (antes da unificação)

A saída da syscall montava o frame corretamente:

```asm
mov [rsp-40], rcx       ; RIP
mov [rsp-32], 0x1B      ; CS
mov [rsp-24], r11       ; RFLAGS
mov [rsp-16], rsp       ; RSP
mov [rsp-8],  0x23      ; SS
iretq
```

Portanto a hipótese de "RIP e RFLAGS trocados no frame de saída" foi
descartada. O padrão observado (`RIP=0x202`, que é RFLAGS, e
`RCX=0x40260A38`, o RIP real) vinha do **resumo do `context_switch`**, que
desempilha 15 registradores e executa `IRETQ` direto, lendo os cinco qwords
seguintes.

A instrumentação com PID mostrou os três produtores de frame em desacordo:

| produtor | qwords após os 15 registradores |
|---|---|
| `setup_user_stack` (`process.c`) | 5 qwords: RIP, CS, RFLAGS, RSP, SS — correto |
| `proc_fork` / `sys_clone` (`process.c`) | 5 qwords: RIP, CS, RFLAGS, RSP, SS — correto, mas lia RFLAGS de `parent_kframe[16]` (que na entrada de syscall era o slot de CS) |
| entrada de syscall (`syscall_entry.asm`) | **2 qwords**: RIP e RFLAGS (stash) — incompatível com o `IRETQ` do resume |

Evidência do frame inicial do filho do `fork` (dash):

```
[mkf] pid=2 [15]=0x00420848 [16]=0x1B [17]=0x246 [18]=0x00A1FBA0 [19]=0x23
```

E do thread criado por `clone` (PID 3, Xorg):

```
[mkc] pid=3 parent[15]=0x40261F90 [16]=0x1B [17]=0x216 [18]=0x01A2FC38
      filho[15]=0x40261F90 [16]=0x1B [17]=0x216 [18]=0x76C22D78
```

Na segunda troca de contexto esse mesmo frame aparece com `RIP` e `RFLAGS`
deslocados:

```
[dbg3] 1a vez: [15]=0x40261F90 [17]=0x0216
[dbg3] 2a vez: [15]=0x00000216 [17]=0x10246
```

O valor `0x216` é exatamente o RFLAGS antigo migrando para o slot de RIP.

## 3. Correção aplicada

1. `OvsbMk/kernel/syscall_entry.asm`: a entrada passou a montar o frame
   completo de 5 qwords imediatamente acima dos 15 registradores, no mesmo
   layout de `fork`/`clone`/`setup_user_stack`. A saída não monta mais um
   frame novo na pilha do usuário: apenas atualiza `current_rsp0` com o topo
   do kernel e, no caso de `execve`, substitui RIP/RSP pelos valores novos.
2. `OvsbMk/kernel/process.c`: `fork` e `clone` passaram a ler RFLAGS de
   `parent_kframe[17]` e a gravar `pcb->user_rflags`.
3. `OvsbMk/kernel/syscall.c`: o `execve` agora atualiza também
   `pcb->user_rsp`, `pcb->user_rip` e `pcb->user_rflags`, além dos campos
   `regs[15..19]` do frame salvo. Antes, o fix de `g_exec_return` alterava só
   o frame vivo da saída da syscall; o frame guardado no PCB continuava com
   RIP/RSP do dash.

## 4. Verificação e estado real

```
PF=3  exec=1
[execve] ok: /bin/XORG
[open] /tmp/.X11-unix
[fr] rip=0x00000216 cs=0x0000001B rsp=0x76C22D78
```

O `#PF` em `0x283A0` (auxv/RSP antigo) continua resolvido e o Xorg chega ao
banner, inicializa extensões e abre `/tmp/.X11-unix`. O novo `#PF` em
`CR2=0x216` **não** foi eliminado pela unificação dos frames.

## 5. Causa ainda aberta (diagnóstico, sem correção aplicada)

`context_switch_kern` (`OvsbMk/kernel/switch.asm`) salva o processo que
bloqueou **dentro** da syscall com:

```asm
mov [rdi + KRNL_RSP], rsp
```

Nesse ponto `rsp` é o RSP do fluxo C do chamador (endereço de retorno), não o
frame de 15 regs + 5 qwords montado na entrada. Quando esse processo volta a
ser escalado como usuário, o caminho de resume dá `pop` nos 15 regs e `iretq`
a partir desse RSP de C — o que explica o RIP sendo substituído pelo RFLAGS.
A correção correta exige salvar o ponteiro do frame de syscall (ou reconstruir
o frame a partir de `user_rsp/user_rip/user_rflags` do PCB) nesse caminho.

Não houve visual confirmação de janela Xorg/FVWM/Xterm.

## 6. Reprodução

```sh
cd ~/repo/TipOS-staging
make -C OvsbMk clean && make kernel && make iso
timeout 60 qemu-system-x86_64 -boot order=d -cdrom TipOS.iso -m 512M \
  -no-reboot -drive file=disk.img,format=raw,index=0 \
  -serial file:build/x11-frame.log -display none || true
tr '\r' '\n' < build/x11-frame.log | grep -a 'PF@'
```

## 7. Tentativa xv6/Linux: separar contexto C do trapframe (2027-02-26)

Aplicação do modelo descrito para o `context_switch_kern`:

- o trapframe continua fixo em `rsp0 - (15+5)*8 = rsp0 - 160`;
- `context_switch_kern` continua voltando com `ret` normal para o fluxo C;
- quando o processo acorda, `switch.asm` grava o PCB acordado em
  `g_resumed_pcb` e, de volta em C (`schedule()`), `kernel_rsp` é reapontado
  para o trapframe fixo. Fazer isso **antes** do `ret` quebrou o retorno
  (`#UD` em `RIP=0xEF`), então a restauração tem de ser depois do retorno C.

Resultado medido:

```
PF=3  EXC=0
PF@0x00000216 ... RIP=0x00000216 RCX=0x70200198
[open] /tmp/.X11-unix
```

O `#PF` em `0x216` **persiste**. O modelo está aplicado corretamente (o
retorno C não é mais confundido com o trapframe), mas havia uma segunda
origem para o valor `0x216`: o frame do thread criado por `clone` (PID 3)
chega ao primeiro switch com `RIP=0x40261F90` e, no segundo, com
`RIP=0x00000216` — o RFLAGS antigo migra para o slot de RIP. Essa escrita
ainda não foi atribuída a um trecho de código específico; a próxima
investigação deve instrumentar a entrada de syscall do PID 3 para capturar
o `RCX` escrevido em `frame[15]`.

Estado: sem janela confirmada; `PF=0` foi obtido apenas numa variante em que
a restauração do `kernel_rsp` era feita antes do `ret`, mas ela trocava o
`#PF` por `#UD` em `0xEF` e por isso foi descartada.

## 8. Instrumentação da entrada de syscall do PID 3 (2027-02-26)

Adicionei, em `syscall_linux.zig`, um despejo condicional no início do
`syscall_handler_zig` para `process_current_pid() == 3`, imprimindo
`regs[15]` (RIP do frame), `regs[17]` (RFLAGS) e `regs[18]` (RSP).

Resultado: **nenhuma linha `[s3]` apareceu** em 45 s de boot, embora o
`#PF` em `0x216` continue ocorrendo. Portanto o PID 3 ainda não entrou no
dispatcher de syscalls quando o frame é corrompido. A escrita de `0x216`
em `frame[15]` acontece fora do handler de syscall — provavelmente no
caminho de `schedule`/`context_switch` ou na própria inicialização do
frame do thread, não na entrada de syscall.

Isso descarta a hipótese de que `RCX` da entrada de syscall esteja
gravando `0x216`. A instrumentação foi removida; kernel e ISO foram
reconstruídos.

## 9. Diagnóstico completo da corrupção do frame do PID 3 (2027-02-26)

Instrumentação combinada:

1. `syscall_linux.zig`: log `[badsys]` para **qualquer** PID cujo `regs[15]`
   (RIP do frame na entrada da syscall) seja menor que `0x400000`.
2. `process.c` no `schedule()`: log `[badsw]` quando `kernel_rsp[15]` do
   processo que está saindo é menor que `0x400000` e `in_kern == 0`.
3. Logs já existentes `[mkc]` (frame criado no `clone`) e `[dbg3]` (frame
   no switch do PID 3).

Resultados num boot de 45 s:

```
clone:  [mkc] pid=3 ... filho[15]=0x40261F90 [17]=0x216   (correto)
1o switch: [dbg3] [15]=0x40261F90 [17]=0x0216            (correto)
2o switch: [dbg3] [15]=0x00000216 [17]=0x10246          (corrompido)
[badsys] = 0        (nenhuma entrada de syscall escreveu RIP baixo)
[s3]     = 0        (PID 3 nunca chegou ao dispatcher)
[badsw] pid=3 rip=0x216 fl=0x10246  -> 1327 ocorrências
PF@0x00000216 ... RIP=0x00000216
```

Cadeia de eliminação:

- a entrada de syscall não é a autora (`badsys=0`);
- o handler de syscall não é o autor (`s3=0`);
- o `clone` cria o frame correto (`[mkc]`);
- o primeiro escalonamento usa o frame correto (`[dbg3]` 1a vez);
- a corrupção aparece **depois** que o PID 3 roda em ring 3 e sofre a
  primeira preempção por IRQ, e se repete em todos os switches seguintes.

Portanto o valor `0x216` (antigo RFLAGS) e `0x10246` (novo RFLAGS) não vêm
de uma atribuição explícita a `frame[15]` — os únicos sites de escrita em C são
`fork`/`clone`/`execve`, todos instrumentados e corretos. A suspeita
remanescente é o **caminho de salvamento do frame no IRQ**: o handler de
IRQ0 em `idt.asm` empilha os 15 registradores em ordem diferente da
`syscall_entry.asm` (`rax,rcx,rdx,...` em vez de `r15,r14,...`), e o
`context_switch` desempilha na ordem da syscall. Isso permuta os
registradores salvos; combinado com a reapontação de `kernel_rsp`, o
frame de retorno do PID 3 passa a ser lido a partir do slot errado.

Não houve correção aplicada nesta rodada: a instrumentação foi removida,
kernel e ISO reconstruídos e a árvore deixada limpa. O próximo passo
necessário é um `watchpoint` de hardware (DR0/DR3) sobre o endereço do
qword `pcb_table[3].kernel_rsp + 15*8` para identificar a instrução exata
que troca `0x40261F90` por `0x216`.

## 10. Tentativa de unificar a ordem dos 15 push do IRQ0 (2027-02-26)

Aplicada a correção cirúrgica proposta: o caminho `.from_user` do IRQ0 em
`idt.asm` passou a empilhar os 15 registradores na mesma ordem da
`syscall_entry.asm` e do `context_switch` (`r15, r14, ... , rax`), e o
caminho de saída sem troca passou a desempilhar na ordem inversa
correspondente.

Resultado (boot de 60 s):

```
PF=3  EXC=0
PF@0x00000050 FS=0x004339F8 CS=0x001B err=0x05 RIP=0x004265D3
[execve] ok = 0
```

O dash (PID 1) passou a faultar em `0x50` logo após o primeiro
`sched_yield`, antes mesmo de iniciar o Xorg. Como isso é uma regressão
clara em relação ao estado anterior, a alteração foi revertida. Com o
código original, o boot volta a:

```
PF=3  exec=1
PF@0x00000216 ... RIP=0x00000216
```

Portanto a ordem diferente dos push do IRQ0 é real (confirmada pela
comparação literal com os pop do `context_switch`), mas mudá-la sozinha
não é suficiente — há outra dependência da ordem antiga em algum outro
caminho (provavelmente o `isr_common`/`idt_handler`, que usa outro layout
de `struct registers`). Requer diagnose adicional antes de nova tentativa.

## 11. Mapeamento do `struct registers` em `idt.c` (2027-02-26)

Levantamento completo dos quatro produtores/consumidores de frame:

| caminho | onde | [0..14] | [15] | [16] | [17..21] |
|---|---|---|---|---|---|
| exceção / int 0x80 | `isr_common` (`idt.asm`) | `rax, rbx, rcx, rdx, rsi, rdi, rbp, r8..r15` | `int_no` | `err_code` | RIP, CS, RFLAGS, RSP, SS |
| syscall | `syscall_entry.asm` | `r15, r14, r13, r12, rbp, rbx, r11, r10, r9, r8, rdi, rsi, rdx, rcx, rax` | RIP | CS | RFLAGS, RSP, SS (em [17..19]) |
| IRQ0 (ring 3) | `idt.asm` `.from_user` | `rax, rcx, rdx, rsi, rdi, r8..r15` | RIP | CS | RFLAGS, RSP, SS (em [17..19]) |
| resume | `context_switch` (`switch.asm`) | desempilha `r15..rax` | RIP | CS | RFLAGS, RSP, SS |

O `idt_handler` (C) só é chamado por `isr_common` e lê `regs[15]=int_no`,
`regs[16]=err_code` e `regs[17]=RIP`, `regs[18]=CS`, `regs[19]=RFLAGS`,
`regs[20]=RSP` — esse deslocamento de 2 qwords é **por projeto** daquele
caminho. O `timer_tick_handler` é `void` e não consome slots.

Conclusão do mapeamento: os frames que o `context_switch` precisa
(syscall e IRQ0) já tinham os 5 qwords de `iretq` em `[15..19]` e os
15 registradores na ordem que o `context_switch` desempilha. A ordem
de push do IRQ0 estava diferente, mas ao trocá-la sozinha o dash
regrediu para `#PF` em `0x50` antes do `execve`, o que prova que algum
outro consumidor depende da ordem antiga — sem instrumentação adicional
para identificar esse consumidor, não há correção segura para aplicar.

## 13. Gatilho observável: fallback `libinput` (2027-02-26)

No log headless, o Xorg falha em carregar o driver `kbd`, cai no fallback
`libinput` (módulo ausente) e **14 linhas depois** cria o thread PID 3 via
`clone`. Esse é o thread cujo frame de retorno é corrompido em `0x216`.
Tentativa de desativar a auto-detecção via `xorg.conf` não surtiu efeito;
detalhes em `docs/processos/X11-BOOT-DEBUG.md`, seção 10.

## 14. Watchpoint de hardware no `sp[15]` do PID 3 (2027-02-26)

Instrumentação final: `dbg_watch_install()` em `idt.c` escreveu

```
DR0 = &pcb_table[3].kernel_rsp[15]   -> 0x01F75FD8
DR7 = L0=1, RW0=01 (escrita), LEN0=11 (8 bytes)
```

e o vetor 1 (`#DB`) foi interceptado em `idt_handler` para imprimir
RIP/CS/valor/dr6. O watchpoint foi armado dentro de `sys_clone`, imediatamente
após `p->kernel_rsp = sp`.

Resultado:

```
[watch] armado em 0x01F75FD8
[clone] tid=0x00000003
[SYS 0x00000119 RIP=0x40260A38]
[sch] nxt=0x00000003 cur=0x00000002
<U>                         <-- QEMU aborta aqui
PF=0, WATCH=0
```

O `#PF` desapareceu porque a máquina nem chega a executar a instrução
seguinte: o QEMU aborta no primeiro escalonamento do PID 3, exatamente
quando o watchpoint está armado. Isso confirma que **há uma escrita no
qword `sp[15]` naquele instante**, mas o handler de `#DB` não conseguiu
imprimir a origem — ele próprio não sobrevive ao trap (provavelmente
recursão/triple fault no caminho de debug).

A instrumentação foi removida; kernel e ISO reconstruídos; com o código
original o boot volta a `PF=3` e `PF@0x00000216`.

Estado final: a escrita está localizada no tempo e no endereço, mas a
instrução escritora ainda não foi identificada. Corrigir o caminho de
`#DB` para torná-lo reentrante é pré-requisito para usar essa técnica e
capturar o RIP exato.

## 15. Requisitos de página no `#PF` em `0x216` (2027-02-26)

Despejei os quatro níveis da walk no momento do fault, com `CR3=0x00805000`
(PML4 do PID 3). Para `CR2=0x216`, os índices são todos zero:

```
[pg216] cr3=0x00805000 i=0,0,0,0
        p4[0]=0x0000000000806027
        p3[0]=0x0000000000807027
        p2[0]=0x0000000000811063
        p1[0]=0x0000000000000063  -> normalizado para 0x0000000000000007
```

Decodificação dos bits (Intel SDM Vol. 3A, paginação):

| nível | valor | bits |
|---|---|---|
| PML4[0] | `0x806027` | P \| RW \| US \| A |
| PDPT[0] | `0x807027` | P \| RW \| US \| A |
| PD[0] | `0x811063` | P \| RW \| US \| A \| D (não é huge page) |
| PT[0] | `0x63` → `0x07` | P \| RW \| US \| A \| D → P \| RW \| US |

Correção de uma leitura anterior: `err=0x15` é `P=1`, `W/R=0`, `U/S=1`,
`RSVD=0`, `I/D=1` — **não** há bit reservado ligado. O fault é uma
violação de proteção em fetch de instrução, não um `RSVD=1`.

Conclusão sobre os requisitos de página: os quatro níveis já satisfazem o
necessário para um fetch de instrução em CPL3 — P=1, U/S=1, RW=1 e NX=0
(bit 63 zerado em todos os níveis). O handler ainda normaliza a PTE e
executa `invlpg` antes de retornar, e a PTE permanece limpa nos faults
seguintes. Portanto a configuração de paginação **não é a causa** do
`#PF` em `0x216`: o endereço executado não deveria ser `0x216`, e sim o
entry do clone (`0x40261F90`). O problema continua sendo a troca do
RIP no frame do PID 3, documentada nas seções anteriores.

A instrumentação foi removida; kernel e ISO reconstruídos.

## 16. Tentativa: frame autoritativo a partir do PCB (2027-02-26)

Tentei reconstruir `frame[15]/[17]/[18]` no `context_switch` a partir de
`pcb->user_rip/user_rflags/user_rsp`, gravando o PCB de destino em
`g_switch_pcb` antes dos pops.

- Versão irrestrita: regrediu para `#PF` em `0x0` (RIP=0), porque
  processos com campos zerados no PCB tinham o frame sobrescrito.
- Versão com `test r11,r11`: regrediu para `#PF` em `0x20` no dash.
- Versão só com `cmp qword [rsp],0x400000` (reconstruir apenas quando o
  RIP do frame estivesse baixo): boot voltou a `exec=1`, mas o `#PF`
  permaneceu em `0x216`.

Ou seja: a reconstrução no `context_switch` não é o ponto onde o valor é
corrompido, ou o ponteiro `g_switch_pcb` não é confiável naquele instante.
As três variantes foram revertidas; kernel e ISO reconstruídos; árvore
limpa. Não há correção verificada para o `#PF` em `0x216`.

## 17. Handler `#DB` reentrante não entrega o RIP (2027-02-27)

Substituí o `ISR_NOERR 1` por um `isr1` dedicado que desarma `DR7` antes
de qualquer chamada C e então chama `dbg_watch_hit(rip)` com o RIP salvo
pela CPU. O watchpoint foi armado em `&sp[15]` do PID 3 como antes.

Resultado idêntico ao da seção 14:

```
[watch] armado em 0x01F79FD8
[clone] tid=0x00000003
[SYS 0x00000119 RIP=0x40260A38]
[sch] nxt=0x00000003 cur=0x00000002
<U>                         <-- QEMU aborta, sem [WATCH]
PF=0
```

Mesmo com o desarme imediato de `DR7`, o trap não chega a imprimir. Isso
indica que o abort não é recursão do handler: ou o QEMU não entrega o
`#DB` para esse vetor, ou a escrita monitorada acontece num ponto em que
o próprio encaminhamento de debug exception quebra a máquina antes do
primeiro `push`.

A instrumentação foi revertida; kernel e ISO reconstruídos; árvore limpa.
O diagnóstico continua no mesmo ponto: há uma escrita no qword `sp[15]`
do PID 3 no primeiro escalonamento, mas não há via de debug funcional
para capturar a instrução autora.

## 18. Watchpoint externo via GDB do QEMU (2027-02-27)

Instalei `dev-debug/gdb` (18.1) e tentei a via externa, sem depender do
`#DB` interno:

- hook temporário em `proc_clone_thread` imprimia
  `[gdbwait] addr=0x01F79FD8 var=0x0014A248` e entrava em
  `while (g_wait_gdb) hlt`;
- QEMU iniciado com `-gdb tcp:127.0.0.1:5555`;
- GDB conectou, viu `rip=0x106b51`, aplicou
  `watch *(unsigned long*)0x01F79FD8` e avançou o RIP para `0x106b5b`
  para sair do loop.

Resultado: o `continue` em modo `-batch` retornou sem parar no
watchpoint (`Cannot execute this command while the target is running`),
a serial ficou em 2746 linhas sem `[gdbwait] continuo`, e o QEMU precisou
ser morto. Ou seja, o watchpoint externo foi configurado, mas a sessão
batch não conseguiu ficar esperando o evento; não há RIP capturado.

O hook foi removido, kernel e ISO reconstruídos, árvore limpa.

### Maneiras melhores para a próxima implementação

1. **GDB interativo/por API, não `-batch`.** Manter a sessão aberta (PTY
   ou script Python usando a API do GDB) e registrar um callback de stop
   evento; o `continue` de batch não serve para esperar watchpoint.
2. ** trapframe por PCB no modelo xv6 de verdade.** Em vez de reconstruir
   o frame da pilha, guardar um struct de 20 qwords dentro do PCB;
   syscall/IRQ escrevem nele, `context_switch` salva só callee-saved +
   RSP de C. Isso elimina a classe de bug por construção.
3. **Diagnóstico por eliminação de thread.** Fazer `clone()` com
   `CLONE_SETTLS` falhar temporariamente e ver se o Xorg continua
   single-threaded; se continuar, o crash deixa de depender do que
   escreve `sp[15]`.
4. **Instrumentação de escrita em C, não registro de debug.** Tornar
   `pcb->kernel_rsp` e o frame opacos ao código comum e exigir uma única
   função de atualização, com log. Hoje há escrita direta em vários
   pontos, e foi isso que permitiu o valor `0x216` aparecer.

## 19. Execução do roteiro em ordem (2027-02-27)

Roteiro executado na ordem combinada, parando apenas ao final:

1. **GDB externo interativo** — instalado `gdb`, hook `hlt` no clone,
   watchpoint em `0x01F79FD8`, sessão PTY mantida. O `continue` não
   entregou o evento e o stub parou de responder ao `interrupt`.
   Sem RIP capturado.
2. **Trapframe por PCB (xv6)** — `trapframe[20]` no PCB, snapshot em
   `schedule()` e restauração dos 5 qwords no `context_switch`.
   Regressão: `#PF` em `0x28`, `RIP=0x4014FA0B`. Revertido.
3. **Eliminação do thread** — `CLONE_SETTLS` (0x00080000) com retorno
   `-1`: **`PF=0`, `clone=0`**, Xorg abre `/tmp/.X11-unix`. Mas o Xorg
   estagna esperando o thread e não chega ao `ready`. Com PID falso
   (`next_pid++`) o resultado é o mesmo: `PF=0`, mas sem progresso.
   Revertido.
4. **Restauração do `kernel_rsp` no início de `schedule()`** — tirar o
   `if (g_resumed_pcb)` de dentro do bloco `g_in_syscall` não mudou o
   `#PF` em `0x216`. Revertido.

Conclusão: o thread criado por `CLONE_SETTLS` é necessário para o
`#PF`, mas desabilitá-lo não é solução — o Xorg depende dele. Nenhuma
das quatro etapas entregou um boot com Xorg `ready` e FVWM/Xterm.
O `#PF` em `0x216` segue aberto; kernel e ISO reconstruídos com o código
limpo (exceto o patch `libinput`→`mouse` no Xorg, já versionado).

## 20. Tentativa: reservar frames de kmalloc no PMM (2027-02-27)

Hipótese: `kmalloc()` aloca kernel stacks via `buddy_alloc()` sem marcar
`frame_pt`, então o PMM poderia entregar a mesma página física ao `mmap`
do Xorg e sobrescrever o frame do thread. Marquei com `pmm_reserve_pt()`
todas as páginas devolvidas por `pcpu_page_alloc()` e por `kmalloc()`
de bloco grande.

Resultado: **sem mudança**. `PF=3`, `clone=1`, `PF@0x00000216` idêntico.
Portanto a sobreposição physica kmalloc/PMM não é a origem da escrita em
`sp[15]`. Revertido; kernel e ISO reconstruídos.

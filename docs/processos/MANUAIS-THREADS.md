# Manuais de threads: o que falta implementar

Pesquisa dirigida porque a correção por bits do frame não resolveu.

## O que a musl realmente pede

O `pthread_create()` da musl chama `clone()` com este conjunto de flags:[19]

```
CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND |
CLONE_THREAD | CLONE_SYSVSEM | CLONE_SETTLS |
CLONE_PARENT_SETTID | CLONE_CHILD_CLEARTID | CLONE_DETACHED
```

Portanto não basta `_start_c` e TLS: o kernel precisa honrar os tid's.

## O que o Linux exige

- `CLONE_CHILD_CLEARTID`: zerar a thread ID no endereço `child_tid` na
  saída da thread e fazer wakeup na futexquele endereço.
- `CLONE_PARENT_SETTID`: gravar a TID da criança em `parent_tid`.
- `CLONE_SETTLS`: `tls` é o novo ponteiro TLS da thread.
- `gettid(2)` devolve o identificador da thread.[22]
- `set_tid_address(2)` registra `clear_child_tid` para a thread corrente;
  quando ela termina, o kernel zera esse valor e acorda um waiter na
  futex.[20]
- `futex(2)` é a primitiva de locking usada pela musl nesse caminho.[21]

## Comparação com o TipOS

| requisito | estado antes | estado agora |
|---|---|---|
| `CLONE_VM`/`CLONE_FS`/`CLONE_FILES`/`CLONE_SIGHAND` | aceito | ok |
| `CLONE_THREAD` | aceito | ok |
| `CLONE_SETTLS` | FS.base copiado | ok |
| `CLONE_PARENT_SETTID` | grava `*ptid` | ok |
| `CLONE_CHILD_SETTID` | grava `*ctid` | ok |
| `CLONE_CHILD_CLEARTID` | `pcb->clear_tid = ctid` | ok |
| `gettid` (186) | devolve PID | ok |
| `set_tid_address` | **só devolvia PID, não registrava `clear_tid`** | corrigido |
| `futex WAIT` | spin com `schedule()` dentro da syscall | não canônico |
| `futex WAKE` | retorna 0 sem acordar ninguém | não canônico |

A lacuna corrigida: `SYS_set_tid_address` agora grava
`pcb->clear_tid = (volatile long *)a1` antes de devolver o PID.

## Resultado do teste

Com a correção aplicada, o boot continua:

```
PF=3  clone=1
PF@0x00000216 ... RIP=0x00000216
[open] /tmp/.X11-unix
```

Portanto `set_tid_address` estava faltando (agora implementado), mas não
era a causa do `#PF` em `0x216`.

## Próxima suspeita informada pelos manuais

O `FUTEX_WAIT` da musl (`__wait(&args->control, ...)`) cai no nosso
`case SYS_futex`, que faz **spin chamando `schedule()` de dentro da
syscall**. Isso é diferente do modelo Linux: a thread deve bloquear numa
fila e ser acordada por `FUTEX_WAKE` ou pelo `clear_child_tid` na saída.
Esse caminho de `schedule()` dentro de syscall usa `context_switch_kern`,
que é exatamente onde o `kernel_rsp` troca entre pilha C e trapframe e
onde o valor `0x216` aparece. É o próximo alvo a instrumentar/corrigir.

## Sources

[19] https://git.musl-libc.org/cgit/musl/plain/src/thread/pthread_create.c — musl pthread_create.c
[20] https://man7.org/linux/man-pages/man2/set_tid_address.2.html — set_tid_address(2)
[21] https://man7.org/linux/man-pages/man2/futex.2.html — futex(2)
[22] https://man7.org/linux/man-pages/man2/gettid.2.html — gettid(2)

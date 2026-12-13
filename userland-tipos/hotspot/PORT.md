# Port do HotSpot 26 → TipOS (ABI nativa, ring 3)

> moe moe kyun <3 — meta: rodar o HotSpot 26 (OpenJDK) como processo de
> userland do TipOS, usando a **ABI nativa** (`int 0x80`), não a camada
> de compatibilidade Linux. Referência de caminho: o port da BataraOS
> (`~/repo/BataraOS/hotspot/`), que compila e linka o libjvm, mas ainda
> **não executa Java** (morre no `FindClass("java/lang/Object")`).

## Por que não reaproveitar o libjvm da BataraOS direto

- Ele roda em **ring 0**, colado no kernel NASM da BataraOS, e fala com o
  mundo por uma **vtable/bootinfo própria** (`0x5000`) — é o oposto da
  ABI do TipOS.
- Foi linkado em `0x40000000+` e a execução quer **~2 GiB** (heap 512m +
  direct 256m + módulos 164 MB).
- A árvore `~/opt/jdk26u` já está patchada com `BATARA_ONLY`.

O que se aproveita é o **caminho**: o conjunto de patches na árvore, o
`build.mk` standalone (não usa autoconf), o `gen-jvm-srcs.py`, os stubs de
link e as lições (libc freestanding, os:: genéricos no share, etc).

## Arquitetura do port do TipOS

```
ring 3 (userland)                            ring 0 (OvsbK, Rust)
┌──────────────────────────────┐             ┌──────────────────────┐
│ libjvm (HotSpot 26)          │  int 0x80   │ syscall.rs (nativa)  │
│   os_tipos.cpp  ───────────┐ │ ──────────► │ process/mmap/futex/  │
│   tipos_libc (C++)         │ │             │ signals (a fazer)    │
│   java.base nativos        │ │             └──────────────────────┘
│   /lib/modules (jimage)    │ │
└────────────────────────────┘ │
                               ▼
                  TipOS ABI nativa (não Linux)
```

- A JVM é um **processo de userland** (ring 3), como o X e o fvwm.
- A camada os_tipos + libc própria chama a ABI nativa (`int 0x80`).
- Binários Java (`/lib/modules`, jimage) vêm do disco (`disk.img`, ext2)
  ou do initramfs; **não** embutir 164 MB no kernel (o initramfs foi
  enxugado justamente pra baixar o piso de RAM).

## Pré-requisitos no kernel/ABI do TipOS

O port força a ABI nativa a crescer. Hoje faltam (achados na leitura do
kernel):

| Precisa | Hoje no TipOS |
|---|---|
| entrega de sinais (SIGSEGV/SIGBUS/SIGILL p/ safepoints e null checks) | **feito (2026-12-12)**: exceções do ring 3 entregam SIGSEGV/SIGTRAP/SIGILL/SIGFPE/SIGBUS se houver handler; `sigaction`/`sigreturn` nativos (32/33) + `rt_sigaction`/`rt_sigprocmask`/`rt_sigreturn` na camada Linux; página 0 desmapeada. Falta: fila de sinais pendentes, SA_SIGINFO, sinais enviados por `kill` |
| futex com espera de verdade | **feito (2026-12-12)**: fila de waiters, WAIT bloqueia (Waiting), WAKE acorda, timeout pelo PIT; syscall nativa 34 e a mesma na camada Linux (202) |
| TLS: setar FS.base pela ABI nativa | **feito (2026-12-12)**: `set_tls` nativo (35) |
| clock_gettime / nanosleep nativos | **feito (2026-12-12)**: `clockgettime` (36) e `nanosleep` (37) |
| mmap/mprotect/guard pages | mmap nativo ok; mprotect é no-op |
| threads (clone com stack) | fork_current já trata clone com stack |
| /proc, /sys mínimos | já tem o que o X usa |

Sem sinais reais o HotSpot não roda (ele usa SIGSEGV em implicit null
checks e safepoints). **Isso é trabalho de kernel antes do JVM.**

## Fases

- **M0 (este):** workspace, plano e script de preparação da árvore.
- **M1 (feito em 2026-12-12):** árvore `jdk26u-tipos` separada (cópia da
  jdk26u) + `TIPOS_ONLY` + `os/tipos` (+ headers de plataforma) +
  `os_cpu/tipos_x86`; `build.mk` com `one FILE=...`. Compilam limpos:
  `share/utilities/globalDefinitions.cpp`, `share/runtime/os.cpp`,
  `mutex.cpp`, `park.cpp` e `thread.cpp`.
- **M2 (em andamento, 2026-12-12):** libc freestanding do TipOS
  (`tipos_libc.cpp`, `tipos_libc_str.c`, `tipos_libc_math.cpp`,
  `tipos_setjmp.S`) sobre a ABI nativa + `os_tipos.cpp` (pd_*, tempo,
  park/event/monitor, OSThread) + `os_tipos_extra.cpp` (o resto das os::)
  + `link_stubs.cpp` (TLS provisório, PerfMemory, AttachListener,
  ElfDecoder, VMError) + `tipos_x86_64.S`/`safefetch_tipos_x86_64.S`
  (copiados do linux_x86: _Copy_*, SpinPause, SafeFetch).
  **O wave completo compila (865 objetos, 0 erros) e o `libjvm.elf`
  LINKA em 0x38000000** (`make -f ... link`)! `tipos_libc_ext.cpp`
  fechou os símbolos de libc que faltavam (stdio, arquivos, conversões,
  ctype, qsort, math, __*_chk, runtime C++).
  **Estado (2026-12-12):** com a arena de 112 MB e o java.base ligado, a
  VM passa de `init_globals` (rc=0), do code cache, do VM_Version, dos
  stubs, do SerialHeap, do Universe e chega em `Threads::create_vm` no
  ponto de criar a thread **Watcher** (`cvmark: before_watcher`) - ali
  trava: o create_thread por fork+handshake precisa ser depurado. Já
  roda antes disso: TLS do thread principal, .init_array, jimage,
  classLoader_init1, geração de adapters.
- **Launcher (2026-12-12):** `tipos_start_asm.S` (entry `_start` captura
  RSP) + `tipos_start.cpp` (TLS a partir do PT_TLS via auxv, chama
  `JNI_CreateJavaVM` com opções de bring-up). O `/bin/jvm` (14 MB
  stripped) é embutido no initramfs e roda pelo comando `jvm` do tipsh.
  **java.base (2026-12-12):** `javabase.mk` compila os 106 nativos
  (libjava/libjimage/libverify/libzip/libnio/libnet + zlib) e o link do
  libjvm os inclui. `os::dll_load/dll_lookup` resolve as "bibliotecas
  embutidas" por tabela (JIMAGE_*/ZIP_*/JDK_Canonicalize).
  **Estado do teste:** `_start` → TLS ok → `JNI_CreateJavaVM` →
  `jil: locate+load path=/libjimage.so handle=0x1` →
  `JImageOpen("//lib/modules")` → o arquivo do módulo não existe ainda
  (e o `-XX:-ImplicitNullChecks` precisa do `+UnlockDiagnosticVMOptions`,
  corrigido no launcher). Próximo: fornecer o jimage `/lib/modules`.
  Threads e TLS do thread principal estão de pé; o handshake de threads
  ainda não foi exercitado.
- **M3:** pré-requisitos do kernel: sinais de verdade, futex com
  fila de espera, TLS nativo, clock nativo.
- **M4:** linkar `libjvm.elf` num endereço baixo do userland e chamar
  `JNI_CreateJavaVM` (primeiro alvo: JNI_OK).
- **M5:** module image (jimage via VFS) e `FindClass("java/lang/Object")`
  — o bloqueio atual do Batara.
- **M6:** Hello World (classe embarcada, `main`, stdout).

## Orçamento de memória

JVM com `-Xms64m -Xmx512m -XX:MaxDirectMemorySize=256m` + módulos
(164 MB mmap de arquivo, pode ser mapeado do disco) + libjvm (~18 MB
stripped) + kernel/desktop. Com o desktop em 184 MiB, uma config Java
confortável pede ~1 GiB de QEMU; dá pra apertar depois.

## O que a BataraOS já resolveu (referência)

- `hotspot/build.mk`, `javabase.mk`, `zlib.mk`, `link.mk` standalone.
- `scripts/gen-jvm-srcs.py`, `gen-os-stubs.py`, `gen-link-stubs.py`,
  `gen-jniheaders.sh`.
- Setup da árvore (`patches/setup-batara-tree.sh`): `BATARA_ONLY`,
  `os/batara/*`, `os_cpu/batara_x86` derivado do linux_x86, headers de
  plataforma spin/single-core, `forbiddenFunctions`.
- Lições: não duplicar os wrappers genéricos do `share/runtime/os.cpp`;
  `os_batara.cpp` só tem `pd_*` e bind; libc completa sem os headers do
  HotSpot; `VM_LITTLE_ENDIAN`; `-XX:-ImplicitNullChecks` no bring-up.

Nosso script: `patches/setup-tipos-tree.sh` (mesma ideia, TIPOS_ONLY).

### Build fastdebug (asserts do HotSpot)

O `build.mk` aceita uma saída separada e flags de debug sem sujar o build
release:

```sh
make -f userland-tipos/hotspot/build.mk OUT=build/hotspot-dbg \
     DEBUGFLAGS='-DASSERT -DDEBUG' DEBUG_LEVEL_NAME=fastdebug srcs wave -j4
```

Serve pra pegar invariantes quebradas com mensagem em vez de garimpar
código gerado.

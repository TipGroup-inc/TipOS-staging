<!-- moe moe kyun <3 -->
# Portando o HotSpot (OpenJDK 26) para um SO próprio

> **Nível:** Bizarro. Manual baseado no port do TipOS
> (`userland-tipos/hotspot/`). A ideia: rodar o HotSpot de verdade em
> ring 3 sobre uma ABI própria, sem a camada Linux do host.

---

## 0. O que você vai escrever

```
seu-so/
  os_<os>/            <- camada OS do HotSpot (você escreve)
  os_cpu/<os>_x86/    <- o que muda por CPU/OS (você escreve)
  build.mk            <- build freestanding do libjvm (você escreve)
  javabase.mk         <- nativos do java.base + zlib (você escreve)
  scripts/            <- geração de listas de fontes, headers JNI, jimage
```

E no kernel do seu SO: carregador ELF, mmap/brk, futex, TLS, sinais,
threads e um VFS que enxergue `/lib/modules`.

---

## 1. Entendendo as peças do HotSpot

O HotSpot é um C++ gigante dividido em:

| Pedaço | O que é |
|--------|---------|
| `share/` | Código comum (interpreter, C1, C2, GCs, runtime, oops) |
| `os/<os>/` | Chamadas de SO (memória, threads, tempo, sinais, arquivos) |
| `cpu/<arch>/` | Registradores, assembler, stubs, template interpreter |
| `os_cpu/<os>_<arch>/` | O que muda quando OS e CPU se combinam |
| `java.base` nativo | `libjava`, `libzip`, `libjimage`, `libnet`... viram `.so` no build normal |

No build normal cada um vira uma `.so`/`.dll`. Num link estático
freestanding tudo vai junto num executável só.

### Arquivos de plataforma que você cria no `os_<os>/`

- `os_<os>.cpp` - o grande: memória virtual, tempo, threads, dll, sinais
- `os_<os>_extra.cpp` - o resto (numa, prioridade, misc)
- `os_<os>.hpp` / `os_<os>.inline.hpp` - se precisar
- `libc`/`libm`/`stdio` shims (`<os>_libc.cpp`, `<os>_libc_ext.cpp`)
- `os_cpu/<os>_x86.cpp` + `<os>_x86_64.S` se o stub/interpreter precisar
- `safefetch` e stubs de link

---

## 2. O que o SEU SO precisa fornecer no kernel

Isso é o mais importante: o HotSpot assume Linux. O kernel precisa ter
pelo menos:

- **carregador ELF** (ET_EXEC e ET_DYN) com mapeamento dinâmico;
- **mmap anônimo** e **brk** (heap);
- **futex** WAIT/WAKE com fila e timeout (o JVM inteira depende);
- **TLS** por thread (`%fs`) via `arch_prctl`/set_tls;
- **threads** ou um fork que compartilhe espaço de endereço;
- **sinais** (`SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE`, `SIGTRAP`,
  `SIGQUIT`) com `sigaction`/`sigreturn` e `rt_sigprocmask`;
- **relógio monotônico** (`clock_nanosleep`, `clock_gettime`);
- **VFS** para `/lib/modules` (o jimage), `/etc`, `/dev/fb0`...

### Armadilha do brk com "threads via fork"

Se o seu fork compartilha o espaço de endereço (sem COW, um só PML4),
o estado do `brk` **tem que ser compartilhado**. O HotSpot cria threads
com `os::create_thread`; no port do TipOS isso é `fork`. O filho herda
uma cópia do `brk_end`; se ele estender o heap, o kernel zera
`[brk_end antigo, addr)` em cima de memória viva do pai (sintoma: OopMap
zerado no C1). Solução no kernel: ao ajustar o brk, usar o maior
`brk_end` entre os PCBs que compartilham o mesmo `brk_base` e propagar o
novo valor (ver `process::brk_sync` no OvsbK).

---

## 3. A camada OS: o que implementar

Do `share/runtime/os.hpp` e companhia (os principais):

- **memória**: `os::init_memory`, `os::reserve_memory`, `os::commit_memory`,
  `os::uncommit_memory`, `os::release_memory`, `os::map_memory`,
  `os::unmap_memory`, `os::guard_memory`, `os::protect_memory`,
  `os::page_size`, `os::vm_allocation_granularity`;
- **tempo**: `os::elapsedTime`, `os::javaTimeNanos`, `os::javaTimeMillis`,
  `os::naked_short_nanosleep`, `os::pd_start_thread`;
- **threads**: `os::create_thread`, `os::start_thread`, `os::free_thread`,
  `os::create_main_thread`, `os::current_thread_id`,
  `os::set_native_priority`, `os::thread_cpu_time`;
- **sinais**: `os::install_signal_handlers`, `os::signal`, `os::signal_wait`,
  `os::signal_notify`, `os::get_signal_number`;
- **dll**: `os::dll_load`, `os::dll_lookup`, `os::dll_unload`,
  `os::native_java_library`, `os::get_default_process_handle`,
  `os::lookup_function`;
- **arquivos/processos**: `os::open`, `os::read`, `os::write`,
  `os::fork_and_exec`, `os::stat`, `os::current_process_id`;
- **cpu**: `os::initialize`, `os::pd_initialize`, contagem de CPUs,
  `VM_Version` (features de CPU!).

Uma dica: compile o HotSpot sem a camada do SO "hospedeiro" (no TipOS
não usamos `os_posix.cpp`/`os_linux.cpp`), mas você pode consultá-los
como referência do que cada função deve fazer.

---

## 4. Libc shim

Num link freestanding você fornece a libc. O que o HotSpot realmente usa:
`malloc/free/realloc/calloc`, `memcpy/memset/memcmp/strlen/strcmp/...`,
`printf/snprintf/vsnprintf/sscanf/strtol/strtod`, `qsort`, `open/read/write/
stat/mmap/munmap/poll`, `pthread_*`, `dlopen/dlsym` (viram suas funções),
`time/gettimeofday/nanosleep`, `isalnum/isspace/...`, `abort/exit`.

Três armadilhas reais que custaram horas no TipOS:

1. **`printf` sem precisão**: `%.5x` é usado para montar o nome JNI de
   caracteres especiais (`$` -> `_00024`). Sem precisão sai `_24` e o
   nativo "não existe".
2. **`__builtin_*` homônimo**: `double frexp(double x, int* e) { return
   __builtin_frexp(x, e); }` vira `jmp frexp` - recursão infinita por tail
   call (sem crescer a pilha!). O GCC baixa esses builtins para a própria
   função de biblioteca no x86-64 básico. Vale para `round`, `scalbn`,
   `fmod`... Implemente de verdade.
3. **`pthread_cond_wait`/`signal`**: o wait tem que **soltar o mutex** e o
   signal tem que **incrementar a palavra do futex** antes de acordar
   (senão o wakeup se perde e o JIT trava).

---

## 5. Build freestanding

Defines essenciais (exemplo do TipOS `build.mk`):

```
-DTIPOS -DAMD64 -D_LP64 -DVM_LITTLE_ENDIAN -DPRODUCT -DNDEBUG -D_GNU_SOURCE
-DTARGET_ARCH_x86 -DTARGET_OS_tipos -DTARGET_COMPILER_gcc
-DINCLUDE_SUFFIX_OS=_tipos -DINCLUDE_SUFFIX_CPU=_x86
-DINCLUDE_SUFFIX_COMPILER=_gcc
-DCOMPILER1 -DCOMPILER2
-DINCLUDE_ZGC=0 -DINCLUDE_SHENANDOAHGC=0 -DINCLUDE_JFR=0 -DINCLUDE_JVMCI=0 -DINCLUDE_AOT=0 -DINCLUDE_CDS=0
```

- Gere a lista de fontes com um script (`gen-jvm-srcs.py` no TipOS):
  `share/`, `cpu/x86`, `os/<os>`, `os_cpu/<os>_x86` + os seus.
- Os `adfiles` (`.ad` -> `dfa_x86.cpp`, `ad_x86*.cpp`) são gerados pelo
  `adlc`, que você compila do próprio OpenJDK. Ele decide comportamentos
  por `#ifdef PRODUCT`: no fastdebug os adfiles também precisam ser de
  debug.
- Headers JNI do java.base: gere com `javac -h` sobre o java.base
  (`scripts/gen-jniheaders.sh`).

---

## 6. Link estático

```sh
g++ -nostdlib -static -no-pie -Wl,--build-id=none \
    -Wl,-Ttext=0x26000000 -Wl,-e,_start \
    -Wl,--whole-archive libjvm.a -Wl,--no-whole-archive \
    libjavabase.a $(g++ -print-libgcc-file-name)
```

- `--whole-archive` no `libjvm.a`: o HotSpot se referencia por tabela em
  vários lugares.
- **`init_array`**: o loader do seu kernel provavelmente não roda os
  construtores estáticos do C++. Faça o `_start` rodar
  `__init_array_start..__init_array_end` (defina os símbolos com
  `--defsym` num link em dois passos se precisar).
- **Tabela de nativos JNI**: sem `dlsym`, o `NativeLookup` do HotSpot
  consulta `os::dll_lookup(handle, "Java_pkg_Classe_metodo")`. Gere uma
  tabela nome->ponteiro com `nm -g` dos objetos do java.base e responda
  por ela no `dll_lookup` (o `--whole-archive` também ajuda a puxar os
  objetos).

---

## 7. Classes e jimage

O `/lib/modules` é um jimage. O `jimage` do JDK só **extrai**; para
**montar** você precisa de um script que escreva o formato
(ver `scripts/make-jimage.py`): header `7 × u4 LE` (magic 0xCAFEDADA,
versão, flags, resource_count, table_length, locations_size,
strings_size), redirect table (perfect hash), offsets, location bytes,
strings NUL-terminated e os dados (resource header de 29 B + zlib).

**Não recompile o JDK.** A árvore de classes do java.base do JDK do host
(mesma versão) é idêntica à compilada: extraia o jimage do host
(`jimage extract`, ~1 s) e remonte com o seu script (~2 s). No TipOS isso
caiu de horas para **19 s** (`make modules`).

---

## 8. Bring-up em fases

1. **Linka**: `libjvm.a` -> executável com 0 símbolos indefinidos.
2. **`_start`**: TLS, construtores, `JNI_CreateJavaVM`.
3. **init_globals**: `-Xlog:init=debug` mostra os passos.
4. **Classes**: carrega `Object`, `String`, `System`, `Class`...
5. **`JNI_CreateJavaVM` -> 0**.
6. **`FindClass` + chamar um método Java** (`Math.abs(-7)`).
7. **JIT**: rode sem `-Xint` e compare.

Comece com `-Xint` (interpretado) e `-XX:-UsePerfData` (PerfMemory
costuma ser stub). Depois ligue o JIT.

---

## 9. Erros prováveis e soluções

| Sintoma/assert | Causa provável | Solução |
|---|---|---|
| `VM start time buffer too small` | `strftime`/`localtime_pd` incompletos | implemente `localtime_r`/`strftime` |
| `assert(mutex_init_done)` / `Too early!` | construtor estático não rodou | rode `init_array` no `_start` |
| `Thread::current already initialized` | `initialize_thread_current()` chamado 2x | no `create_main_thread` NÃO chame (o `Threads::create_vm` chama) |
| `ThreadLocalStorage::thread already initialized` | `__thread` emulado por global | use TLS real (`%fs`) |
| `assert(resolved_method->method_holder()->is_linked())` | nativo JNI não achado -> fallback `ClassLoader.findNative` -> init do ClassLoader antes do Class | tabela estática de nativos no `dll_lookup` |
| `default compile command "MemLimit,*.*,1G~crash" failed to parse` | parser de inteiro/`sscanf` incompleto | completo `sscanf` com `%n`, scanset; ou tire o default |
| `assert(os::page_sizes().contains(_page_size))` | `_page_sizes` vazio | `os::_page_sizes.add(4*K)` no `os::init` |
| `assert(var != (T)-1) Not yet initialized` (`compressedKlass.hpp`) | chamou `CompressedKlassPointers::base()/shift()` com CCP desligado | guarde por `UseCompressedClassPointers` |
| `assert(h_exception.is_null() != (h_name == nullptr))` | `vm_exit_during_initialization` sem exceção nem mensagem | investigue a chamada que falhou silenciosamente |
| `assert(success) default compile command` | idem MemLimit | idem |
| JIT "trava" para sempre num método | `frexp`/`round`/`scalbn` recursivas por `__builtin_*` | implemente sem builtin homônimo |
| deadlock com todas as threads em `futex::wait` | `pthread_cond_wait` não solta o mutex / signal sem incrementar | condvar estilo futex |
| OopMap/objeto zerado no C1 | `brk` de fork sibling zerando memória viva | sincronize `brk_end` no kernel |
| `Unable to load native library` | `os::native_java_library` devolve nulo | `get_default_process_handle` + `dll_load(libjava)` -> handle |
| `EXC vec=14` em código do X, `cr2` pequeno | malloc nulo por heap pequeno OU corrupção | aumente o teto do brk; desconfie de memória compartilhada |

---

## 10. Depuração

- **fastdebug**: `DEBUGFLAGS='-DASSERT -DDEBUG' DEBUG_LEVEL_NAME=fastdebug`
  troca asserts por crash. Cada assert morto é um passo.
- **gdb**: o kernel e o JVM rodam na mesma máquina; use
  `add-symbol-file libjvm.elf` e breakpoints no `report_vm_error` para
  pegar o assert com `bt`.
- **PCBs**: para ver todas as "threads" do JVM (que são processos do
  kernel), compile o kernel com DWARF (`debug = true` no profile) e
  caminhe a lista de processos no gdb; cada PCB tem `regs.rip`, `regs.rsp`
  e `regs.rbp` - com frame pointers dá para reconstruir a pilha de cada
  thread parada.
- **Watchdog de log**: um script que percebe que o log serial parou de
  crescer e dispara o dump - pega travamentos determinísticos sem você
  ficar olhando.
- **Amostragem**: `gdb -ex 'target remote :1234' -ex 'bt'` repetido pega a
  thread que está rodando. Se todas aparecem dormindo, o problema é uma
  espera sem wakeup.

---

## 11. Checklist final

- [ ] kernel: ELF loader, mmap/brk compartilhado, futex, TLS, sinais
- [ ] os_<os>: memória, tempo, threads, dll, sinais
- [ ] libc shim: printf com precisão, condvar correta, math sem auto-recursão
- [ ] build: defines de plataforma, adfiles, headers JNI
- [ ] link: whole-archive, init_array, tabela de nativos
- [ ] jimage: extrair do host e remontar
- [ ] `-Xint` -> `JNI_CreateJavaVM -> 0`
- [ ] JIT -> `Math.abs(-7) = 7`
- [ ] desktop/outros processos convivendo com o heap da JVM

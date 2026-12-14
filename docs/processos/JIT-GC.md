<!-- moe moe kyun <3 -->
# TipOS :: JIT (C1/C2) e GCs (G1/ZGC) no HotSpot 26

> **Nível:** Bizarro. Estudo do código do HotSpot 26 (árvore em
> `~/opt/jdk26u-tipos`) e o que já roda no port do TipOS.

---

## 1. Pipeline de compilação

O HotSpot compila em camadas (tiered compilation):

```
interpreter  ->  C1 (tiers 1..3)  ->  C2 (tier 4)
```

- **CompileBroker** (`compiler/compileBroker.cpp`): dono das filas
  (`CompileQueue`, uma por compilador), das threads de compilação
  (`CompilerThread`) e dos `CompileTask`. `compile_method` enfileira; as
  threads consomem e chamam `AbstractCompiler::compile_method`.
- **CompilationPolicy** (`compiler/compilationPolicy.cpp`): decide quando
  compilar (contadores de invocação/backedge, níveis).
- **CompilerThread**: cada uma roda `CompileBroker::compiler_thread_loop`
  e usa `CompileThread_lock` + a fila (mutex/condvar do SO).
- **ciEnv / ciObjectFactory**: a interface compilador<->VM (`ciMethod`,
  `ciKlass`, `ciConstant`...).

No TipOS as threads de compilação são criadas via
`os::create_thread` -> `fork` (o port usa processos irmãos como threads,
com TLS próprio por `set_tls`).

## 2. C1 (`share/c1`)

Fluxo de `Compiler::compile_method` (`c1_Compiler.cpp`):

1. `Compilation` (`c1_Compilation.cpp`) - dona do `IR`, `CodeBuffer`,
   `FrameMap`, `LinearScan`.
2. **HIR**: `build_hir()` -> `new IR(...)` faz o parse dos bytecodes
   (`GraphBuilder`), cria `BlockBegin`s e `Value`s, aplica os
   `Optimization`s de alto nível (`Optimizer`).
3. **LIR**: `emit_lir()` -> `LIRGenerator` percorre o HIR em ordem de
   linear scan e gera `LIR_Op`s (moves, calls, branches...).
4. **Alocação de registradores**: `LinearScan::do_linear_scan()` -
   intervalos de vida, spill slots, resolving de moves.
5. **Código**: `emit_code_body()` -> `LIR_Assembler` (x86: 
   `c1_LIRAssembler_x86.cpp`) emite o código no `CodeBuffer`;
   `emit_code_epilog` gera stubs de slow case e finaliza;
   `CodeEmitInfo::record_debug_info` grava OopMaps/safepoints no
   `DebugInformationRecorder`.
6. `install_code` publica o `nmethod` no code cache.

Classes-chave: `IR`, `ValueStack`, `LIR`, `LinearScan`, `FrameMap`,
`CodeEmitInfo`, `OopMap`, `C1_MacroAssembler`.

## 3. C2 (`share/opto`)

`C2Compiler::compile_method` (`c2compiler.cpp`) -> `Compile::Compile`
(`compile.cpp`), em fases:

1. **Parse**: `Parse` constrói o grafo ideal a partir dos bytecodes
   (`Parse::do_*`), com inlining (`Inliner`).
2. **Optimize** (`Compile::Optimize`): IGVN iterativo (`PhaseIterGVN`),
   inlining incremental/boxing, escape analysis
   (`ConnectionGraph`/`EscapeAnalysisPhase`), loop opts
   (`PhaseIdealLoop`, unrolling, superword `PhaseVector`), macro
   expansion, peepholes.
3. **Matcher**: `Matcher` seleciona instruções da máquina
   (`_matcher`), gerando nós Mach.
4. **Alocação de registradores**: `PhaseChaitin` (colorir grafo) ou
   `PhaseGreedy` conforme a plataforma.
5. **Code_Gen** (`Compile::Code_Gen`): `PhaseOutput` +
   `PhaseBlockLayout`, `PhaseRegAlloc` e o assembler (`output_x86.cpp`)
   emitem o código, OopMaps e o `nmethod`.

Classes-chave: `Compile`, `PhaseIterGVN`, `PhaseIdealLoop`, `Matcher`,
`PhaseRegAlloc`, `PhaseOutput`, `Node`/`MachNode`, `Type`.

## 4. G1 (`share/gc/g1`)

GC regional, geração jovem/velha, concorrente:

- **Heap**: `G1CollectedHeap` divide o heap em `HeapRegion`s
  (`1..32 MB`, young/old/humongous/free). `HeapRegionManager` mantém os
  mapas; `G1RegionToSpaceMapper` mapeia os backing stores
  (card table, marks bitmap, remembered sets).
- **Barreiras**: `G1BarrierSet` - SATB (snapshot-at-the-beginning, para
  marking concorrente) e card table (para old->young).
- **Ciclo**: young GC (evacuação) -> concurrent start / mixed GC
  (marking SATB + coletas mistas) -> full GC (fallback, compactação
  paralela com `G1FullCollector`).
- **Componentes**: `G1Policy` (decisões/heurísticas),
  `G1CollectionSet` (regiões a evacuar), `G1RemSet` + scan de
  remembered sets, `G1ConcurrentMark` (marcadores),
  `G1Allocator` (TLAB/regiões), `G1EvacuationPause`,
  `G1EvacFailureRegions` (recuperação pós-falha).
- `do_collection_pause_at_safepoint` é o ponto central das pausas.

## 5. ZGC (`share/gc/z`)

GC concorrente, region-based (ZPages), com ponteiros coloridos:

- **Ponteiros coloridos + load barrier** (`zAddress`, `zBarrier`): bits de
  cor no ponteiro indicam marcado/remapado; a load barrier (`ZBarrierSet`)
  corrige o ponteiro na leitura. Multi-mapping (`ZMultiMappingArray`) dá
  as "views" da mesma memória (marked0/marked1/remapped).
- **Páginas**: `ZPageAllocator`/`ZPage` (small/medium/large), com
  `ZPhysicalMemory` gerenciando o mapeamento físico.
- **Generacional (JDK 26)**: `ZGeneration` young/old (`ZGenerationYoung`,
  `ZGenerationOld`), `ZDriverMinor`/`ZDriverMajor` (`zDriver.cpp`)
  coordenam os ciclos; `ZGeneration::collect` faz mark/relocate.
- **Ciclo**: mark (concorrente) -> relocate (evacuação concorrente) ->
  remap. `ZRelocate`, `ZForwarding`, `ZMark`, `ZReferenceProcessor`,
  `ZWorker` (threads de GC), `ZUnmapper` (devolve páginas).
- `ZCollectedHeap`/`ZHeap` são a interface com o `CollectedHeap`.

No nosso build `INCLUDE_ZGC=0` e `INCLUDE_SHENANDOAHGC=0` (`build.mk`):
ZGC não está compilado. G1 está compilado; ergonomia escolhe Serial GC
por padrão (`-XX:+UseG1GC` disponível).

## 6. Nosso port

- O JVM sobe com **C1/C2 e o JIT ligado**: `JNI_CreateJavaVM -> 0`,
  `FindClass`, `Math.abs(-7) = 7` com 1200+ compilações C1/C2.
- Caminho crítico do JIT no TipOS: threads de compilação (fork/TLS),
  monitores/fila do broker e condvars da libc pthread.
- Bugs encontrados no caminho (todos corrigidos):
  - `pthread_cond_wait` não soltava o mutex e `pthread_cond_signal` não
    incrementava a palavra do futex (wakeup perdido -> deadlock);
  - `frexp`/`round`/`scalbn` do shim eram `jmp self` (o GCC baixa o
    `__builtin_*` homônimo para a função de biblioteca): o parser do C2
    chama `frexp` e a compilação travava para sempre;
  - heap `brk` compartilhado entre fork siblings zerava memória viva
    (ver a correção do `brk_sync` no kernel).

## 7. Como reproduzir

```sh
# release com JIT (sem -Xint no launcher)
make -f userland-tipos/hotspot/build.mk wave -j4 && \
make -f userland-tipos/hotspot/build.mk lib && \
make -f userland-tipos/hotspot/build.mk link
strip -o userland-tipos/build/jvm.elf build/hotspot/libjvm.elf

# fastdebug (asserts do HotSpot)
make -f userland-tipos/hotspot/build.mk OUT=build/hotspot-dbg \
  DEBUGFLAGS='-DASSERT -DDEBUG' DEBUG_LEVEL_NAME=fastdebug wave -j4
```

# Como o Xorg sobe no TipOS — diagnóstico e armadilhas

Este documento é o mapa da cadeia de boot X11 (ext2 → shell → Xorg → FVWM/xterm)
e de todos os bugs encontrados até o Xorg parar de crashar. A referência
autoritativa de syscall/ABI é o manual do Linux e o código do musl/xorg;
quando alteredo algo aqui, revalide com os comandos no final.

## 1. Cadeia de boot

```
kmain → vfs_mount() → VFS backend EXT2 (disk.img, 1024 B/bloco)
      → shell_init() → /etc/boot.conf via VFS
          → cmd_exec("/bin/XORG -nolock -config /etc/X11/xorg.conf ... &")
          → @delay 4000 → /bin/FVWM → @delay 1000 → /bin/XTERM
```

`disk.img` é gerado por `tools/build-rootfs.sh` a partir de `build/rootfs/`
mais o overlay local `rootfs-extra/`. Artefatos binários do Xorg ficam no
overlay (não versionados) — ver `docs/rootfs-layout.md`.

## 2. Bugs encontrados e consertos

| Sintoma | Causa | Correção / commit |
|---------|-------|-------------------|
| `make kernel` falhava | `serial_puthex` sem declaração em `vfs.c` | declarei o extern |
| Boot caía no FAT32 | `disk.img` era FAT32 | rootfs ext2 com `mke2fs -d` |
| `/etc/boot.conf` não disparava | loop quebrava na 1ª linha ao trocar `\n` por `\0` | `fix(shell)` 11-11 |
| Xorg nem abria o log | serial spam (`[x2s]`, `[dw]`) inundava a porta | removi prints do hot path |
| `get_meta()` do mallocng faultava | `RunXkbComp` chamava `Popen()` e devolvia `FILE*` nulo para `XkbWriteXKBGeometry()` | patches binários aplicados de verdade — `tools/patch-xorg.rb` |
| `Could not allocate event queue` | `vm_map_find()` com limite de 100 tentativas | `fix(vm)` 12-02 (1024) |
| `#PF err=0x0E` em `__copy_tls()` | `EFER.NXE` desligado + `pte_set_prot()` escrevendo bit NX | `fix(kernel)` 12-14 |
| TLS errado (`fs_base` com endereço de `ctid`) | `clone` lia `regs[7]`/`regs[5]` invertidos | `fix(kernel)` 12-11 |
| Heap corrompido ao trocar de contexto | FPU/XMM não salvos | `fix(kernel)` 11-27 (fxsave/fxrstor) |

## 3. Referências consultadas (manuais/código)

- xorg/xserver `xkb/xkbout.c`: `XkbWriteXKBGeometry(FILE *file, XkbDescPtr xkb, ...)`
  faz `fprintf(file, " height= %s;\n\n", ...)` **sem validar `file`**.
  `CR2=0x23` com `RDI=0` = `fprintf(NULL, ...)`.
- xorg/xserver `xkb/ddxLoad.c`: `XkbDDXCompileKeymapByNames()` abre `out = Popen(buf,"w")`;
  `LoadXKM()` → `XkbDDXOpenConfigFile()` → `XkmReadFile()`.
- musl `src/thread/x86_64/clone.s`: syscall args finais são
  `rdi=flags, rsi=stack, rdx=ptid, r10=ctid, r8=tls, r9=fn`.
  O frame de syscall do TipOS mapeia `regs[4]=rdi, regs[3]=rsi,
  regs[2]=rdx, regs[7]=r10, regs[5]=r8, regs[6]=r9`.
- musl `src/env/__init_tls.c`: `__copy_tls()` escreve no bloco TLS apontado
  por `TP_ADJ`; se `fs_base` estiver errado, o write cai fora do mmap.
- Linux `clone(2)` e ABI x86-64: thread pointer = `FS.base`; `CLONE_SETTLS`
  recebe o TCB. `EFER.NXE` (bit 11) precisa estar ligado para o bit 63 do
  PTE ser NX em vez de bit reservado.

## 4. Patches binários do Xorg (não pular)

Documentados em `docs/processos/XORG-XKB-CAÇADA.md`, aplicados por `tools/patch-xorg.rb`
sobre o `Xorg` recém-linkado:

1. `FBDevPreInit`: `jne → jmp` após falha do módulo `shadow` (ou use
   `Option "ShadowFB" "false"` no xorg.conf).
2. `RunXkbComp`: `movabs rax,&"def"; ret` — **11 bytes** (`48 b8` + 8 + `c3`).
   Substituir um slice de 10 insere 1 byte e desloca o binário inteiro.
3. `"/bin/sh\0"` → `"def\0\0\0\0\0"`.
4. NOP (`0f 1f 44 00 00`) em todo `call free` da faixa xkb.

Os offsets são derivados de `nm`/`readelf` do build específico — rederivar
se o Xorg for recompilado.

## 5. Como reproduzir/verificar

```bash
make kernel                 # aviso: após mexer em .h, make -C OvsbMk clean
make disk.img
make iso                    # conferir que TipOS.iso existe de fato
make test-symlinks          # 2 testes Zig no host
# boot headless com log serial:
timeout 55 qemu-system-x86_64 -boot order=d -cdrom TipOS.iso -m 512M \
  -no-reboot -drive file=disk.img,format=raw,index=0 \
  -serial file:build/boot.log -display none
tr '\r' '\n' < build/boot.log | grep -aE 'VFS|PF@|exec:|\(EE\)|Fatal'
```

Sinais de saúde: `[VFS] backend = EXT2`, `exec: carregando /bin/XORG`,
nenhum `PF@`, XKB lendo `def.xkm`, extensões até `XFree86-DGA`.

## 6. Por que o FVWM/XTERM não subiam — scheduler do timer

O Xorg em background roda em ring 3. O IRQ0 só chamava
`timer_tick_handler()` em ring 3, e essa função apenas marcava
`need_sched = 1`. Quem checava a flag era o `while (1)` do `kernel_main`,
mas essa pilha estava suspensa dentro de `shell_boot_script()` — então
`proc_yield()` nunca retornava e `@delay` nunca terminava.

Correção: `timer_tick_handler()` chama `schedule()` direto quando o tick
vem de ring 3 (o handler asm já deixa `RBX` apontando para o bloco
15 regs + 5 values do `iretq`, que o `context_switch` usa). Para ring 0,
foi extraído `timer_tick_account()` — conta tick e dá EOI sem trocar
contexto (o frame da IRQ ring0 tem só 3 valores, não aguenta `iretq`).
Sem isso, `sleep_ms()` nunca avançava porque `timer_ticks` congelava
enquanto o shell rodava.

## 7. FVWM e XTERM sem dependências extras

O binário do FVWM é static-pie; não precisa de módulos, CPP/M4/Perl nem
fonts na configuração. O próprio manual (`fvwm(1)`) documenta o caminho
de config padrão; quando não há arquivo, o FVWM usa uma config mínima
embutida — é isso que estamos usando. Opções úteis do manual:

- `-d :0` — força o display sem depender de `$DISPLAY`.
- `-c 'comando'` — config pela linha de comando, sem arquivo.
- `-D` — modo debug (coloca X em modo síncrono, útil para mensagens
  internas; deixa lento, não usar em boot normal).

O XTERM também é static-pie e precisa só do socket X e das fontes core
já instaladas. Avisos esperados no log: `FlocaleSetlocaleForX: X does not
support locale C.UTF-8` (FVWM conectou) e `unable to reset uid` (xterm).

## 8. Executáveis embutidos e `make run`

`assets/x11-runtime.tar.gz` contém os quatro executáveis (`XORG`, `FVWM`,
`XTERM`, `xkbcomp`) mais fontes, XKB compilado, `xorg.conf`, libs e headers.
Não é mais necessário copiar artefatos do pendrive à mão: um clone limpo
já tem o runtime X11.

`tools/build-rootfs.sh` extrai esse arquivo na rootfs antes de montar o
ext2. O overlay local `rootfs-extra/` continua opcional e substitui o
conteúdo embutido quando existe — útil para testar uma patch de binário
sem regenerar o arquivo.

O `Makefile` usa uma dependência `FORCE` em `disk.img`, então `make run`,
`make run-curses` e `make run-test` reconstróem a imagem toda vez com o
boot.conf e os executáveis mais recentes. O log do teste headless fica em
`build/boot.log`. O `dash` e a userland nativa (`graphy`, `sh -> dash`)
continuam sendo compilados por `make userland-bin` / `tools/build-dash.sh`.

## 9. Estado atual / próximo passo

A cadeia `XORG &` → `@delay` → `FVWM &` → `XTERM &` é disparada pelo
`/etc/init`, mas a validação headless atual mostra:

```
exec=1
PF@0x00000216 ... RIP=0x00000216
[open] /tmp/.X11-unix
```

O Xorg chega ao banner, inicializa extensões e dispositivos de entrada e
abre `/tmp/.X11-unix`. Não há confirmação visual de janela com FVWM/Xterm.
O diagnóstico completo da cadeia de frames de retorno ao ring 3, incluindo
tentativas revertidas e evidências com PID, está em
`docs/SYSCALL-FRAME-LAYOUT.md`. Próximo passo: identificar o consumidor que
ainda depende da ordem antiga dos registradores no IRQ0 antes de nova
alteração de assembly.

## 10. Fallback `libinput` e o thread PID 3 (2027-02-26)

O Xorg 21.1.13 não encontra um módulo carregável para o driver `kbd`
embutido e cai no fallback `libinput`, que também não está presente na
rootfs:

```
(II) Module "kbd" linked into the binary
(EE) LoadModule: Module kbd does not have a kbdModuleData data object.
(EE) Failed to load module "kbd" (invalid module, 0)
(EE) No input driver matching `kbd'
(II) Falling back to input driver `libinput'
(WW) Warning, couldn't open module libinput
(EE) Failed to load module "libinput" (module does not exist, 0)
```

Logo depois dessa sequência — 14 linhas no log headless — aparece
`[clone] tid=0x00000003`, o thread cujo frame é corrompido em
`docs/SYSCALL-FRAME-LAYOUT.md`. Ou seja, o pedido de `libinput` é o
gatilho observável para a criação do PID 3 e, portanto, para o `#PF` em
`0x216`.

Tentei desligar a adição automática pelo `xorg.conf` com
`AutoAddDevices "false"` e `AllowEmptyInput "true"` no `ServerFlags` [8].
O manual confirma que `AutoAddDevices=false` impede dispositivos vindos
dos backends HAL/udev. Não funcionou: o Xorg 21.1.13 continuou adicionando
o driver padrão `kbd`, falhando nele e caindo em `libinput` de novo.
O `allowEmptyInput` também não foi suficiente porque o servidor insiste no
teclado padrão quando não há `InputDevice` explícito. O `xorg.conf` foi
restaurado do `assets/x11-runtime.tar.gz` (ele é ignorado pelo Git e vivia
apenas no overlay `rootfs-extra/`).

Próximo passo: decidir entre fornecer um módulo `libinput` real, corrigir
o `LoadModule` do `kbd` embutido no binário do Xorg, ou fornecer um
`InputDevice` explícito que evite o caminho de auto-detecção.

## Sources

[2] https://cs61.seas.harvard.edu/site/pdf/x86-64-abi-20210928.pdf — SysV AMD64 ABI
[3] https://git.musl-libc.org/cgit/musl/plain/src/env/__init_tls.c — musl __init_tls
[4] https://git.musl-libc.org/cgit/musl/plain/crt/x86_64/crt_arch.h — musl x86_64 crt_arch
[5] https://git.musl-libc.org/cgit/musl/plain/src/thread/x86_64/clone.s — musl clone.s
[6] https://git.musl-libc.org/cgit/musl/tree/src/env/__libc_start_main.c — musl __libc_start_main
[7] https://github.com/mikecubed/m3OS/blob/main/docs/12-posix-compatibility-layer.md — auxv tags needed by musl
[8] https://man.archlinux.org/man/extra/xorg-server/xorg.conf.d.5.en — xorg.conf.d(5) manual

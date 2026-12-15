# TipOS v0.7.6.0

![TipOS rodando o desktop X com o Xterm e uma classe Java com -verbose:class](assets/tipos-java-xterm.png)

**O primeiro SO homemade a ter um port próprio do HotSpot e rodar a JVM
na ABI nativa do sistema.** O TipOS executa classes Java de verdade
(`java Hello`) com o HotSpot/JDK 26 portado para ring 3 sobre a ABI
nativa do kernel - sem Linux embaixo e sem usar a camada de
compatibilidade Linux para a JVM. A JVM roda estável; o que ainda limita
o `javac` é o próprio SO. Detalhes em `userland-tipos/hotspot/PORT.md`.

Sistema operacional x86-64 com kernel **OvsbK em Rust** (`no_std`). O
antigo **OvsbMk** (C + ASM + Zig) foi removido do repo em 2026-12-12 ~
o histórico dele fica no git e em `docs/processos/KERNEL.md`. Roda
binários **ELF64 static-PIE ligados com musl** (compatibilidade Linux
x86-64) — inclusive o **Xfbdev**, o **fvwm** e o **st**, formando o
desktop do TipOS.

```
/
├── OvsbK/            ─── KERNEL (ring 0)   ─── Rust puro (no_std)
├── userland-tipos/   ─── overlay do TipOS  ─── tipsh, fvwm-config, etc-init
└── src/userland/     ─── userland legada   ─── C freestanding (Mach-O)
```

## Subsystems

### OvsbK — Kernel atual (Rust)
- Boot por GRUB2 (Multiboot2): `boot.asm` entra em long mode com GDT
  própria e PML4 de identidade (1 GB, páginas de 2 MB), depois `kmain`
- Memória: heap do kernel (free-list) + arena anônima de 36 MB para
  `brk`/`mmap`/memfd, com refcount por processo e stacks em slots
  reaproveitáveis (ver `docs/init-e-memoria.md`)
- Processos: PCB no heap, `fork`/`clone`/`execve`/`waitpid`, scheduler
  round-robin cooperativo, fd tables por processo, pipes, pty, sockets,
  epoll
- Compatibilidade Linux x86-64: loader ELF (`compat/linux/elf.rs`),
  tradução de syscalls (`compat/linux/syscalls.rs`), TLS por processo
  (FS.base), frame de syscall salvo por processo (`star.rs`)
- VFS/initramfs embutido no FHS do TipOS: `/bin`, `/lib`, `/etc`, `/dev`,
  `/proc`, `/sys`, `/tmp`, `/var`, `/home/user`, `/share` (**sem** `/usr`)
- Drivers: VESA/framebuffer (`/dev/fb0`), virtio-gpu, PS/2 teclado+mouse,
  PIT, PIC, DRM mínimo
- Desktop: Xfbdev → fvwm (config com a paleta pastel do NsCDE da Haruna)
  → st, mais FvwmIconMan/FvwmPager e xwallpaper
- **Carregamento dinâmico de ELF**: os vaddr altos do userland são
  mapeados sob demanda para frames físicos baixos, então o desktop cabe
  em ~200 MiB com a JVM embutida (medido; ~184 sem ela, antes pedia 896). Padrão do `RUN_RAM` é 1024M.
  Detalhes em `docs/desktop-requirements.md`.
- **tipsh**: shell do TipOS (fork do shell do OvsbOs) que lê `/etc/init`
  no boot e orquestra a inicialização

### src/userland — Userland legada
- libc freestanding da userland antiga: stdio, stdlib (malloc), string, ctype, TUI
- Programas: graphy (editor TUI); disp-wm e term vivem nos repos irmãos
- Build: C → ELF → binary → Mach-O 64-bit

## Build & Run

```bash
# Tudo
make all                  # kernel.elf → TipOS.iso
make disk.img             # FAT32 64MB (cria se não existir)
make run                  # QEMU (RUN_RAM, padrão 1024M, VGA std, serial stdio)

# Ou passo a passo
make kernel               # só kernel.elf (compila userland-tipos antes)
make iso                  # só ISO
make run-curses           # QEMU modo texto (sem X11)
make run-test             # headless, log em build/boot.log

# QEMU manual (a RAM é requisito, ver abaixo!)
qemu-system-x86_64 -cdrom TipOS.iso -drive file=disk.img,format=raw,index=0 -m 1024M
```

> **Requisitos do desktop (RAM):** o userland do X/fvwm/st foi linkado em
> endereços fixos altos (FvwmPager termina em ~0x354908e0), mas o kernel
> mapeia isso dinamicamente para frames físicos baixos: o desktop roda
> com **~200 MiB** (medido; abaixo disso o GRUB não carrega o kernel).
> Use `-m 1024M` por conforto. O kernel avisa no serial
> `Fase 4 ~ RAM: ... ~ POUCA!` abaixo do piso.
> Diagnóstico completo em [`docs/desktop-requirements.md`](docs/desktop-requirements.md).

> **Kernel Rust (OvsbK):** `make kernel` compila `OvsbK/` com cargo no
> target `x86_64-unknown-none`. O initramfs do kernel vem de
> `OVSB_OS_ROOT`; o Makefile procura sozinho o repo irmão `../OvsbOs`
> (userland, fontes e X11). O overlay `userland-tipos/` guarda o que o
> TipOS muda: o shell vira **tipsh** (só o nome, hihi~), tudo usa o FHS
> do TipOS (`/bin`, `/share`, `/home/user`, sem `/usr`) e a config do
> fvwm ganha a paleta pastel do NsCDE. Sem o OvsbOs, o build usa o modo
> stub, o kernel boota até a Fase 5 e avisa `tipsh ELF: FALHA`,
> baka~ >_<

## tipsh

| Comando | Descrição |
|---------|-----------|
| `help` | Lista comandos |
| `mem` | Uso da arena anônima do kernel (bump/vivos/blocos) |
| `fbtest` | Testa o framebuffer |
| `xstart` | Sobe o desktop (X + fvwm + st) |
| `x11`, `xfbdev`, `st`, `xkey`, `xst`, `xob` | Variantes/diagnóstico do X |
| `hello`, `linux`, `tlstest`, `socktest`, `ptytest`, `ptyio` | Testes de ELF/syscalls |
| `gb [rom]` | Emulador de Game Boy |
| `fork` | Testa fork/waitpid |
| `echo <txt>` | Imprime texto |
| `exit` | Sai |

A inicialização vem do `/etc/init` (`@delay N`, `cmd &` em background,
demais linhas síncronas) — ver `docs/init-e-memoria.md`.

## Syscalls nativas (int 0x80)

rax=nº, rdi=a1, rsi=a2, rdx=a3, r10=a4, r8=a5, r9=a6. Retorno em rax.

| Nº | Nome | Nº | Nome |
|----|------|----|------|
| 1 | exit | 17 | yield |
| 2 | write | 18 | fcntl |
| 3 | read | 19 | brk |
| 4 | open | 20 | waitpid |
| 5 | mmap | 21 | fork |
| 6 | ioctl | 22 | execve |
| 7 | close | 23 | getpid |
| 8 | socket | 25 | socketpair |
| 9 | bind | 26 | ftruncate |
| 10 | listen | 27 | dup |
| 11 | accept | 28 | dup2 |
| 12 | connect | 29 | pipe |
| 13 | poll | 30 | lseek |
| 14 | memfd_create | 31 | meminfo |
| 15 | unlink | 32 | sigaction |
| 16 | munmap | 33 | sigreturn |
| | | 34 | futex |
| | | 35 | set_tls |
| | | 36 | clockgettime |
| | | 37 | nanosleep |

Além delas, a camada de compatibilidade atende a ABI Linux x86-64
completa usada pelo musl (via instrução `syscall`).

## Linux x86-64 ELF Compatibility

O OvsbK executa nativamente binários **ELF64 static-PIE ligados com
musl**, do "Hello World" ao **X.Org Server (Xfbdev)**:

- **ELF loader** (`compat/linux/elf.rs`): PT_LOAD no espaço compartilhado,
  slots ET_DYN com refcount, stack com argc/argv/envp/auxv
- **Tradução de syscalls** (`compat/linux/syscalls.rs`): números Linux
  mapeados pras syscalls do TipOS (read=0/write=1/exit_group=231/
  openat=257/readv=19 etc.)
- **TLS**: FS.base salvo/restaurado por processo
- **Processos**: fork real, execve substituindo a imagem, waitpid,
  dup2, pipe, popen
- **stdio do musl**: readv/writev implementados
- **Marco**: o desktop Xfbdev + fvwm + st roda inteiro

## Documentação

| Arquivo | Conteúdo |
|---------|----------|
| `docs/README.md` | Índice da documentação (atual, legado e processos) |
| `docs/desktop-requirements.md` | Requisitos do desktop (RAM, diagnóstico) |
| `docs/init-e-memoria.md` | `/etc/init` e gerenciamento de memória |
| `docs/rootfs-layout.md` | FHS do TipOS e overlay do rootfs |
| `docs/processos/KERNEL.md` | Documentação do kernel legado OvsbMk (histórico) |
| `docs/processos/` | Crônicas, manuais e planos do desenvolvimento |
| `TODO.md` | Roadmap e inventário |

## Licença
- Kernel OvsbK (`OvsbK/`): derivado do OvsbOs, mantido pelo TipGroup
- Userland TipOS (`src/userland/`): MIT

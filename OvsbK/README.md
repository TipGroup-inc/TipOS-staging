# OvsbK — kernel em Rust puro

Kernel de sistema operacional em **Rust puro** (`#![no_std]`, sem
C e sem Zig no kernel). Boot via GRUB (Multiboot2), processos em
Ring 3, paginação, drivers e uma camada de compatibilidade com
binários Linux.

O que o kernel faz:

- Boot Multiboot2 (GRUB) e entrada em Long Mode
- Interrupções (IDT), TSS e syscalls — `int 0x80` (ABI própria) e
  `syscall` (ABI Linux x86-64, via STAR/LSTAR)
- Processos e escalonamento, memória virtual e `mmap`/`memfd`
- Drivers: PIC, PS/2 (teclado e mouse), PCI, virtio-gpu e VESA
  (`/dev/fb0`), relógio (PIT)
- Compatibilidade Linux: carregador ELF estático, `execve`,
  `epoll`/`poll`, `pty`, sockets, `futex`, `tmpfs`
- Validação de ponteiros de userspace (EFAULT)

## Build local

Dependências do host (Ubuntu): `nasm`, Rust via rustup com o
target `x86_64-unknown-none`.

```sh
make            # compila o kernel (build/kernel.elf)
make check      # cargo check --release
```

## O kernel sozinho e o sistema completo

O kernel embute um initramfs com os programas do userland
(shell, X11, BusyBox...). Os arquivos do userland vivem no
repositório **OvsbOs** e o caminho deles é resolvido em tempo de
build (`OVSB_OS_ROOT`, ver `build.rs`): compilado dentro do
OvsbOs, o initramfs vem completo; compilado sozinho aqui, o
initramfs fica vazio e o kernel sobe sem o shell — a ISO
bootável completa é gerada pelo OvsbOs.

## Árvore

```
.
├── Cargo.toml / Cargo.lock / build.rs   # kernel Rust (no-std, x86_64-unknown-none)
├── Makefile                             # build do kernel
├── .cargo/config.toml                   # target bare-metal, linker script
├── .github/workflows/build-kernel.yml   # CI: cargo check + build
├── src/
│   ├── boot/        # boot.asm (Multiboot2), linker.ld
│   ├── kernel/      # main.rs, process.rs, syscall.rs, idt.rs, paging.rs,
│   │                # tmpfs.rs, tty.rs, epoll.rs, socket.rs, pty.rs, ...
│   ├── compat/linux/ # compatibilidade Linux: syscalls, ELF, execve
│   └── drivers/     # virtio_gpu.rs, vesa.rs, pic.rs, pci.rs, ps2_mouse.rs
└── docs/            # documentação por módulo
```

## Repositórios

- **OvsbK** (este): só o kernel, em Rust.
- **OvsbOs**: o sistema operacional completo (kernel + userland).
- Branches das versões antigas: `zig` (versão Zig) neste
  repositório, `c` (versão C) no OvsbOs.

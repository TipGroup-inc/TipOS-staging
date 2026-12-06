# initramfs.rs - Initramfs embutido no kernel (Fase 5)

**Caminho do Código:** `src/kernel/initramfs.rs`
**Linguagem:** Rust (`#![no_std]`)
**Depende de:** [elf.rs](../compat/linux/elf.rs.md) (`load` lê daqui), [syscalls.rs](../compat/linux/syscalls.rs.md) (VFS lê `FILES`/`LINKS`)
**É dependência de:** [syscall.rs](syscall.rs.md) (`do_open`/`do_read` de arquivos), [main.rs](main.rs.md) (`kmain` lança o shell via `spawn_elf("/bin/shell")`)

## 📌 Responsabilidade
- Embutir os ELFs de userland e arquivos no binário do kernel via `include_bytes!` e expô-los como um FS só de leitura (a "árvore" que o VFS Linux (`syscalls.rs`) e o `do_open` nativo leem).

## ⚙️ Detalhes de Implementação
- **`FILES`**: `include_bytes!` de `userland/build/*.elf`: `/bin/shell`, `/bin/hello`, `/bin/linux-hello`, `/bin/linux-tls-test`, `/bin/busybox`, `/hello.txt` (texto "Ola do initramfs ORRA...").
- **`LINKS`**: tabela com 53 symlinks de applets BusyBox (sh, ash, ls, cat, echo, cp, mv, rm, mkdir, rmdir, pwd, uname, env, true, false, sleep, ps, test, touch, clear, hostname, date, whoami, id, head, tail, wc, grep, find, vi, less, more, dmesg, mount, umount, free, uptime, kill, su, login, chmod, ln, which, xargs, sed, awk, tar, gzip, printf, seq, yes, basename, dirname) — todos apontando para `/bin/busybox`.
- **`find(path)`**: busca exata em `FILES` (não segue symlinks — o `elf::load` resolve os links antes via `readlink`). **`readlink(path)`**: alvo do symlink, ou None. **`list_dir`**, **`list_links`**: enumeração para o `getdents64`.
- O `userland/Makefile` copia o BusyBox para `userland/build/busybox` (regra `build/busybox`); o kernel depende do userland (`Makefile` raiz, alvo `userland` phony com receita).

## 🔗 Interligações
- **Conexão com Kernel:** o VFS (`syscalls.rs`) e o `do_open`/`do_read` nativos leem daqui; o `elf::load` carrega os ELFs daqui.
- **Conexão com Userland:** é o "disco" do userland — todos os binários que o shell executa vêm daqui.

## 💡 Notas e Débitos Técnicos
- FS só de leitura (escrita/criação → `-EROFS`); um disco real (FAT32/ext2, Reboot.md §8) é trabalho futuro — o initramfs é o passo intermediário.
- Validado no QEMU 2026-12-03 23:12: `busybox ls /bin` lista as 58 entradas (53 symlinks + 5 arquivos); `cat /hello.txt` lê o arquivo.

# moe moe kyun <3
# Makefile raiz do TipOS ~ agora com o kernel em Rust, hihi!
# Kernel: delega pro OvsbK/ (Rust puro, Makefile interno).
# O OvsbMk/ C+Zig fica guardado como legado, baka~ (não some, só descansa).
# Userland: compila .c → .macho → mcopy pro disk.img.

# Variáveis de caminho
KERNEL_DIR := OvsbK
LEGACY_KERNEL_DIR := OvsbMk
ISO        := TipOS.iso

# Userland do kernel Rust: o OvsbK embute o initramfs via OVSB_OS_ROOT.
# Procura o repo irmão OvsbOs; se não achar, cai no modo stub (sem shell).
# O overlay userland-tipos/ guarda o que o TipOS muda (tipsh + config do
# fvwm com as cores pastel), sem sujar o repo do OvsbOs, hihi~ <3
OVSB_OS_ROOT  ?= $(wildcard $(CURDIR)/../OvsbOs)
USERLAND_DIR  := userland-tipos
TIPOS_USERLAND := $(CURDIR)/$(USERLAND_DIR)
KERNEL_ENV    := $(if $(OVSB_OS_ROOT),OVSB_OS_ROOT=$(OVSB_OS_ROOT),) \
                 TIPOS_USERLAND=$(TIPOS_USERLAND)

# Metas que sempre executam
.PHONY: all kernel iso disk run run-curses run-test clean userland userland-bin test-symlinks test-elf-boot FORCE userland-tipos ovsb-userland

# FORCE: disk.img é reconstruído em todo `make run*` — assim os 4 executáveis
# embutidos (assets/x11-runtime.tar.gz) e o boot.conf mais recentes entram
# na imagem sem depender de timestamp de artefato gerado.
FORCE:

# all: kernel + ISO
all: kernel iso

# userland-tipos: compila o tipsh (shell renomeado) do overlay do TipOS.
userland-tipos:
	$(MAKE) -C $(USERLAND_DIR)

# ovsb-userland: garante os ELFs/fontes/xkb do OvsbOs que o initramfs
# embute. Se o repo irmão não existir, o kernel cai no modo stub.
ovsb-userland:
	@if [ -n "$(OVSB_OS_ROOT)" ] && [ -d "$(OVSB_OS_ROOT)/userland" ]; then \
		$(MAKE) -C "$(OVSB_OS_ROOT)/userland"; \
	else \
		echo "AVISO: OvsbOs não encontrado — initramfs em modo stub, baka~ >_<"; \
	fi

# kernel: compila o kernel Rust do OvsbK ~ cargo build, kyun!
# Passa OVSB_OS_ROOT (userland do OvsbOs) e TIPOS_USERLAND (overlay do
# TipOS) pro build.rs embutir tudo no initramfs, hihi~
kernel: ovsb-userland userland-tipos
	$(KERNEL_ENV) $(MAKE) -C $(KERNEL_DIR)

# iso: gera ISO bootável com o kernel.elf do OvsbK
# (o diretório iso/ do OvsbK já tem o grub.cfg fofinho, hihi~)
iso: kernel
	cp $(KERNEL_DIR)/build/kernel.elf $(KERNEL_DIR)/iso/boot/kernel.elf
	grub-mkrescue -o $(ISO) $(KERNEL_DIR)/iso 2>/dev/null || true

# disk.img: imagem ext2 com a FHS unificada (sem /usr) + dash estatico
# O VFS do kernel prefere ext2; FAT32 so serve de fallback legado.
.PHONY: userland-bin
userland-bin:
	$(MAKE) -C src/userland all

disk.img: userland-bin FORCE
	bash tools/build-dash.sh
	bash tools/build-sleep.sh
	bash tools/build-rootfs.sh

# userland: compila e instala a userland (dash + binarios + FHS)
userland: disk.img
	@echo "✅ Userland compilado (FHS sem /usr, /bin/sh -> dash)"

# test-symlinks: valida o resolvedor ext2 contra imagens reais (host, sem QEMU)
test-symlinks:
	bash tools/test-symlinks.sh

# test-elf-boot: QEMU headless — ELF musl estatico roda da rootfs ext2
test-elf-boot:
	bash tools/test-elf-boot.sh

# RAM do desktop: 1 GiB NÃO é luxo, baka~ >_<
# Os ELFs do userland têm segmentos PT_LOAD em endereços altos fixos
# (st 0x20000000, fvwm 0x32000000, FvwmIconMan 0x33000000, FvwmPager
# 0x35000000, ~0x354908e0 no fim). Com menos de ~896 MB o loader
# escreve em RAM que não existe, X/fvwm/st somem sem erro e sobra só
# o cursor do X na tela. Documentado em docs/desktop-requirements.md.
RUN_RAM ?= 1024M

# run: QEMU com VGA std
run: all disk.img
	qemu-system-x86_64 -vga std -boot order=d -cdrom $(ISO) -m $(RUN_RAM) -serial stdio \
		-drive file=disk.img,format=raw,index=0 

# run-curses: QEMU em modo texto
run-curses: all disk.img
	qemu-system-x86_64 -boot order=d -cdrom $(ISO) -m $(RUN_RAM) -display curses \
		-drive file=disk.img,format=raw,index=0

# run-test: headless — log serial dentro do repositório (build/boot.log)
run-test: all disk.img
	mkdir -p build
	qemu-system-x86_64 -boot order=d -cdrom $(ISO) -m $(RUN_RAM) -no-reboot \
		-drive file=disk.img,format=raw,index=0 \
		-serial file:build/boot.log -display none

# clean: limpa build do kernel novo e do legado também, baka~ >_<
clean:
	$(MAKE) -C $(KERNEL_DIR) clean
	$(MAKE) -C $(USERLAND_DIR) clean
	$(MAKE) -C $(LEGACY_KERNEL_DIR) clean 2>/dev/null || true
	rm -f $(ISO) disk.img
	rm -rf build/

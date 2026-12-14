# moe moe kyun <3
# Userland do kernel Rust (OvsbK) no FHS do TipOS.
#
# Aqui vive só o que o TipOS muda em relação ao OvsbOs:
#   - shell/main.c  → vira /bin/tipsh, com logs fofinhos e caminhos /share
#   - fvwm-config.txt → /home/user/.fvwm/config, com a paleta pastel da Haruna
# O resto (fontes, xkb, binários X11) continua vindo do repo irmão OvsbOs
# via OVSB_OS_ROOT, baka~ >_<

BUILD_DIR := build
CC        ?= gcc
# toolchain musl do host (tools/setup-musl.sh) para o cliente X
MUSL_PREFIX ?= $(HOME)/.local/tipos-musl
MUSL_CC     ?= $(MUSL_PREFIX)/bin/musl-gcc
# runtime X11 do repo (assets/x11-runtime.tar.gz extraido no rootfs)
X11INC ?= $(CURDIR)/../build/rootfs/include
X11LIB ?= $(CURDIR)/../rootfs-extra/lib

# Mesmas flags do userland do OvsbOs (ELF64 estático, sem libc do host).
CFLAGS := -nostdlib -static -no-pie -Os -fno-stack-protector \
          -fno-pie -mno-red-zone -fno-builtin -Wall -Wextra \
          -Wno-unused-parameter -Wl,--build-id=none -I shell

.PHONY: all clean

all: $(BUILD_DIR)/tipsh.elf $(BUILD_DIR)/sigtest.elf $(BUILD_DIR)/futextest.elf $(BUILD_DIR)/ptyshell.elf $(BUILD_DIR)/xwallpaper.elf

# Base 0x03000000 igual à do shell original: o carregador ELF do kernel
# carrega os segmentos PT_LOAD no p_vaddr, sem CR3 separado.
$(BUILD_DIR)/tipsh.elf: shell/main.c shell/font8x8.h link.ld
	@mkdir -p $(BUILD_DIR)
	$(CC) $(CFLAGS) -Ttext=0x03000000 -T link.ld -o $@ shell/main.c

# sigtest: teste da entrega de sinais (SIGTRAP/SIGSEGV). Base 0x02A00000
# (42 MB), livre entre os ELFs do OvsbOs e as stacks em 0x04000000.
$(BUILD_DIR)/sigtest.elf: tests/sigtest.c link.ld
	@mkdir -p $(BUILD_DIR)
	$(CC) $(CFLAGS) -Ttext=0x02A00000 -T link.ld -o $@ tests/sigtest.c

# futextest: fila de espera do futex + timeout. Base 0x02B00000.
$(BUILD_DIR)/futextest.elf: tests/futextest.c link.ld
	@mkdir -p $(BUILD_DIR)
	$(CC) $(CFLAGS) -Ttext=0x02B00000 -T link.ld -o $@ tests/futextest.c

# ptyshell: diagnostico do "st sem shell" — roda /bin/sh -i num pty e
# dumpa no serial o que voltar. Base 0x02C00000.
$(BUILD_DIR)/ptyshell.elf: tests/ptyshell.c link.ld
	@mkdir -p $(BUILD_DIR)
	$(CC) $(CFLAGS) -Ttext=0x02C00000 -T link.ld -o $@ tests/ptyshell.c

# xwallpaper: cliente X minimo que instala o logo como fundo da raiz
# (RetainPermanent: o pixmap sobrevive ao fim do processo).
$(BUILD_DIR)/xwallpaper.elf: wallpaper/xwallpaper.c wallpaper/stb_image.h
	@mkdir -p $(BUILD_DIR)
	$(MUSL_CC) -static -O2 -o $@ wallpaper/xwallpaper.c \
	    -I$(X11INC) -L$(X11LIB) -lX11 -lX11-xcb -lxcb -lXau -lXdmcp

clean:
	rm -rf $(BUILD_DIR)

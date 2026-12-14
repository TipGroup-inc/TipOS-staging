# OvsbK — kernel em Rust puro.
#
# Compila o kernel (build/kernel.elf). A ISO bootavel completa
# (kernel + userland) e gerada pelo repositorio OvsbOs ("Build ISO").
#
# Dependencias do host (Ubuntu): nasm. Rust via rustup (target
# x86_64-unknown-none).

BUILD_DIR := build
TARGET_DIR := target/x86_64-unknown-none/release
KERNEL_BIN := $(TARGET_DIR)/ovsbos-orra
KERNEL := $(BUILD_DIR)/kernel.elf

RUST_SOURCES := $(shell find src -name '*.rs' 2>/dev/null) build.rs Cargo.toml
ASM_SOURCES := $(shell find src -name '*.asm' 2>/dev/null) src/boot/linker.ld

# ELFs do userland embutidos no initramfs (via include_bytes! em
# initramfs.rs): se so um .c do userland mudar, o kernel precisa
# rebuildar — sem isso o `make iso` nao invoca o cargo e a ISO sai
# velha em silencio (bug 2026-12-05: mudar so o shell nao rebuildou
# o kernel e a ISO bootou o shell antigo). No TipOS os ELFs vem do
# overlay userland-tipos/ (tipsh) e do repo irmao OvsbOs.
USERLAND_ELFS := $(shell ls ../userland-tipos/build/*.elf ../OvsbOs/userland/build/*.elf 2>/dev/null)
# Dados do overlay do TipOS embutidos no initramfs (include_bytes! direto):
# mudam sem gerar ELF novo, então entram na dependência do kernel.
OVERLAY_DATA := $(shell ls ../userland-tipos/etc-init 2>/dev/null)

.PHONY: all kernel check clean

all: $(KERNEL)

kernel: $(KERNEL)

check:
	cargo check --release

# Compila o Rust e move o ELF para build/kernel.elf (raiz nunca suja).
# Sem userland aqui, o initramfs fica vazio (modo stub, ver build.rs).
$(KERNEL): $(RUST_SOURCES) $(ASM_SOURCES) $(USERLAND_ELFS) $(OVERLAY_DATA)
	cargo build --release
	mkdir -p $(BUILD_DIR)
	cp $(KERNEL_BIN) $(KERNEL)

clean:
	rm -rf $(BUILD_DIR) target

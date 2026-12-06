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

.PHONY: all kernel check clean

all: $(KERNEL)

kernel: $(KERNEL)

check:
	cargo check --release

# Compila o Rust e move o ELF para build/kernel.elf (raiz nunca suja).
# Sem userland aqui, o initramfs fica vazio (modo stub, ver build.rs).
$(KERNEL): $(RUST_SOURCES) $(ASM_SOURCES)
	cargo build --release
	mkdir -p $(BUILD_DIR)
	cp $(KERNEL_BIN) $(KERNEL)

clean:
	rm -rf $(BUILD_DIR) target

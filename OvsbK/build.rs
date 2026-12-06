// OvsbOS ORRA - build script do kernel.
//
// Monta o bootstrap assembly (NASM) e o injeta na linkagem do rustc.
//
// O script do linker (src/boot/linker.ld) e aplicado via rustflags
// (.cargo/config.toml) com -C link-arg=-Tsrc/boot/linker.ld e
// -C relocation-model=static. O build.rs apenas monta os arquivos .asm e
// passa os objetos para a linkagem do rustc.
//
// O cabecalho Multiboot2 fica nos primeiros bytes do ELF gracas ao linker.ld
// (secao .multiboot escrita primeiro) e ao --build-id=none (nao incluido aqui
// por nao interferir; o script ja posiciona corretamente).
//
// Arquivos ASM montados (Fase 3):
//   src/boot/boot.asm              - bootstrap Multiboot2 + Long Mode
//   src/kernel/syscall_entry.asm   - stubs ISR + entradas int 0x80 / syscall
//   src/kernel/context_switch.asm  - context switch + entrada no Ring 3
//
// Raiz do sistema (OVSB_OS_ROOT): o initramfs embutido
// (src/kernel/initramfs.rs) inclui os arquivos do userland via
// `include_bytes!(concat!(env!("OVSB_OS_ROOT"), "/userland/..."))`,
// ou seja, o caminho do userland nao e mais fixo em `../../userland`.
// A raiz e resolvida aqui, nesta ordem:
//   1. variavel de ambiente OVSB_OS_ROOT (se definida);
//   2. `<manifest_dir>/..` quando contem `userland/` — e o layout do
//      OvsbOs, onde o kernel vive em `kernel/` e o userland na raiz;
//   3. modo stub: kernel sozinho (repositorio OvsbK, sem userland).
//      Os arquivos embutidos sao criados vazios em
//      `<OUT_DIR>/os-root-stub/` para o build passar; o kernel
//      resultante tem um initramfs vazio (o boot sem userland nao
//      sobe o shell — a ISO completa so existe no OvsbOs).
// A lista de arquivos embutidos e extraida de initramfs.rs (literais
// "/userland/..." e "/xorg-build/..."), entao nao ha lista duplicada.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn assemble(src: &str, out_dir: &str, name: &str) -> String {
    let obj = format!("{out_dir}/{name}.o");
    let status = Command::new("nasm")
        .args(["-f", "elf64", "-o", &obj, src])
        .status()
        .expect("nasm nao encontrado - instale o pacote 'nasm'");
    assert!(status.success(), "nasm falhou ao montar {src}");
    println!("cargo:rerun-if-changed={src}");
    obj
}

/// Extrai de initramfs.rs os caminhos embutidos relativos a raiz do
/// sistema (literais "/userland/..." e "/xorg-build/...").
fn embedded_paths(initramfs_rs: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let bytes = initramfs_rs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if let Some(end) = initramfs_rs[i + 1..].find('"') {
                let lit = &initramfs_rs[i + 1..i + 1 + end];
                if lit.starts_with("/userland/") || lit.starts_with("/xorg-build/") {
                    paths.push(lit.to_string());
                }
                i += end + 2;
                continue;
            }
        }
        i += 1;
    }
    paths.sort();
    paths.dedup();
    paths
}

fn main() {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR definido pelo cargo");
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");

    let boot_obj = assemble("src/boot/boot.asm", &out_dir, "boot");
    let syscall_entry_obj =
        assemble("src/kernel/syscall_entry.asm", &out_dir, "syscall_entry");
    let context_switch_obj =
        assemble("src/kernel/context_switch.asm", &out_dir, "context_switch");

    // Passa os objetos para a linkagem do rustc.
    println!("cargo:rustc-link-arg={boot_obj}");
    println!("cargo:rustc-link-arg={syscall_entry_obj}");
    println!("cargo:rustc-link-arg={context_switch_obj}");
    println!("cargo:rerun-if-changed=src/boot/linker.ld");

    // --- Raiz do sistema (OVSB_OS_ROOT) ---
    let initramfs_rs = fs::read_to_string(
        Path::new(&manifest_dir).join("src/kernel/initramfs.rs"),
    )
    .expect("src/kernel/initramfs.rs legivel");
    let paths = embedded_paths(&initramfs_rs);

    let os_root: PathBuf = if let Ok(v) = env::var("OVSB_OS_ROOT") {
        PathBuf::from(v)
    } else if Path::new(&manifest_dir).join("userland").is_dir() {
        // Layout pre-reestruturacao: o kernel esta na raiz do OvsbOs.
        Path::new(&manifest_dir).canonicalize().unwrap_or(manifest_dir.into())
    } else {
        let parent = Path::new(&manifest_dir).join("..");
        if parent.join("userland").is_dir() {
            parent.canonicalize().unwrap_or(parent)
        } else {
            // Modo stub (OvsbK sozinho): cria arquivos vazios para
            // cada caminho embutido, para o build passar.
            let stub = Path::new(&out_dir).join("os-root-stub");
            for rel in &paths {
                let p = stub.join(rel.trim_start_matches('/'));
                if let Some(dir) = p.parent() {
                    fs::create_dir_all(dir).ok();
                }
                if !p.exists() {
                    fs::write(&p, b"").ok();
                }
            }
            stub
        }
    };
    println!("cargo:rustc-env=OVSB_OS_ROOT={}", os_root.display());
    println!("cargo:rerun-if-env-changed=OVSB_OS_ROOT");
    println!("cargo:rerun-if-changed=src/kernel/initramfs.rs");
    for rel in &paths {
        let p = os_root.join(rel.trim_start_matches('/'));
        if p.exists() {
            println!("cargo:rerun-if-changed={}", p.display());
        }
    }
}

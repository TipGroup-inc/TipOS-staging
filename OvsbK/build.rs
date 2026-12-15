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
        Path::new(&manifest_dir)
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(&manifest_dir))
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

    // --- Overlay do TipOS (tipsh + config do fvwm) ---
    //
    // moe moe kyun <3 ~ o TipOS não edita o repo irmão OvsbOs: ele tem
    // um overlay próprio em ../userland-tipos/ com o shell renomeado
    // pra tipsh e a config do fvwm no FHS do TipOS. Se o overlay ainda
    // não foi compilado (ou não existe), cai no shell/config do OvsbOs
    // pra não quebrar o boot, baka~ >_<
    let tipos_root: PathBuf = env::var("TIPOS_USERLAND")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(&manifest_dir).join("../userland-tipos"));
    let shell_data = pick_file(
        &[
            &tipos_root.join("build/tipsh.elf"),
            &os_root.join("userland/build/shell.elf"),
        ],
        &out_dir,
        "build/tipsh.elf",
    );
    let fvwm_config = pick_file(
        &[
            &tipos_root.join("fvwm-config.txt"),
            &os_root.join("userland/fvwm-config.txt"),
        ],
        &out_dir,
        "fvwm-config.txt",
    );
    // Script de boot /etc/init (lido e executado pelo tipsh). Vive só no
    // overlay; sem ele o stub fica vazio e o tipsh cai no prompt.
    let init_script = pick_file(&[&tipos_root.join("etc-init")], &out_dir, "etc-init");
    // sigtest: teste da entrega de sinais do kernel (SIGTRAP/SIGSEGV).
    let sigtest = pick_file(&[&tipos_root.join("build/sigtest.elf")], &out_dir, "build/sigtest.elf");
    // futextest: teste da fila de espera do futex + timeout.
    let futextest =
        pick_file(&[&tipos_root.join("build/futextest.elf")], &out_dir, "build/futextest.elf");
    // jvm: libjvm linkado (stripped) p/ o bring-up do HotSpot no TipOS.
    let jvm = pick_file(&[&tipos_root.join("build/jvm.elf")], &out_dir, "build/jvm.elf");
    // ptyshell: diagnostico do shell rodando num pty (st sem shell).
    let ptyshell = pick_file(
        &[&tipos_root.join("build/ptyshell.elf")],
        &out_dir,
        "build/ptyshell.elf",
    );
    // modules: jimage com o java.base (gerado por scripts/make-jimage.py).
    let modules = pick_file(&[&tipos_root.join("build/modules")], &out_dir, "build/modules");
    // Base de locales do X: o musl reporta C.UTF-8; o libX11 abre
    // locale.alias + locale.dir e carrega o XLC_LOCALE do locale mapeado.
    // Sem esses arquivos ele reclama "X does not support locale C.UTF-8".
    let xlocale_dir = Path::new(&manifest_dir).join("../rootfs-extra/share/X11/locale");
    let xlocale_alias = pick_file(&[&xlocale_dir.join("locale.alias")], &out_dir, "locale.alias");
    let xlocale_dirfile = pick_file(&[&xlocale_dir.join("locale.dir")], &out_dir, "locale.dir");
    let xlc_locale = pick_file(
        &[&xlocale_dir.join("en_US.UTF-8/XLC_LOCALE")],
        &out_dir,
        "XLC_LOCALE",
    );
    // xterm real (build em /tmp, binario em userland-tipos/build)
    let xterm = pick_file(&[&tipos_root.join("build/xterm.elf")], &out_dir, "build/xterm.elf");
    // nano 9.3 (musl estatico + ncurses do sysroot, base 0x27000000)
    let nano = pick_file(&[&tipos_root.join("build/nano.elf")], &out_dir, "build/nano.elf");
    // Toca Desktop (repo toca-desktop, `make tipos`): toca 0x28000000,
    // toca-notifica 0x2A000000, toca-sonda 0x2B000000.
    let toca = pick_file(&[&tipos_root.join("build/toca.elf")], &out_dir, "build/toca.elf");
    let toca_notifica =
        pick_file(&[&tipos_root.join("build/toca-notifica.elf")], &out_dir, "build/toca-notifica.elf");
    let toca_sonda =
        pick_file(&[&tipos_root.join("build/toca-sonda.elf")], &out_dir, "build/toca-sonda.elf");
    // wallpaper do X (logo do TipOS composto)
    let wallpaper = pick_file(
        &[&Path::new(&manifest_dir).join("../assets/tipos-wallpaper.png")],
        &out_dir,
        "tipos-wallpaper.png",
    );
    // Hello.java: fonte de exemplo em /home/user (o .class vai no jimage)
    let hello_src = pick_file(&[&tipos_root.join("home/Hello.java")], &out_dir, "Hello.java");
    println!("cargo:rustc-env=TIPOS_SHELL_DATA={}", shell_data.display());
    println!("cargo:rustc-env=TIPOS_FVWM_CONFIG={}", fvwm_config.display());
    println!("cargo:rustc-env=TIPOS_INIT={}", init_script.display());
    println!("cargo:rustc-env=TIPOS_SIGTEST={}", sigtest.display());
    println!("cargo:rustc-env=TIPOS_FUTEXTEST={}", futextest.display());
    println!("cargo:rustc-env=TIPOS_JVM={}", jvm.display());
    println!("cargo:rustc-env=TIPOS_PTYSHELL={}", ptyshell.display());
    println!("cargo:rustc-env=TIPOS_MODULES={}", modules.display());
    println!("cargo:rustc-env=TIPOS_HELLO={}", hello_src.display());
    println!("cargo:rustc-env=TIPOS_WALLPAPER={}", wallpaper.display());
    println!("cargo:rustc-env=TIPOS_XTERM={}", xterm.display());
    println!("cargo:rustc-env=TIPOS_NANO={}", nano.display());
    println!("cargo:rustc-env=TIPOS_TOCA={}", toca.display());
    println!("cargo:rustc-env=TIPOS_TOCA_NOTIFICA={}", toca_notifica.display());
    println!("cargo:rustc-env=TIPOS_TOCA_SONDA={}", toca_sonda.display());
    println!("cargo:rustc-env=TIPOS_XLOCALE_ALIAS={}", xlocale_alias.display());
    println!("cargo:rustc-env=TIPOS_XLOCALE_DIR={}", xlocale_dirfile.display());
    println!("cargo:rustc-env=TIPOS_XLC_LOCALE={}", xlc_locale.display());
    println!("cargo:rerun-if-env-changed=TIPOS_USERLAND");
    for p in [&shell_data, &fvwm_config, &init_script, &sigtest, &futextest, &jvm, &ptyshell, &modules, &hello_src, &wallpaper, &xlocale_alias, &xlocale_dirfile, &xlc_locale, &xterm, &nano, &toca, &toca_notifica, &toca_sonda] {
        println!("cargo:rerun-if-changed={}", p.display());
    }
}

/// Escolhe o primeiro arquivo que existe (overlay do TipOS → userland do
/// OvsbOs). Se nenhum existir, cria um stub vazio para o `include_bytes!`
/// do initramfs não explodir no build, kyun~
fn pick_file(candidates: &[&Path], out_dir: &str, name: &str) -> PathBuf {
    for p in candidates {
        if p.is_file() {
            return p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        }
    }
    let stub = Path::new(out_dir).join("tipos-stub").join(name);
    if let Some(dir) = stub.parent() {
        fs::create_dir_all(dir).ok();
    }
    fs::write(&stub, b"").ok();
    stub
}

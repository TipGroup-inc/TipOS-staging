// OvsbOS ORRA - Carregador ELF64 (binfmt) + pilha de userland (Fase 5).
//
// Carrega ELFs estaticos (e, com PT_INTERP, o interpretador) do
// initramfs para a memoria identity-mapped e monta a pilha System V
// (argc/argv/envp/auxv). Sem isso, um binario Linux nem comeca
// (Reboot.md §8.2).
//
// Regras:
//   - so PT_LOAD e carregado (filesz copiado, resto zerado = .bss);
//   - p_vaddr precisa estar em RAM livre: >= 0x00400000 (binarios
//     Linux nao-PIE carregam em 0x400000), < 0x40000000, fora do
//     kernel (0x06800000..0x10000000) e fora das arenas
//     (0x04000000..0x06800000: stacks, mmap, arena anonima);
//   - `execve` REUTILIZA o PCB atual (mesmo pid, como no POSIX): o
//     frame de interrupcao da syscall e reescrito para o entry point
//     novo (ver syscall.rs `do_execve`);
//   - `spawn_elf` cria um processo NOVO (usado pelo kmain para o shell
//     e pelo servidor X para lancar clientes, via fork+execve).
//
// **Caminho do Codigo:** `src/compat/linux/elf.rs`
// **Depende de:** [../../kernel/initramfs.rs](../../kernel/initramfs.rs),
//   [../../kernel/process.rs](../../kernel/process.rs.md)
// **E dependencia de:** [../../kernel/syscall.rs](../../kernel/syscall.rs.md)
//   (execve nativo), [star.rs](star.rs.md) (execve Linux)

use crate::initramfs;
use crate::process;
use crate::syscall::user_cstr_copy;

const EI_MAG0: usize = 0;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const EM_X86_64: u16 = 62;
const PT_LOAD: u32 = 1;
const PT_INTERP: u32 = 3;

const AT_NULL: u64 = 0;
const AT_PHDR: u64 = 3;
const AT_PHENT: u64 = 4;
const AT_PHNUM: u64 = 5;
const AT_PAGESZ: u64 = 6;
const AT_ENTRY: u64 = 9;

pub struct Loaded {
    pub entry: u64,
    /// Entry do programa (quando ha interpretador, AT_ENTRY).
    pub at_entry: u64,
    /// Endereco dos program headers do PROGRAMA (base + e_phoff).
    /// O musl (PIE/static-pie e ld-musl) precisa de AT_PHDR/AT_PHNUM
    /// para se relocar; sem eles o programa trava antes da 1a syscall
    /// (bug encontrado 2026-12-04: Xfbdev e dynhello nao faziam nenhuma
    /// syscall Linux apos o execve).
    pub phdr: u64,
    /// Numero de program headers do programa.
    pub phnum: u64,
    /// Fim dos segmentos carregados (base do brk).
    pub brk_base: usize,
    /// Base do slot ET_DYN (0 p/ ET_EXEC). O PCB guarda e libera no
    /// exit; o fork compartilha (+1 ref).
    pub dyn_base: u64,
}

fn rd16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn rd32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn rd64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

fn vaddr_ok(va: u64) -> bool {
    // Binarios Linux nao-PIE carregam em 0x400000 (BusyBox musl
    // estatico); os ELFs do ORRA usam 0x02000000+. Abaixo de 4 MB
    // fica o legado/BIOS (0..1 MB) — nunca carregar la. Exclui as
    // arenas (stacks de usuário 0x04000000 + arena anônima até
    // 0x16000000) e a faixa do kernel/stacks/frames até 0x20000000
    // (base do kernel em linker.ld = 0x16000000; 0x20000000 é o st).
    va >= 0x0040_0000
        && va < 0x4000_0000
        // stacks de usuario + arena anonima (agora ate 0x20000000)
        && !(0x0400_0000..0x2000_0000).contains(&va)
        // kernel + heap + stacks de kernel (base 0x20000000 no
        // linker.ld) ate o jvm fixo em 0x25fff000
        && !(0x2000_0000..0x25ff_f000).contains(&va)
}

/// Carrega os segmentos PT_LOAD de `bytes` na memoria. Retorna
/// (entry, brk_base) ou None (ELF invalido / fora da RAM livre).
// Bases de carga p/ ELFs ET_DYN (PIE / shared object, ex.: ld-musl e
// binarios dinamicos). ET_EXEC carrega no p_vaddr absoluto (base 0);
// ET_DYN carrega em base + p_vaddr. Regioes livres no espaco user
// (< 1 GB, acima do kernel 0x06800000..0x10000000 e das arenas).
// Programa dinamico em 0x10000000, interpretador em 0x20000000.
// Sem isso, o ld-musl (LOAD em vaddr 0) falhava o vaddr_ok e nenhum
// binario dinamico (Xorg, Openbox dinamico, etc.) rodava.
// Implementado 2026-12-04 (Fase 6, Xorg real).
const ET_DYN_PROG_BASE: u64 = 0x3600_0000;
const ET_DYN_INTERP_BASE: u64 = 0x3E00_0000;

/// Slots p/ ET_DYN (2026-12-04): o espaco de endereco e COMPARTILHADO
/// (um unico pml4 global — ver PROGRESS.md). Dois ET_DYN na mesma base
/// se sobrescrevem, como dois ET_EXEC em 0x400000. Cada carga ET_DYN
/// pega um slot proprio de 32 MB (0x10000000..0x40000000 = 24 slots),
/// com refcount: o fork compartilha o slot do pai (+1) e o exit libera
/// (-1); o execve libera o slot antigo depois de carregar o novo.
/// Sem isso, o Xfbdev (ET_EXEC 0x400000) morria assim que um filho
/// execveava outro ET_EXEC — e o static-PIE era a unica saida.
/// Causa raiz do spin do ET_DYN (2026-12-04): 0x10000000 = 256 MB,
/// EXATAMENTE o fim da RAM com `-m 256` — os segmentos eram "copiados"
/// para fora da RAM (buraco PCI) e a CPU executava zeros. Com `-m 1024`
/// o `hello static-pie OK` apareceu. O Makefile e o qemu-test.py usam
/// `-m 1024` por isso; com `-m 256` o ET_DYN volta a falhar.
/// O slot 8 (0x20000000) e reservado p/ o interpretador (ld-musl).
pub const ET_DYN_SLOT_SIZE: u64 = 0x200_0000;
pub const ET_DYN_SLOT_COUNT: usize = 4;
static mut ET_DYN_SLOTS: [u32; ET_DYN_SLOT_COUNT] = [0; ET_DYN_SLOT_COUNT];

/// Aloca um slot livre p/ um ET_DYN (refcount 1). None se esgotado.
pub fn dyn_slot_alloc() -> Option<u64> {
    unsafe {
        for i in 0..ET_DYN_SLOT_COUNT {
            let base = ET_DYN_PROG_BASE + (i as u64) * ET_DYN_SLOT_SIZE;
            if base == ET_DYN_INTERP_BASE {
                continue;
            }
            if ET_DYN_SLOTS[i] == 0 {
                ET_DYN_SLOTS[i] = 1;
                return Some(base);
            }
        }
    }
    None
}

/// fork: o filho compartilha o slot do pai (+1 ref).
pub fn dyn_slot_share(base: u64) {
    if base == 0 {
        return;
    }
    unsafe {
        let i = ((base - ET_DYN_PROG_BASE) / ET_DYN_SLOT_SIZE) as usize;
        if i < ET_DYN_SLOT_COUNT {
            ET_DYN_SLOTS[i] = ET_DYN_SLOTS[i].saturating_add(1);
        }
    }
}

/// exit/execve: libera uma referencia ao slot (saturado em 0).
pub fn dyn_slot_release(base: u64) {
    if base == 0 {
        return;
    }
    unsafe {
        let i = ((base - ET_DYN_PROG_BASE) / ET_DYN_SLOT_SIZE) as usize;
        if i < ET_DYN_SLOT_COUNT {
            ET_DYN_SLOTS[i] = ET_DYN_SLOTS[i].saturating_sub(1);
        }
    }
}

fn load_segments(bytes: &[u8], base: u64) -> Option<(u64, usize, u64)> {
    if bytes.len() < 64 {
        return None;
    }
    if bytes[EI_MAG0..EI_MAG0 + 4] != [0x7F, b'E', b'L', b'F'] {
        return None;
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        return None; // so ELF64 little-endian
    }
    let ty = rd16(bytes, 16);
    if ty != ET_EXEC && ty != ET_DYN {
        return None;
    }
    if rd16(bytes, 18) != EM_X86_64 {
        return None;
    }
    let entry = base + rd64(bytes, 24);
    let phoff = rd64(bytes, 32) as usize;
    let phentsize = rd16(bytes, 54) as usize;
    let phnum = rd16(bytes, 56) as usize;
    if phoff == 0 || phentsize < 56 || phnum == 0 || phnum > 16 {
        return None;
    }
    let mut brk_base: usize = 0;
    let mut interp: Option<&[u8]> = None;
    for i in 0..phnum {
        let ph = phoff + i * phentsize;
        if ph + 56 > bytes.len() {
            return None;
        }
        let p_type = rd32(bytes, ph);
        if p_type == PT_INTERP {
            let off = rd64(bytes, ph + 8) as usize;
            // p_filesz esta em ph+32 (NAO ph+16, que e p_vaddr — para o
            // dynhello o p_vaddr e 0x270=624, que e > 256 e fazia o loader
            // rejeitar o ELF inteiro; bug encontrado 2026-12-04).
            let size = rd64(bytes, ph + 32) as usize;
            if off + size > bytes.len() || size == 0 || size > 256 {
                return None;
            }
            interp = Some(&bytes[off..off + size]);
            continue;
        }
        if p_type != PT_LOAD {
            continue;
        }
        let offset = rd64(bytes, ph + 8) as usize;
        let vaddr = base + rd64(bytes, ph + 16);
        let filesz = rd64(bytes, ph + 32) as usize;
        let memsz = rd64(bytes, ph + 40) as usize;
        // Segmento vazio (ex.: .data sem conteudo — o link.ld com PHDRS
        // emite um LOAD RW vazio para programas sem dados): nao contribui
        // nada; pula em vez de rejeitar o ELF inteiro. Sem isso, o
        // execve de hello/linux-hello falhava (2o LOAD vaddr=0, memsz=0).
        if memsz == 0 {
            continue;
        }
        if !vaddr_ok(vaddr) || !vaddr_ok(vaddr + memsz as u64 - 1) {
            return None;
        }
        if offset + filesz > bytes.len() {
            return None;
        }
        // Carregamento dinamico (2026-12-12): se o segmento cai acima da
        // RAM fisica real (ex.: fvwm em 0x32000000 com 230 MB), mapeia o
        // vaddr para frames baixos. Abaixo do limite é no-op (identidade).
        if !crate::paging::ensure_dynamic_range(vaddr as usize, memsz) {
            return None;
        }
        unsafe {
            let dst = vaddr as *mut u8;
            core::ptr::copy_nonoverlapping(bytes.as_ptr().add(offset), dst, filesz);
            if memsz > filesz {
                // Guarda (crash xstart 2026-12-04): o zeramento do BSS
                // nao pode alcancar a arena de stacks de kernel
                // (0x07000000..) — senao o frame de retorno da syscall
                // de um processo e destruido e o `iretq` pula p/ 0.
                let zaddr = (vaddr as usize) + filesz;
                let zsize = memsz - filesz;
                if zsize != 0 && zaddr < 0x0708_0000 && zaddr + zsize > 0x0700_0000 {
                    crate::serial_write_str("ZERO-OVERLAP elf-bss addr=0x");
                    crate::serial_write_hex(zaddr);
                    crate::serial_write_str(" size=0x");
                    crate::serial_write_hex(zsize);
                    crate::serial_write_str(" pid=");
                    crate::serial_write_num(crate::process::current_pid());
                    crate::serial_write_str("\n");
                    loop {
                        core::arch::asm!("cli; hlt", options(nomem, nostack, preserves_flags));
                    }
                }
                core::ptr::write_bytes(dst.add(filesz), 0, memsz - filesz);
            }
        }
        let end = (vaddr as usize) + memsz;
        if end > brk_base {
            brk_base = end;
        }
    }
    if brk_base == 0 {
        return None;
    }
    // Interpretador dinamico: carrega ele e o entry vira o dele.
    // (jump_entry, brk_base, prog_entry) — prog_entry e o entry do
    // programa (p/ o AT_ENTRY do auxv), mesmo com interpretador.
    if let Some(interp_path) = interp {
        let mut name = [0u8; 256];
        let n = core::cmp::min(interp_path.len(), 255);
        name[..n].copy_from_slice(&interp_path[..n]);
        // O caminho vem com NUL; corta nele.
        let mut len = 0;
        while len < n && name[len] != 0 {
            len += 1;
        }
        let path = core::str::from_utf8(&name[..len]).ok()?;
        let interp_bytes = initramfs::find(path)?;
        // Base do interpretador: ET_DYN -> regiao propria; ET_EXEC -> 0.
        let ity = rd16(interp_bytes, 16);
        let ibase = if ity == ET_DYN {
            ET_DYN_INTERP_BASE
        } else {
            0
        };
        let (interp_entry, _, _) = load_segments(interp_bytes, ibase)?;
        return Some((interp_entry, brk_base, entry));
    }
    Some((entry, brk_base, entry))
}

/// Carrega um ELF do initramfs. Retorna Loaded ou None.
pub fn load(path: &str) -> Option<Loaded> {
    // Resolve symlinks (ex.: /bin/ls -> /bin/busybox): o `find` so
    // olha FILES; sem isso o execve de um applet via symlink falha
    // e o `sh` retorna 127 para qualquer comando externo. Max 8.
    let mut cur = path;
    let mut resolved = [0u8; 256];
    for _ in 0..8 {
        match initramfs::readlink(cur) {
            Some(target) => {
                let t = target.as_bytes();
                let n = core::cmp::min(t.len(), 255);
                resolved[..n].copy_from_slice(&t[..n]);
                cur = match core::str::from_utf8(&resolved[..n]) {
                    Ok(s) => s,
                    Err(_) => return None,
                };
            }
            None => break,
        }
    }
    let bytes = initramfs::find(cur)?;
    // moe moe kyun <3 ~ initramfs stub cria arquivo vazio; sem este
    // guarda o rd16(bytes, 16) estoura o índice e o kernel panica, baka~ >_<
    // Com menos que um ELF64 header mínimo, nem tenta: devolve None e o
    // boot segue felizinho (o main só imprime "FALHA (initramfs/ELF)").
    if bytes.len() < 64 {
        return None;
    }
    // Base do programa: ET_DYN (PIE) -> slot proprio (refcount);
    // ET_EXEC -> 0. Sem slot livre, o execve falha (ENOMEM).
    let ty = rd16(bytes, 16);
    let (base, dyn_base) = if ty == ET_DYN {
        match dyn_slot_alloc() {
            Some(b) => (b, b),
            None => return None,
        }
    } else {
        (0, 0)
    };
    let (entry, brk_base, at_entry) = match load_segments(bytes, base) {
        Some(t) => t,
        None => {
            // Falha apos alocar o slot: devolve (senao vaza 32 MB).
            if dyn_base != 0 {
                dyn_slot_release(dyn_base);
            }
            return None;
        }
    };
    // AT_PHDR/AT_PHNUM: o musl (PIE/static-pie e ld-musl) precisa deles
    // para se relocar; sem eles o programa trava antes da 1a syscall.
    // phdr = base_de_carga + e_phoff (offset 32), phnum = e_phnum
    // (offset 56). A base de carga NAO e 0 p/ ET_EXEC: e o p_vaddr do
    // primeiro PT_LOAD (0x02800000, 0x30000000...). Antes o ET_EXEC
    // usava base=0 e o AT_PHDR saia 0x40 — o musl lia lixo no
    // dl_iterate_phdr (dladdr falhava, build_id NULL, o Mesa travava
    // no virgl_disk_cache_create com note NULL). P/ ET_DYN a base e
    // o slot alocado (como antes).
    let phdr_base = if ty == ET_DYN {
        base
    } else {
        let phoff = rd64(bytes, 32) as usize;
        let phentsize = rd16(bytes, 54) as usize;
        let phnum0 = rd16(bytes, 56) as usize;
        let mut fb = 0u64;
        for i in 0..phnum0 {
            let ph = phoff + i * phentsize;
            if ph + 56 > bytes.len() {
                break;
            }
            if rd32(bytes, ph) == PT_LOAD {
                fb = rd64(bytes, ph + 16);
                break;
            }
        }
        fb
    };
    let phdr = phdr_base + rd64(bytes, 32);
    let phnum = rd16(bytes, 56) as u64;
    Some(Loaded {
        entry,
        at_entry,
        brk_base,
        phdr,
        phnum,
        dyn_base,
    })
}

/// Monta a pilha System V no topo da stack dada.
/// `argv`/`envp` sao fatias de strings ja copiadas (kernel).
/// Retorna o RSP inicial (16-alinhado), ou 0 em falha.
pub fn build_stack(
    stack_top: usize,
    argv: &[&[u8]],
    envp: &[&[u8]],
    entry: u64,
    at_entry: u64,
    phdr: u64,
    phnum: u64,
) -> usize {
    // A pilha e montada de cima para baixo num buffer temporario e
    // depois copiada para a stack real (evita escrever ao contrario).
    let mut rsp = stack_top;
    // 1. Strings (argv + envp), do fim para o comeco.
    let mut argv_ptrs: [usize; 32] = [0; 32];
    let mut envp_ptrs: [usize; 32] = [0; 32];
    if argv.len() > 32 || envp.len() > 32 {
        return 0;
    }
    for (i, s) in argv.iter().enumerate() {
        if s.len() + 1 > 256 {
            return 0;
        }
        rsp -= s.len() + 1;
        unsafe {
            core::ptr::copy_nonoverlapping(s.as_ptr(), rsp as *mut u8, s.len());
            *(rsp as *mut u8).add(s.len()) = 0;
        }
        argv_ptrs[i] = rsp;
    }
    for (i, s) in envp.iter().enumerate() {
        if s.len() + 1 > 256 {
            return 0;
        }
        rsp -= s.len() + 1;
        unsafe {
            core::ptr::copy_nonoverlapping(s.as_ptr(), rsp as *mut u8, s.len());
            *(rsp as *mut u8).add(s.len()) = 0;
        }
        envp_ptrs[i] = rsp;
    }
    // 2. auxv + envp + argv + argc, com alinhamento de 16.
    // AT_PHDR/AT_PHENT/AT_PHNUM sao obrigatorios p/ PIE (musl se reloca
    // por eles); sem eles o programa trava antes da 1a syscall.
    let auxv: [(u64, u64); 6] = [
        (AT_PHDR, phdr),
        (AT_PHENT, 56),
        (AT_PHNUM, phnum),
        (AT_PAGESZ, 4096),
        (AT_ENTRY, at_entry),
        (AT_NULL, 0),
    ];
    let mut frame: [u64; 64] = [0; 64];
    let mut n = 0;
    frame[n] = argv.len() as u64;
    n += 1;
    for i in 0..argv.len() {
        frame[n] = argv_ptrs[i] as u64;
        n += 1;
    }
    frame[n] = 0;
    n += 1;
    for i in 0..envp.len() {
        frame[n] = envp_ptrs[i] as u64;
        n += 1;
    }
    frame[n] = 0;
    n += 1;
    for (k, v) in auxv {
        frame[n] = k;
        frame[n + 1] = v;
        n += 2;
    }
    let _ = entry;
    let bytes = n * 8;
    rsp -= bytes;
    rsp &= !15usize;
    unsafe {
        core::ptr::copy_nonoverlapping(frame.as_ptr() as *const u8, rsp as *mut u8, bytes);
    }
    rsp
}

/// Lanca um ELF do initramfs como processo NOVO. `argv` sao as
/// strings (a primeira e o caminho). Retorna o pid ou 0 em falha.
pub fn spawn_elf(path: &str, argv: &[&[u8]]) -> usize {
    let loaded = match load(path) {
        Some(l) => l,
        None => return 0,
    };
    let (base, top) = unsafe { process::alloc_user_stack() };
    let rsp = build_stack(top, argv, &[], loaded.entry, loaded.at_entry, loaded.phdr, loaded.phnum);
    if rsp == 0 {
        return 0;
    }
    let pcb = unsafe {
        process::create_user_process_at(
            loaded.entry as usize,
            path,
            rsp,
            base,
            process::USER_STACK_ARENA_SIZE,
        )
    };
    if pcb.is_null() {
        // PCB nao criado: devolve o slot (senao vaza 32 MB).
        if loaded.dyn_base != 0 {
            dyn_slot_release(loaded.dyn_base);
        }
        return 0;
    }
    unsafe {
        // execve troca a imagem: solta os blocos da arena do processo
        // antigo (no fork eles podem ser compartilhados com o pai; o
        // refcount decide se libera de fato). Bits de blocos que já
        // saíram (munmap) não existem mais no bitset.
        process::mem_release_all(pcb);
        (*pcb).brk_base = (loaded.brk_base + 4095) & !4095;
        (*pcb).brk_end = (*pcb).brk_base;
        (*pcb).dyn_base = loaded.dyn_base;
        // execve reseta os handlers de sinal (Linux): os tratados
        // voltam ao default; SIG_IGN continua ignorado. A mascara de
        // bloqueio permanece.
        for i in 0..32 {
            if (*pcb).sig_handler[i] != 1 {
                (*pcb).sig_handler[i] = 0;
            }
            (*pcb).sig_flags[i] = 0;
            (*pcb).sig_restorer[i] = 0;
        }
        (*pcb).pid
    }
}

/// Copia o argv do userland (ponteiros + strings) para buffers do
/// kernel. `argv_ptr` e o endereco do array de ponteiros no userland.
/// Retorna as strings (em buffers estaticos, max 16 args de 256 bytes).
/// Copia um vetor de strings do userland (argv/envp) para buffers
/// estaticos do kernel. `slot` escolhe o buffer: 0=argv, 1=envp.
/// DOIS buffers sao obrigatorios: argv e envp sao copiados em
/// chamadas separadas, e um unico buffer faria o envp sobrescrever
/// o argv (bug real: argv[0] virava "SHLVL=1" e o `sh -c /bin/ls`
/// saia 127 porque o BusyBox nao achava o applet).
pub fn copy_user_argv(
    argv_ptr: usize,
    slot: usize,
) -> Option<([&'static [u8]; 16], usize)> {
    static mut BUFS_A: [[u8; 256]; 16] = [[0; 256]; 16];
    static mut BUFS_B: [[u8; 256]; 16] = [[0; 256]; 16];
    // Ponteiro cru para o buffer escolhido (estatico = 'static).
    // Usar &mut aqui conflita com o borrow checker: o `out` guarda
    // refs 'static para o buffer enquanto o loop ainda escreve nele.
    let base = if slot == 0 {
        core::ptr::addr_of_mut!(BUFS_A) as *mut [u8; 256]
    } else {
        core::ptr::addr_of_mut!(BUFS_B) as *mut [u8; 256]
    };
    let mut out: [&'static [u8]; 16] = [&[]; 16];
    let mut count = 0;
    unsafe {
        let mut i = 0;
        while i < 16 {
            let ptr = crate::syscall::user_ptr_read(argv_ptr + i * 8)?;
            if ptr == 0 {
                break;
            }
            // Filho de fork: a string pode estar na stack do PAI (o
            // ponteiro, guardado no heap compartilhado, nao foi
            // rebaseado no fork). Traduz p/ a stack do filho, que tem
            // a copia feita no fork (antes do pai reutilizar a stack).
            let ptr = crate::process::translate_fork_stack_ptr(ptr);
            let buf = &mut *base.add(i);
            let len = user_cstr_copy(ptr, buf)?;
            out[count] = core::slice::from_raw_parts(
                (*base.add(i)).as_ptr(),
                len,
            );
            count += 1;
            i += 1;
        }
    }
    Some((out, count))
}

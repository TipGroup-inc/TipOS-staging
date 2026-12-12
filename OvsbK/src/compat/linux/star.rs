// OvsbOS ORRA - Modo Linux de syscall: STAR/LSTAR (Fase 3, Reboot.md §8).
//
// Dois modos de syscall no ORRA:
//   - Nativo: `int 0x80`, numeros do Redondo (ver syscall.rs).
//   - Linux (este arquivo): camada `src/compat/linux/` que traduz numeros
//     Linux para o kernel nativo. Entrada pela instrucao `syscall` (nao
//     `int 0x80`), configurada pelos MSRs STAR/LSTAR — e dai que vem o
//     nome `star.rs`.
//
// Como funciona:
//   - `init()` programa EFER.SCE (habilita SYSCALL/SYSRET), STAR (seletores
//     de codigo), LSTAR (endereco do stub `linux_syscall_entry`, em
//     syscall_entry.asm) e FMASK (mascara IF na entrada).
//   - STAR: syscall CS = 0x08 (kernel), sysret CS base = 0x18. O SYSRET
//     deriva CS = base+16 (= 0x28|3) e SS = base+8 (= 0x20|3); por isso a
//     GDT tem um segmento de codigo Ring 3 DUPLICADO em 0x28 (boot.asm) —
//     com CS=0x18/SS=0x20 o SYSRET nao funcionaria (ele exige CS = SS+8).
//   - O stub `linux_syscall_entry` salva os registradores do usuario em
//     `linux_frame` (layout do `Frame` de syscall.rs) e o RIP/RFLAGS/RSP
//     em `linux_user_*` antes de chamar o dispatcher — fork/clone e
//     execve precisam deles (nao ha Frame no caminho `syscall`).
//   - `linux_syscall_dispatch` delega para `syscalls::linux_syscall_dispatch`
//     (a tabela de traducao Linux -> nativo, com o VFS minimo).
//   - TLS: `arch_prctl` SET_FS programa o MSR FS_BASE por processo
//     (PCB.fs_base); o escalonador reprograma o MSR a cada troca para um
//     processo user. Sem isso o musl (BusyBox) leria errno/TLS errado.

use crate::syscall;
use crate::tss;
use core::arch::asm;

const MSR_EFER: u32 = 0xC0000080;
const MSR_STAR: u32 = 0xC0000081;
const MSR_LSTAR: u32 = 0xC0000082;
const MSR_FMASK: u32 = 0xC0000084;
/// MSR da base do segmento FS (TLS do userland, arch_prctl SET_FS).
const MSR_FS_BASE: u32 = 0xC0000100;

/// Bit SCE do EFER (System Call Enable).
const EFER_SCE: u64 = 1;

/// Topo da stack do kernel para o stub `syscall` (lido por syscall_entry.asm).
#[no_mangle]
pub static mut linux_kernel_stack_top: usize = 0;

/// Frame da syscall Linux, salvo pelo stub (mesmo layout do `Frame` de
/// syscall.rs: r15..rax, vector). Lido por fork/clone no dispatcher.
/// O stub escreve antes de reordenar os argumentos; single-core e IF
/// mascarado na entrada, entao o estatico e seguro aqui.
#[no_mangle]
pub static mut linux_frame: [usize; 16] = [0; 16];

/// RIP do usuario no momento da instrucao `syscall` (rcx na entrada).
#[no_mangle]
pub static mut linux_user_rip: usize = 0;

/// RFLAGS do usuario no momento da instrucao `syscall` (r11 na entrada).
#[no_mangle]
pub static mut linux_user_rflags: usize = 0;

/// execve (Linux) deixou um alvo pendente para o stub: o `sysret` deve
/// usar este RIP/RSP em vez dos salvos na entrada (ver syscalls.rs).
#[no_mangle]
pub static mut linux_execve_pending: u64 = 0;
#[no_mangle]
pub static mut linux_execve_rip: usize = 0;
#[no_mangle]
pub static mut linux_execve_rsp: usize = 0;

/// sigreturn (Linux): o stub do `sysret` usa este RIP/RSP/RFLAGS no lugar
/// do contexto salvo na entrada do `syscall` (mesma ideia do execve). O
/// dispatcher ja restaurou os GPRs em `linux_frame`.
#[no_mangle]
pub static mut linux_sigreturn_pending: u64 = 0;
#[no_mangle]
pub static mut linux_sig_rip: usize = 0;
#[no_mangle]
pub static mut linux_sig_rsp: usize = 0;
#[no_mangle]
pub static mut linux_sig_rflags: usize = 0;

/// Prepara o retorno do rt_sigreturn pelo stub (ver syscalls.rs).
pub fn set_sigreturn_target(rip: usize, rsp: usize, rflags: usize) {
    unsafe {
        linux_sig_rip = rip;
        linux_sig_rsp = rsp;
        linux_sig_rflags = rflags;
        linux_sigreturn_pending = 1;
    }
}

// Stub em syscall_entry.asm (entrada da instrucao `syscall`).
extern "C" {
    fn linux_syscall_entry();
}

fn rdmsr(msr: u32) -> u64 {
    let lo: u32;
    let hi: u32;
    unsafe {
        asm!("rdmsr", in("ecx") msr, out("eax") lo, out("edx") hi, options(nomem, nostack, preserves_flags));
    }
    ((hi as u64) << 32) | lo as u64
}

fn wrmsr(msr: u32, value: u64) {
    let lo = value as u32;
    let hi = (value >> 32) as u32;
    unsafe {
        asm!("wrmsr", in("ecx") msr, in("eax") lo, in("edx") hi, options(nomem, nostack, preserves_flags));
    }
}

/// Programa o MSR FS_BASE (TLS do processo user atual).
/// Chamar em Ring 0: o escalonador (process.rs) a cada troca para um
/// processo user, e o execve ao trocar de imagem (FS_BASE volta a 0).
pub fn set_fs_base(base: usize) {
    wrmsr(MSR_FS_BASE, base as u64);
}

/// Le o MSR FS_BASE atual (TLS do processo user atual) — para o
/// arch_prctl ARCH_GET_FS do musl (Fase 5).
pub fn fs_base() -> usize {
    rdmsr(MSR_FS_BASE) as usize
}

/// Atualiza o topo da stack do kernel usada pelo stub `syscall`
/// (o scheduler chama isto a cada troca para um processo user, para
/// cada processo ter a sua stack de kernel — Fase 5).
pub fn set_linux_stack(top: usize) {
    unsafe {
        linux_kernel_stack_top = top;
    }
}

/// Programa EFER.SCE + STAR + LSTAR + FMASK para a instrucao `syscall`.
///
/// # Safety
/// Escreve MSRs e expoe a entrada `syscall` ao Ring 3. Chamar uma vez,
/// em Ring 0, depois de `tss::init()` (a stack do stub e o topo da irq_stack).
pub unsafe fn init() {
    linux_kernel_stack_top = tss::irq_stack_top();
    wrmsr(MSR_LSTAR, (linux_syscall_entry as *const () as usize) as u64);
    // STAR: bits 47:32 = CS do syscall (0x08, kernel);
    // bits 63:48 = base do sysret (0x18 -> CS 0x28|3, SS 0x20|3).
    wrmsr(MSR_STAR, (0x08u64 << 32) | (0x18u64 << 48));
    wrmsr(MSR_FMASK, 0x200); // mascara IF na entrada do `syscall`
    wrmsr(MSR_EFER, rdmsr(MSR_EFER) | EFER_SCE);
}

/// Frame da syscall Linux atual (registradores do usuario, salvos pelo
/// stub). Usado por fork/clone, que nao tem Frame no caminho `syscall`.
pub fn user_frame() -> *const syscall::Frame {
    core::ptr::addr_of!(linux_frame) as *const [usize; 16] as *const syscall::Frame
}

/// Contexto de retorno do usuario no caminho `syscall`:
/// [RIP, CS, RFLAGS, RSP, SS] — para o frame de iretq do filho no fork.
/// CS/SS sao os seletores Ring 3 do iretq (0x1B/0x23); o pai volta por
/// sysret (0x2B/0x23), o filho entra por iretq — ambos validos.
pub fn user_ret_ctx() -> [usize; 5] {
    unsafe {
        [
            linux_user_rip,
            0x1B,
            linux_user_rflags,
            crate::syscall::linux_user_rsp(),
            0x23,
        ]
    }
}

/// Registra o alvo do execve (Linux) para o stub: apos o dispatcher, o
/// `sysret` usa este RIP/RSP (e RFLAGS 0x202) em vez dos salvos.
pub fn set_execve_target(rip: usize, rsp: usize) {
    unsafe {
        linux_execve_rip = rip;
        linux_execve_rsp = rsp;
        linux_execve_pending = 1;
    }
}

fn errno(e: i64) -> u64 {
    e as u64
}

/// Tradutor Linux -> nativo, chamado pelo stub `linux_syscall_entry`.
/// Assinatura System V (o stub reordena arg4 de r10 para rcx):
/// (num, a1, a2, a3, a4, a5, a6) -> retorno em rax (negativo = -errno).
/// A tabela vive em `syscalls.rs` (VFS minimo + traducao completa).
#[no_mangle]
pub extern "C" fn linux_syscall_dispatch(
    num: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
) -> u64 {
    crate::compat::linux::syscalls::linux_syscall_dispatch(num, a1, a2, a3, a4, a5, a6)
}

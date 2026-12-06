// OvsbOS ORRA - Processo de teste em Ring 3 (Fase 3).
//
// Roda via enter_userland com um frame de iretq (process::create_user_process).
// Prova, no QEMU:
//   1. write nativo (int 0x80, num 2) — deve imprimir no serial;
//   2. EFAULT: write(1, buf=1, 5) deve retornar -14, nunca Page Fault;
//   3. yield (int 0x80, num 17) — exercita o escalonador;
//   4. write via instrucao `syscall` do modo Linux (num 1);
//   5. exit(0) nativo — nunca retorna (o kernel marca ZOMBIE e escala).
//
// Nao usa libc nem heap: so asm inline e buffers estaticos em .rodata
// (identity-mapped como user). Nenhuma instrucao privilegiada aqui:
// `cli`/`hlt` dariam #GP em Ring 3 — o fallback apos o exit e `spin_loop`.

use core::arch::asm;

static MSG_OK: &[u8] = b"Fase 3 - syscall write OK\n";
static MSG_LINUX: &[u8] = b"Fase 3 - linux syscall OK\n";
static MSG_EFAULT_OK: &[u8] = b"Fase 3 - EFAULT OK (buf=1 -> -14)\n";
static MSG_EFAULT_FAIL: &[u8] = b"Fase 3 - EFAULT FALHOU\n";

/// int 0x80, ABI nativa: rax=num, rdi/rsi/rdx=args, retorno em rax.
/// O stub do kernel preserva todos os registradores exceto rax.
unsafe fn sys_nativo(num: usize, a1: usize, a2: usize, a3: usize) -> isize {
    let ret: isize;
    asm!(
        "int 0x80",
        inlateout("rax") num as isize => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
        options(nostack, preserves_flags),
    );
    ret
}

/// Instrucao `syscall` (modo Linux): rax=num, rdi/rsi/rdx=args.
/// Clobbera rcx (RIP) e r11 (RFLAGS) por definicao; o stub preserva o
/// resto (r8/r9/r10 podem ser clobberados pelo tradutor Rust).
unsafe fn sys_linux(num: usize, a1: usize, a2: usize, a3: usize) -> isize {
    let ret: isize;
    asm!(
        "syscall",
        inlateout("rax") num as isize => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
        lateout("rcx") _,
        lateout("r11") _,
        lateout("r8") _,
        lateout("r9") _,
        lateout("r10") _,
        options(nostack, preserves_flags),
    );
    ret
}

unsafe fn sys_write_nativo(fd: usize, buf: *const u8, len: usize) -> isize {
    sys_nativo(2, fd, buf as usize, len)
}

/// Entry point do processo de teste (endereco passado a create_user_process).
#[no_mangle]
pub extern "C" fn user_test_entry() -> ! {
    unsafe {
        // 1. write nativo (int 0x80, num 2).
        let _ = sys_write_nativo(1, MSG_OK.as_ptr(), MSG_OK.len());

        // 2. EFAULT: write(1, buf=1, 5) deve retornar -14.
        let r = sys_write_nativo(1, 1 as *const u8, 5);
        if r == -14 {
            let _ = sys_write_nativo(1, MSG_EFAULT_OK.as_ptr(), MSG_EFAULT_OK.len());
        } else {
            let _ = sys_write_nativo(1, MSG_EFAULT_FAIL.as_ptr(), MSG_EFAULT_FAIL.len());
        }

        // 3. yield (int 0x80, num 17) duas vezes.
        let _ = sys_nativo(17, 0, 0, 0);
        let _ = sys_nativo(17, 0, 0, 0);

        // 4. write via `syscall` Linux (num 1).
        let _ = sys_linux(1, 1, MSG_LINUX.as_ptr() as usize, MSG_LINUX.len());

        // 5. exit(0) nativo — nunca retorna.
        let _ = sys_nativo(1, 0, 0, 0);
        loop {
            core::hint::spin_loop();
        }
    }
}

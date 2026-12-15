// TipOS OvsbK - Futex com fila de espera (2026-12-12).
//
// Antes o FUTEX_WAIT era polling (dava a CPU em loop até o valor mudar,
// queimando ciclos) e o FUTEX_WAKE era no-op. Agora o waiter bloqueia de
// verdade (ProcState::Waiting) e o wake o devolve a Running.
//
// KISS: o espaço de endereço é ÚNICO (não há distinção private/shared),
// então a chave é só o endereço. A tabela é fixa (64 waiters) e o lock
// NUNCA é segurado enquanto o processo bloqueia (senão um segundo waiter
// giraria no lock). O timer (IRQ0) acorda waiters com deadline usando
// try_lock: se o lock estiver tomado no momento da IRQ, tenta de novo no
// próximo tick.
//
// **Caminho do Codigo:** `src/kernel/futex.rs`
// **Depende de:** [process.rs](process.rs) (estado da tarefa, escalonador)
// **E dependencia de:** [syscall.rs](syscall.rs),
//   [../compat/linux/syscalls.rs](../compat/linux/syscalls.rs),
//   [../drivers/pic.rs](../drivers/pic.rs) (tick do timer)

use spin::Mutex;

const MAX_WAITERS: usize = 64;

#[derive(Clone, Copy)]
struct Waiter {
    used: bool,
    /// Espaco de endereco do waiter (tgid): o mesmo endereco virtual em
    /// processos diferentes NAO e o mesmo futex.
    asid: usize,
    addr: usize,
    pid: usize,
    /// Endereço do PCB no enfileiramento (usize p/ o static ser Send).
    /// O IRQ usa ele direto: NUNCA varre a lista de processos de dentro
    /// da IRQ (ela pode interromper uma mutação da lista e escrever num
    /// PCB lixo, baka~ >_<).
    pcb: usize,
    /// Deadline em ns (0 = sem timeout).
    deadline_ns: u64,
}

struct Inner {
    waiters: [Waiter; MAX_WAITERS],
}

static INNER: Mutex<Inner> = Mutex::new(Inner {
    waiters: [Waiter {
        used: false,
        asid: 0,
        addr: 0,
        pid: 0,
        pcb: 0,
        deadline_ns: 0,
    }; MAX_WAITERS],
});

/// Lê um timespec relativo (seg, nseg) do user e devolve ns.
fn read_timespec_ns(ptr: usize) -> Option<u64> {
    if ptr == 0 || !crate::syscall::user_range_ok(ptr, 16) {
        return None;
    }
    unsafe {
        let sec = *(ptr as *const i64);
        let nsec = *(ptr as *const i64).add(1);
        if sec < 0 || nsec < 0 || nsec >= 1_000_000_000 {
            return None;
        }
        Some(sec as u64 * 1_000_000_000 + nsec as u64)
    }
}

/// FUTEX_WAIT: se `*addr == val`, bloqueia até um FUTEX_WAKE no mesmo
/// endereço (ou até o deadline, se dado). Retorna 0 (acordou),
/// -EAGAIN (valor mudou), -ETIMEDOUT ou outro -errno.
pub fn wait(addr: usize, val: u32, timeout_ptr: usize) -> isize {
    if addr == 0 || addr & 3 != 0 {
        return -22; // EINVAL
    }
    if !crate::syscall::user_range_ok(addr, 4) {
        return -14; // EFAULT
    }
    let deadline = if timeout_ptr != 0 {
        match read_timespec_ns(timeout_ptr) {
            Some(ns) => crate::drivers::pit::now_ns().saturating_add(ns),
            None => return -14,
        }
    } else {
        0
    };
    // Re-checa o valor SEMPRE antes de dormir (futex clássico): com o lock
    // e o check dentro da mesma janela, sem preempção no meio da syscall,
    // não há wake perdido.
    let mut inner = INNER.lock();
    if unsafe { *(addr as *const u32) } != val {
        return -11; // EAGAIN
    }
    let pid = crate::process::current_pid();
    let asid = crate::process::current_tgid();
    let pcb = unsafe { crate::process::current_pcb_pub() } as usize;
    let mut slot = None;
    for w in inner.waiters.iter_mut() {
        if !w.used {
            w.used = true;
            w.asid = asid;
            w.addr = addr;
            w.pid = pid;
            w.pcb = pcb;
            w.deadline_ns = deadline;
            slot = Some(());
            break;
        }
    }
    if slot.is_none() {
        return -12; // ENOMEM: fila cheia
    }
    unsafe { crate::process::set_proc_state(pid, crate::process::ProcState::Waiting) };
    drop(inner); // NUNCA dormir com o lock na mão
    unsafe { crate::process::scheduler() };
    // Voltou: acordado pelo wake/timer ou sem outro processo (spurious).
    // Se ainda estiver na fila, sai dela (ninguém acordou).
    {
        let mut inner = INNER.lock();
        for w in inner.waiters.iter_mut() {
            if w.used && w.pid == pid && w.addr == addr {
                w.used = false;
            }
        }
    }
    let timedout = deadline != 0 && crate::drivers::pit::now_ns() >= deadline;
    unsafe { crate::process::set_proc_state(pid, crate::process::ProcState::Running) };
    if timedout {
        return -110; // ETIMEDOUT
    }
    0
}

/// FUTEX_WAKE: acorda até `n` waiters do endereço. Retorna quantos.
pub fn wake(addr: usize, n: usize) -> usize {
    let asid = crate::process::current_tgid();
    let mut woken = 0;
    let mut pids = [0usize; MAX_WAITERS];
    {
        let mut inner = INNER.lock();
        for w in inner.waiters.iter_mut() {
            if woken >= n {
                break;
            }
            if w.used && w.addr == addr && w.asid == asid {
                w.used = false;
                pids[woken] = w.pid;
                woken += 1;
            }
        }
    }
    for p in &pids[..woken] {
        unsafe { crate::process::set_proc_state(*p, crate::process::ProcState::Running) };
    }
    woken
}

/// Chamado a cada tick do PIT (IRQ0): acorda waiters cujo deadline passou.
/// Usa try_lock: se a IRQ interrompeu alguém segurando o lock, tenta de
/// novo no próximo tick (1 ms depois) em vez de travar o sistema.
pub fn timer_tick() {
    let now = crate::drivers::pit::now_ns();
    if let Some(mut inner) = INNER.try_lock() {
        for w in inner.waiters.iter_mut() {
            if w.used && w.deadline_ns != 0 && now >= w.deadline_ns {
                w.used = false;
                // Escreve direto no PCB (nunca varre a lista na IRQ).
                let pcb = w.pcb as *mut crate::process::PCB;
                unsafe {
                    if !pcb.is_null() {
                        (*pcb).state = crate::process::ProcState::Running;
                    }
                }
            }
        }
    }
}

/// Remove waiters de um processo que saiu (higiene; um waiter não pode
/// sair, mas o PID pode ser reusado depois).
pub fn remove_pid(pid: usize) {
    let mut inner = INNER.lock();
    for w in inner.waiters.iter_mut() {
        if w.used && w.pid == pid {
            w.used = false;
        }
    }
}

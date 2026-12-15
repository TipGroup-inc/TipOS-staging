// OvsbOS ORRA - Kernel Rust (base: Hello World no serial + idle).
// Reescrita do kernel OvsbMk (Zig/C) em Rust puro, mantendo boot, ABI e
// contratos de syscall do userland.
//
// Entry point: o bootstrap assembly (src/boot/boot.asm) monta o cabecalho
// Multiboot2, sobe para o Long Mode, zera o .bss e faz `call kmain` com
// (magic Multiboot2, ponteiro da info) - System V ABI (edi, esi).
// ATENCAO: o simbolo `_start` pertence ao boot.asm; nao pode ser duplicado.
// O boot.asm tambem chama `serial_putchar` (markers 'B'/'K') antes de kmain.

#![no_std]
#![no_main]
// dead_code liberado no crate: estes modulos expoem a API do kernel
// (constantes de FD, helpers de teclado, estados de processo) que as
// Fases 4-5 usam — o Redondo tem os mesmos itens, usados nas fases seguintes.
#![allow(dead_code)]

extern crate alloc;

use core::arch::asm;
use core::panic::PanicInfo;

mod memory;
mod mouse;
mod paging;

#[path = "../drivers/mod.rs"]
mod drivers;

// Fase 3: processos, IDT/TSS, syscalls, teclado, teste Ring 3.
#[path = "../compat/mod.rs"]
mod compat;
mod anon;
mod drm; // Fase 7: DRM minimo (/dev/dri/card0, virgl)
mod frames; // frames fisicos 4 KB p/ mapeamento dinamico de ELF
mod futex; // fila de espera de FUTEX_WAIT/WAKE
mod epoll;
mod idt;
mod initramfs;
mod input; // evdev (struct input_event) p/ o X: event0/event1
mod keyboard;
mod process;
mod pty;
mod socket;
mod syscall;
mod tss;
mod tty;
mod tmpfs;
mod user_test;

use alloc::boxed::Box;

/// Base da UART 16550 COM1 (portas 0x3F8..0x3FF).
const COM1: u16 = 0x3F8;

/// Escreve um byte na porta de I/O `port` (instrucao `out`, ring 0).
///
/// # Safety
/// Apenas `out` para portas de I/O; nao ha risco de memoria. O caller garante
/// que a porta existe (COM1 e mapeada pela UART/QEMU).
#[inline]
unsafe fn outb(port: u16, value: u8) {
    // unsafe: `out` e privilegiada (ring 0); options sem mem/stack.
    asm!(
        "out dx, al",
        in("dx") port,
        in("al") value,
        options(nomem, nostack, preserves_flags)
    );
}

/// Inicializa a COM1 em 38400 8N1, FIFO ligado, polling (sem IRQ).
fn serial_init() {
    unsafe {
        outb(COM1 + 1, 0x00); // IER=0: sem interrupcoes
        outb(COM1 + 3, 0x80); // DLAB=1: proximo write = divisor
        outb(COM1 + 0, 0x03); // divisor baixo = 3 -> 38400 baud
        outb(COM1 + 1, 0x00); // divisor alto = 0
        outb(COM1 + 3, 0x03); // DLAB=0, 8N1
        outb(COM1 + 2, 0xC7); // FIFO on + clear + threshold 14
        outb(COM1 + 4, 0x0B); // DTR | RTS | OUT2
    }
}

/// Escreve um byte no COM1 com polling do LSR bit 5 (THRE).
pub(crate) fn serial_write_byte(byte: u8) {
    unsafe {
        // Aguarda a UART aceitar o byte (transmitter holding empty).
        while {
            let mut status: u8;
            asm!(
                "in al, dx",
                out("al") status,
                in("dx") (COM1 + 5),
                options(nomem, nostack, preserves_flags)
            );
            status & 0x20 == 0
        } {
            core::hint::spin_loop();
        }
        outb(COM1, byte);
    }
}

/// Escreve uma string no COM1, convertendo `\n` em `\r\n`.
pub(crate) fn serial_write_str(s: &str) {
    for byte in s.bytes() {
        if byte == b'\n' {
            serial_write_byte(b'\r');
        }
        serial_write_byte(byte);
    }
}

/// Escreve um `usize` em hexadecimal minúsculo (16 dígitos em x86_64, sem
/// zeros à esquerda), para logs de endereço legíveis.
fn serial_write_hex(mut value: usize) {
    let mut buf = [0u8; 16];
    let mut i = buf.len();
    loop {
        i -= 1;
        let nibble = (value & 0xF) as u8;
        buf[i] = if nibble < 10 { b'0' + nibble } else { b'a' + (nibble - 10) };
        value >>= 4;
        if value == 0 {
            break;
        }
    }
    for byte in &buf[i..] {
        serial_write_byte(*byte);
    }
}

/// Escreve um `usize` em decimal (sem alocar), para logs de estado.
pub(crate) fn serial_write_num(mut value: usize) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for byte in &buf[i..] {
        serial_write_byte(*byte);
    }
}

/// Escreve um `i32` em decimal (com sinal), para logs de estado.
fn serial_write_i32(value: i32) {
    if value < 0 {
        serial_write_byte(b'-');
        serial_write_num((-(value as i64)) as usize);
    } else {
        serial_write_num(value as usize);
    }
}

/// Le a tag de memoria basica (tipo 4) da lista Multiboot2 e devolve
/// o total em MiB. Retorna 0 se a tag nao existir.
///
/// Por que isso importa: os ELFs do userland do desktop têm PT_LOAD
/// em endereços fixos altos (st 0x20000000, fvwm 0x32000000,
/// FvwmIconMan 0x33000000, FvwmPager 0x35000000). Com menos RAM que
/// o maior endereço, o loader escreve em física inexistente e o
/// programa some sem erro — sobram só o cursor do X e a tela do
/// kernel. Ver docs/desktop-requirements.md.
fn multiboot_ram_mib(mb_info: usize) -> usize {
    if mb_info < 4096 {
        return 0;
    }
    unsafe {
        let total = *(mb_info as *const u32) as usize;
        if total < 8 || total > 65536 {
            return 0;
        }
        let mut off = 8usize;
        while off + 8 <= total {
            let ty = *(mb_info as *const u32).add(off / 4);
            let size = *(mb_info as *const u32).add(off / 4 + 1) as usize;
            if ty == 0 || size < 8 {
                break;
            }
            if ty == 4 && size >= 16 {
                let base = mb_info + off;
                let lower = *(base as *const u32).add(2) as usize;
                let upper = *(base as *const u32).add(3) as usize;
                return (lower + upper) / 1024;
            }
            off += (size + 7) & !7;
        }
    }
    0
}

/// Abre a COM1 para o protocolo interno do boot.asm (`extern serial_putchar`).
/// Chamado com o byte ASCII em `edi` antes de kmain (markers 'B'/'K').
/// Outb puro (sem init): funciona tambem em modo 32-bit, antes do Long Mode.
#[no_mangle]
pub extern "C" fn serial_putchar(c: u8) {
    unsafe { outb(COM1, c) };
}

/// Entry point em Rust chamado pelo boot.asm apos o Long Mode.
///
/// # Argumentos (Multiboot2 / System V ABI)
/// - `magic`: magic do GRUB (esperado `0x36d76289`);
/// - `mb_info`: endereco fisico da tag-list Multiboot2.
#[no_mangle]
pub extern "C" fn kmain(_magic: u32, mb_info: u32) -> ! {
    serial_init();
    serial_write_str("TipOS ~ kernel Rust OvsbK na área, moe moe kyun~ <3\n");

    // ── Fase 2: verifica a paginação do bootstrap e inicia o heap ──
    // O boot.asm montou PML4->PDP->PD (identidade de 1 GB, páginas de 2 MB)
    // e ativou CR3 + CR0.PG. Aqui não se recarrega o CR3: apenas confere a
    // cadeia e garante que o heap está coberto pelo mapeamento identidade.
    let tables_ok = paging::verify_page_tables();
    let hs = core::ptr::addr_of!(memory::__heap_start) as usize;
    let he = core::ptr::addr_of!(memory::__heap_end) as usize;
    let heap_mapped = paging::range_is_mapped(hs, he);
    serial_write_str("Fase 2 ~ paginas: ");
    serial_write_str(if tables_ok { "OK" } else { "FALHA" });
    serial_write_str(", heap mapeado: ");
    serial_write_str(if heap_mapped { "OK" } else { "FALHA" });
    serial_write_str(" ~ kyun!\n");

    memory::GLOBAL_ALLOCATOR.init(hs, he);

    // Arena de stacks de kernel logo acima do heap (alinhada a 2 MB): o
    // kernel cresce (a JVM embutida por exemplo) e a arena não pode ficar
    // por baixo do .bss/heap, baka~ >_<
    process::set_kstack_base((he + 0x1F_FFFF) & !0x1F_FFFF);

    // Fecha os primeiros 64 KB do espaço de endereço: o identity map do
    // bootstrap cobre 0..1 GB, então escrever em NULL não faultava (ia
    // pro IVT da BIOS). O HotSpot usa null checks (SIGSEGV) e qualquer
    // deref de ponteiro nulo deve morrer, kyun~ <3
    for va in (0..0x1_0000).step_by(0x1000) {
        paging::unmap_4k(va);
    }

    // Teste básico do alocador (Box). A memória é devolvida à lista livre
    // quando `x` sai do escopo (seu destrutor roda; o `Box` não tem).
    let x: usize = Box::into_raw(Box::new(42)) as usize;
    serial_write_str("Fase 2 OK ~ heap no jeitinho (Box::new(42) @ 0x");
    serial_write_hex(x);
    serial_write_str(")\n");

    // ── Fase 2 (lógica pura): decodificador de pacotes PS/2 do mouse ──
    mouse::MOUSE.selftest();

    // ── Fase 3: processos, TSS, IDT, syscalls (nativo + Linux) ──
    unsafe {
        process::process_init();

        // Threads do kernel (PID 1 init, PID 2 child) — marcam I1/C2 no serial.
        let init_p = process::create_process();
        if init_p.is_null() {
            panic!("sem PCB p/ init");
        }
        (*init_p).regs.rip = init_thread as *const () as usize;
        core::ptr::copy_nonoverlapping(
            b"init".as_ptr(),
            core::ptr::addr_of_mut!((*init_p).name).cast::<u8>(),
            4,
        );
        process::set_current_pid((*init_p).pid);

        let child_p = process::create_process();
        if child_p.is_null() {
            panic!("sem PCB p/ child");
        }
        (*child_p).regs.rip = child_thread as *const () as usize;
        core::ptr::copy_nonoverlapping(
            b"child".as_ptr(),
            core::ptr::addr_of_mut!((*child_p).name).cast::<u8>(),
            5,
        );

        tss::init();
        idt::init();
        compat::linux::star::init();
        keyboard::keyboard_init();
        serial_write_str("Fase 3 ~ IDT/TSS/syscall OK, tudo no lugar~\n");

        // ── Fase 4: drivers — PIC/IRQ, mouse PS/2, virtio-gpu/VESA ──
        drivers::pic::init();
        // Relogio real (PIT 1000 Hz + IRQ0): sem ele o X carimba os
        // eventos com time=0 e o Openbox trava em next_time() sem
        // nunca virar WM (2026-12-04). Programa o PIT e so depois
        // abre o IRQ0.
        drivers::pit::init();
        drivers::pic::unmask_timer();
        let mouse_ok = drivers::ps2_mouse::mouse_init();
        serial_write_str("Fase 4 ~ mouse PS/2: ");
        serial_write_str(if mouse_ok { "OK, moe moe" } else { "ausente" });
        serial_write_str("\n");
        let vesa_rc = drivers::vesa::init(mb_info as usize);
        serial_write_str("Fase 4 ~ framebuffer: ");
        serial_write_str(if vesa_rc == 0 { "OK, tela linda~" } else { "FALHA" });
        serial_write_str("\n");
        if vesa_rc == 0 {
            drivers::vesa::draw_test_pattern();
            serial_write_str("Fase 4 ~ fb test pattern OK, kyun!\n");
            drivers::vesa::draw_boot_logo();
            serial_write_str("Fase 4 ~ logo de boot desenhado, kyun!\n");
        }

        // Requisito de RAM do desktop: desde o carregamento dinâmico de
        // ELF (2026-12-12) os vaddr altos (FvwmPager termina em
        // ~0x354908e0) são mapeados para frames físicos baixos, então o
        // desktop cabe em ~240 MiB (medido). Abaixo disso quem não cabe
        // é o GRUB, que precisa carregar o kernel (base 0x06800000 +
        // initramfs) na RAM: ele falha ANTES do kernel, sem mensagem na
        // serial. Avisa no serial pro caso ser útil.
        let ram_mib = multiboot_ram_mib(mb_info as usize);
        if ram_mib != 0 {
            // Limite de RAM real + pool de frames p/ o mapeamento
            // dinamico de ELF (vaddr acima da RAM). As regiões passadas
            // são RAM que ninguém mais usa: acima do heap do kernel até
            // a arena de stacks de kernel, e a folga baixa entre o fim
            // do X (~8,6 MB) e 0x02000000 (antes do hello em 0x02100000).
            paging::set_ram_limit(ram_mib * 1024 * 1024);
            frames::add_region(he, process::kstack_base());
            // Cap em 0x25fff000 (primeiro ELF fixo do userland, o jvm):
            // frames nunca podem cair embaixo de um vaddr fixo.
            frames::add_region(
                process::kstack_base() + process::KERNEL_STACK_ARENA_USED,
                core::cmp::min(paging::ram_limit(), 0x25ff_f000),
            );
            frames::add_region(0x00A0_0000, 0x0200_0000);
            // Folga alta entre o Toca/notifica e o xfocus (0x31400000):
            // o kernel em 0x20000000 encolheu a faixa logo acima dele, e
            // o desktop precisa de frames para os ELFs mapeados
            // dinamicamente (FvwmPager termina em ~0x354908e0). O Toca
            // carrega em 0x28000000 e o toca-notifica em 0x2A000000
            // (toca-desktop), por isso a região começa em 0x2C000000.
            frames::add_region(0x2C00_0000, 0x3140_0000);
            serial_write_str("Fase 4 ~ RAM: ");
            serial_write_num(ram_mib);
            serial_write_str(" MiB");
            // ~200 MiB é o piso medido com a JVM embutida (192M nem o
            // GRUB carrega; 200M sobe o desktop inteiro). A tag não conta
            // o primeiro MiB.
            if ram_mib < 199 {
                serial_write_str(" ~ POUCA! abaixo de ~184M o GRUB pode nao carregar o kernel, baka~ >_<\n");
            } else {
                serial_write_str(" ~ ok, cabe o desktop, kyun!\n");
            }
        }

        // Processo de teste em Ring 3 (write + EFAULT + yield + syscall Linux + exit).
        let test_p =
            process::create_user_process(user_test::user_test_entry as *const () as usize, "user_test");
        if test_p.is_null() {
            panic!("sem PCB p/ user_test");
        }
        // ── Fase 5: tipsh (ELF do initramfs), como processo user separado ──
        // O user_test roda primeiro; quando sair, o escalonador chega ao
        // tipsh (round-robin: init, child, user_test, tipsh).
        let shell_pid = compat::linux::elf::spawn_elf("/bin/tipsh", &[b"/bin/tipsh"]);
        serial_write_str("Fase 5 ~ tipsh ELF: ");
        if shell_pid != 0 {
            serial_write_str("OK, pid=");
            serial_write_num(shell_pid);
            serial_write_str(" ~ hihi!\n");
        } else {
            serial_write_str("FALHA (initramfs/ELF), baka~ >_<\n");
        }
        process::set_current_pid((*test_p).pid);
        process::enter_userland(test_p);
    }
}

/// Thread "init" (PID 1): cede a CPU e faz poll do teclado/mouse.
/// Os prints de heartbeat ("I1"/"C2" + contador) foram removidos em
/// 2026-12-03: giravam a cada 100 mil iteracoes e inundavam o serial
/// (311 mil linhas num teste do BusyBox), escondendo a saida util.
/// O contador continua como throttle do scheduler/poll (a cada 100k).
fn init_thread() -> ! {
    // Throttle por mascara de bits (2026-12-04): o `i % 100_000` era
    // uma divisao de 64 bits por iteracao e, sob TCG (sem KVM), cada
    // divisao custa ~500 ns — os dois threads de kernel queimavam todo
    // o tempo nisso e o round-robin caia para ~9 ciclos/s, de modo que
    // o sleep_yield(5000) do xstart levava ~10 min e o desktop nunca
    // subia no tempo do teste. Com mascara (potencia de 2) nao ha
    // divisao e o ciclo volta a milhares por segundo.
    let mut n: u32 = 0;
    // Flush periodico do display POR TEMPO (2026-12-05): o flush do
    // tick_hook so dispara a cada 200k syscalls, e com o desktop parado
    // o sistema faz pouquissimas syscalls (X bloqueado em poll, shell
    // estacionado em read) — medido: 5 flushes no boot inteiro e ZERO
    // em 60 s parado + entrada; a tela congelava no padrao da Fase 4
    // mesmo com o fb contendo o desktop (PC sob KVM e screendump
    // local). O flush aqui e por tempo (PIT, 100 ms = 10 Hz),
    // independente da taxa de syscalls. O try_lock em scanout_flush
    // serializa com o flush do tick_hook (um desiste, nao gira).
    // (O flush tinha sido removido daqui em 2026-12-04 por "nao
    // atualizar o display" — na epoca o flush usava buffers na stack
    // do chamador, que travavam o TRANSFER, e nao havia try_lock: dois
    // contextos flushando corrompiam a fila. Ambos estao corrigidos
    // desde entao — buffers estaticos em BSS + FlushGuard/CtrlqGuard.)
    let mut last_flush_ms: u64 = 0;
    loop {
        n = n.wrapping_add(1);
        if n & 0xFFFF == 0 {
            unsafe {
                process::scheduler();
            }
            keyboard::keyboard_poll();
            drivers::ps2_mouse::poll_hw();
            let now_ms = drivers::pit::now_ms();
            if now_ms.wrapping_sub(last_flush_ms) >= 100
                && drivers::vesa::is_virtio()
            {
                last_flush_ms = now_ms;
                let _ = drivers::vesa::flush();
            }
        }
    }
}

/// Thread "child" (PID 2): cede a CPU e faz poll do teclado/mouse.
/// (Heartbeat "C2" removido pelo mesmo motivo do init_thread.)
/// Throttle por mascara de bits (ver init_thread): `i % 100_000` era
/// uma divisao de 64 bits por iteracao, muito lenta sob TCG.
fn child_thread() -> ! {
    let mut n: u32 = 0;
    loop {
        n = n.wrapping_add(1);
        if n & 0xFFFF == 0 {
            unsafe {
                process::scheduler();
            }
            keyboard::keyboard_poll();
            drivers::ps2_mouse::poll_hw();
        }
    }
}

/// Panic do kernel: melhor esforco no serial, depois idle eterno.
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    serial_write_str("\n[PANIC] ");
    if let Some(location) = info.location() {
        serial_write_str(location.file());
        serial_write_str(":");
        serial_write_num(location.line() as usize);
        serial_write_str(" ");
    }
    // Mensagem do panic (ex.: "index out of bounds: the len is 16 but the index is 16").
    // Escrita byte a byte via Display, sem allocacao.
    struct W;
    impl core::fmt::Write for W {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            serial_write_str(s);
            Ok(())
        }
    }
    let _ = core::fmt::write(&mut W, format_args!("{}", info.message()));
    serial_write_str("\n");
    loop {
        unsafe {
            asm!("cli; hlt", options(nomem, nostack, preserves_flags));
        }
    }
}

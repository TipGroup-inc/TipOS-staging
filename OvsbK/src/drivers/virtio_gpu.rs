// OvsbOS ORRA - Driver virtio-gpu, transporte VirtIO-PCI moderno (Fase 4).
//
// Porte de `virtio_gpu.c` do Redondo (859 linhas) para Rust puro.
// O driver:
//   - encontra o dispositivo PCI (vendor 0x1AF4, device 0x1050) e le a
//     lista de capabilities para achar o common config e o notify;
//   - mapeia a BAR via janela MMIO de paging.rs (0x3FC00000);
//   - negocia features e sobe 2 virtqueues (controle e cursor);
//   - cria o recurso 2D do scanout (1280x800, B8G8R8A8) com backing no
//     buffer `SCANOUT_PIXELS` (BSS, identity-mapped) e faz SET_SCANOUT;
//   - expoe `scanout_addr`/`display_width`/`display_height` para o
//     vesa.rs (`/dev/fb0`) e `scanout_flush` (TRANSFER+FLUSH) para o
//     ioctl FB_FLUSH, e `cursor_move` (hardware cursor 64x64).
//
// Sem o dispositivo (QEMU sem `-device virtio-gpu-pci`), `init`
// retorna -1 e o vesa.rs usa o framebuffer VBE do Multiboot2.
// O driver roda em contexto de thread do kernel (kmain / syscall),
// sem IRQ: `vq_wait` faz polling do used ring com timeout.
//
// **Caminho do Codigo:** `src/drivers/virtio_gpu.rs`
// **Depende de:** [pci.rs](pci.rs), [../kernel/paging.rs](../kernel/paging.rs)
// **E dependencia de:** [vesa.rs](vesa.rs) (scanout -> /dev/fb0),
//   [ps2_mouse.rs](ps2_mouse.rs) (cursor segue o mouse, via vesa)

use crate::drivers::pci;
use crate::paging;
use crate::{serial_write_num, serial_write_str};

pub const VIRTIO_GPU_PCI_VENDOR: u16 = 0x1AF4;
pub const VIRTIO_GPU_PCI_DEVICE: u16 = 0x1050;

const Q_CONTROL: u16 = 0;
const Q_CURSOR: u16 = 1;
const Q_SIZE: usize = 256;
const CURSOR_SIZE: usize = 64;

const CMD_GET_DISPLAY_INFO: u32 = 0x0100;
const CMD_RESOURCE_CREATE_2D: u32 = 0x0101;
const CMD_RESOURCE_UNREF: u32 = 0x0102;
const CMD_SET_SCANOUT: u32 = 0x0103;
const CMD_RESOURCE_FLUSH: u32 = 0x0104;
const CMD_TRANSFER_TO_HOST_2D: u32 = 0x0105;
const CMD_RESOURCE_ATTACH_BACKING: u32 = 0x0106;
const CMD_GET_CAPSET_INFO: u32 = 0x0108;
const CMD_GET_CAPSET: u32 = 0x0109;
const CMD_UPDATE_CURSOR: u32 = 0x0107;
const CMD_MOVE_CURSOR: u32 = 0x0108;

// Fase 7 (virgl): comandos 3D (linux/virtio_gpu.h).
const CMD_CTX_CREATE: u32 = 0x0200;
const CMD_CTX_DESTROY: u32 = 0x0201;
const CMD_CTX_ATTACH_RESOURCE: u32 = 0x0202;
const CMD_CTX_DETACH_RESOURCE: u32 = 0x0203;
const CMD_RESOURCE_CREATE_3D: u32 = 0x0204;
const CMD_TRANSFER_TO_HOST_3D: u32 = 0x0205;
const CMD_TRANSFER_FROM_HOST_3D: u32 = 0x0206;
const CMD_SUBMIT_3D: u32 = 0x0207;

const RESP_OK_NODATA: u32 = 0x1100;
const RESP_OK_DISPLAY_INFO: u32 = 0x1101;
const RESP_OK_CAPSET_INFO: u32 = 0x1102;
const RESP_OK_CAPSET: u32 = 0x1103;
const RESP_ERR_UNSPEC: u32 = 0x1200;
const RESP_ERR_OUT_OF_MEMORY: u32 = 0x1201;
const RESP_ERR_INVALID_RESOURCE_ID: u32 = 0x1202;
const RESP_ERR_INVALID_CONTEXT_ID: u32 = 0x1203;
const RESP_ERR_INVALID_PARAMETER: u32 = 0x1204;
const RESP_OK_FENCE: u32 = 0x1300;
const FLAG_FENCE: u32 = 1;
const FORMAT_B8G8R8A8_UNORM: u32 = 1;

// Capsets (virtio_gpu.h): 1 = virgl.
const CAPSET_VIRGL: u32 = 1;

// Feature bits do virtio-gpu (virtio spec / linux/virtio_gpu.h).
// Fase 7 (virgl): o bit 0 (VIRGL) so e oferecido com dispositivo GL
// (-device virtio-gpu-gl-pci); com -vga virtio (2D) ele nao aparece.
const F_VIRGL: u32 = 1 << 0;
const F_EDID: u32 = 1 << 1;
const F_RESOURCE_UUID: u32 = 1 << 2;
const F_RESOURCE_BLOB: u32 = 1 << 3;
const F_CONTEXT_INIT: u32 = 1 << 4;

// Offsets do common config (VirtIO-PCI moderno).
const COMMON_DEVICE_FEATURE_SELECT: u32 = 0;
const COMMON_DEVICE_FEATURE: u32 = 4;
const COMMON_DRIVER_FEATURE_SELECT: u32 = 8;
const COMMON_DRIVER_FEATURE: u32 = 12;
const COMMON_NUM_QUEUES: u32 = 18;
const COMMON_DEVICE_STATUS: u32 = 20;
const COMMON_QUEUE_SELECT: u32 = 22;
const COMMON_QUEUE_SIZE: u32 = 24;
const COMMON_QUEUE_ENABLE: u32 = 28;
const COMMON_QUEUE_NOTIFY_OFF: u32 = 30;
const COMMON_QUEUE_DESC: u32 = 32;
const COMMON_QUEUE_DRIVER: u32 = 40;
const COMMON_QUEUE_DEVICE: u32 = 48;

const STATUS_ACK: u8 = 1;
const STATUS_DRIVER: u8 = 2;
const STATUS_DRIVER_OK: u8 = 4;
const STATUS_FEATURES_OK: u8 = 8;

fn log_hex(mut v: u32) {
    let mut buf = [0u8; 8];
    let mut i = 8;
    if v == 0 {
        serial_write_str("0");
        return;
    }
    while v != 0 {
        i -= 1;
        let n = (v & 0xF) as u8;
        buf[i] = if n < 10 { b'0' + n } else { b'a' + (n - 10) };
        v >>= 4;
    }
    for b in &buf[i..] {
        crate::serial_putchar(*b);
    }
}

// --- Estruturas do protocolo (repr(C), tamanhos iguais ao C packed) ---

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CtrlHdr {
    ty: u32,
    flags: u32,
    fence_id: u64,
    context_id: u32,
    padding: u32,
}
const _: () = assert!(core::mem::size_of::<CtrlHdr>() == 24);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DisplayOne {
    r: Rect,
    enabled: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RespDisplayInfo {
    hdr: CtrlHdr,
    pmodes: [DisplayOne; 16],
}
impl Default for RespDisplayInfo {
    fn default() -> Self {
        RespDisplayInfo {
            hdr: CtrlHdr::default(),
            pmodes: [DisplayOne::default(); 16],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ResourceCreate2d {
    hdr: CtrlHdr,
    resource_id: u32,
    format: u32,
    width: u32,
    height: u32,
}
const _: () = assert!(core::mem::size_of::<ResourceCreate2d>() == 40);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SetScanout {
    hdr: CtrlHdr,
    r: Rect,
    scanout_id: u32,
    resource_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MemEntry {
    addr: u64,
    length: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AttachBacking {
    hdr: CtrlHdr,
    resource_id: u32,
    nr_entries: u32,
    entries: [MemEntry; 1],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Transfer2d {
    hdr: CtrlHdr,
    r: Rect,
    offset: u64,
    resource_id: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ResourceFlush {
    hdr: CtrlHdr,
    r: Rect,
    resource_id: u32,
    padding: u32,
}

// --- Fase 7 (virgl): estruturas 3D (linux/virtio_gpu.h) ---

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GetCapsetInfo {
    hdr: CtrlHdr,
    capset_index: u32,
    padding: u32,
}
const _: () = assert!(core::mem::size_of::<GetCapsetInfo>() == 32);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RespCapsetInfo {
    hdr: CtrlHdr,
    capset_id: u32,
    capset_max_version: u32,
    capset_max_size: u32,
    padding: u32,
}
const _: () = assert!(core::mem::size_of::<RespCapsetInfo>() == 40);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GetCapset {
    hdr: CtrlHdr,
    capset_id: u32,
    capset_version: u32,
}
const _: () = assert!(core::mem::size_of::<GetCapset>() == 32);

#[repr(C)]
#[derive(Clone, Copy)]
struct CtxCreate {
    hdr: CtrlHdr,
    nlen: u32,
    context_init: u32,
    debug_name: [u8; 64],
}
impl Default for CtxCreate {
    fn default() -> Self {
        CtxCreate {
            hdr: CtrlHdr::default(),
            nlen: 0,
            context_init: 0,
            debug_name: [0; 64],
        }
    }
}
const _: () = assert!(core::mem::size_of::<CtxCreate>() == 96);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CtxResource {
    hdr: CtrlHdr,
    resource_id: u32,
    padding: u32,
}
const _: () = assert!(core::mem::size_of::<CtxResource>() == 32);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ResourceCreate3d {
    hdr: CtrlHdr,
    resource_id: u32,
    target: u32,
    format: u32,
    bind: u32,
    width: u32,
    height: u32,
    depth: u32,
    array_size: u32,
    last_level: u32,
    nr_samples: u32,
    flags: u32,
    padding: u32,
}
const _: () = assert!(core::mem::size_of::<ResourceCreate3d>() == 72);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Box3d {
    x: u32,
    y: u32,
    z: u32,
    w: u32,
    h: u32,
    d: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TransferHost3d {
    hdr: CtrlHdr,
    b: Box3d,
    offset: u64,
    resource_id: u32,
    level: u32,
    stride: u32,
    layer_stride: u32,
}
const _: () = assert!(core::mem::size_of::<TransferHost3d>() == 72);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Submit3d {
    hdr: CtrlHdr,
    size: u32,
    padding: u32,
}
const _: () = assert!(core::mem::size_of::<Submit3d>() == 32);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ResourceUnref {
    hdr: CtrlHdr,
    resource_id: u32,
    padding: u32,
}
const _: () = assert!(core::mem::size_of::<ResourceUnref>() == 32);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CursorPos {
    scanout_id: u32,
    x: u32,
    y: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct UpdateCursor {
    hdr: CtrlHdr,
    pos: CursorPos,
    resource_id: u32,
    hot_x: u32,
    hot_y: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MoveCursor {
    hdr: CtrlHdr,
    pos: CursorPos,
}

// --- Virtqueue ---

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VqDesc {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VqAvail {
    flags: u16,
    idx: u16,
    ring: [u16; Q_SIZE],
}
impl Default for VqAvail {
    fn default() -> Self {
        VqAvail {
            flags: 0,
            idx: 0,
            ring: [0; Q_SIZE],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VqUsedElem {
    id: u32,
    len: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VqUsed {
    flags: u16,
    idx: u16,
    ring: [VqUsedElem; Q_SIZE],
}
impl Default for VqUsed {
    fn default() -> Self {
        VqUsed {
            flags: 0,
            idx: 0,
            ring: [VqUsedElem::default(); Q_SIZE],
        }
    }
}

struct VirtQueue {
    desc: *mut VqDesc,
    avail: *mut VqAvail,
    used: *mut VqUsed,
    size: u16,
    next_desc: u16,
    last_used: u16,
    notify_off: u16,
    free_stack: [i32; Q_SIZE],
    free_top: usize,
}

impl VirtQueue {
    const fn empty() -> Self {
        VirtQueue {
            desc: core::ptr::null_mut(),
            avail: core::ptr::null_mut(),
            used: core::ptr::null_mut(),
            size: 0,
            next_desc: 0,
            last_used: 0,
            notify_off: 0,
            // -1 = slot nunca usado (2026-12-04): com [0; N], um
            // free_top corrompido faz o alloc devolver 0 (slot velho)
            // duas vezes (d==rd), o que trava a fila; com -1 o slot
            // velho e rejeitado pela validacao do vq_alloc_desc.
            free_stack: [-1; Q_SIZE],
            free_top: 0,
        }
    }
}

#[repr(C, align(4096))]
struct Aligned16k([u8; 16384]);

static mut CTRLQ_MEM: Aligned16k = Aligned16k([0; 16384]);
static mut CURSORQ_MEM: Aligned16k = Aligned16k([0; 16384]);
/// Scanout do display (1280x800 x 4 bytes = 4 MB, BSS). E o buffer que
/// o vesa.rs expoe como /dev/fb0; o host o exibe apos TRANSFER+FLUSH.
/// REDZONE (2026-12-06): +1 MB de folga APOS o fb visivel. O Xfbdev
/// escreve alem do fim do fb (fbBlt copia uma faixa de 4 px que
/// comeca em fb+4.096.000 — a borda de uma janela no canto inferior
/// direito "embrulha" p/ a linha 800, que nao existe) e, sem a folga,
/// esse write caia em cima de DISPLAY_W/H — o primeiro u32 apos o
/// fb — corrompendo as dimensoes p/ 0x5F5F5F/0x1B2268 e fazendo o
/// TRANSFER_TO_HOST_2D ser rejeitado com ERR_INVALID_PARAMETER
/// (0x1205), de modo que o display nunca atualizava apos o boot
/// (o desktop subia mas a tela ficava no padrao da Fase 4). Com a
/// folga, o overrun do X cai no padding (inofensivo) e o DISPLAY_W/H
/// fica 1 MB depois do fim do fb. O attach/mmap continuam limitados
/// aos 4.096.000 bytes visiveis; so o array em BSS e maior.
static mut SCANOUT_PIXELS: [u32; 1280 * 800 + 262_144] = [0; 1280 * 800 + 262_144];
static mut CURSOR_PIXELS: [u32; CURSOR_SIZE * CURSOR_SIZE] = [0; CURSOR_SIZE * CURSOR_SIZE];

static mut COMMON: usize = 0; // VA do common config (janela MMIO)
static mut NOTIFY: usize = 0; // VA do notify
static mut NOTIFY_MULT: u32 = 0;
static mut CTRLQ: VirtQueue = VirtQueue::empty();
static mut CURSORQ: VirtQueue = VirtQueue::empty();
static mut NEXT_FENCE: u64 = 1;
static mut DISPLAY_W: u32 = 0;
static mut DISPLAY_H: u32 = 0;
static mut CURSOR_READY: bool = false;
static mut CURSOR_LAST_X: i32 = -1;
static mut CURSOR_LAST_Y: i32 = -1;
static mut READY: bool = false;

/// Fase 7: o dispositivo ofereceu VIRTIO_GPU_F_VIRGL? (so com
/// dispositivo GL; com -vga virtio 2D o bit nao vem.) Setado no
/// init() apos a leitura das features; o DRM/teste le via
/// `virgl_offered()`. Nao e "aceleracao funcionando": so diz que o
/// host oferece 3D.
static mut VIRGL_OFFERED: bool = false;

// Buffers de comando/resposta (estaticos, como no C).
static mut DISPLAY_REQ: CtrlHdr = CtrlHdr {
    ty: 0,
    flags: 0,
    fence_id: 0,
    context_id: 0,
    padding: 0,
};
static mut DISPLAY_RESP: RespDisplayInfo = RespDisplayInfo {
    hdr: CtrlHdr {
        ty: 0,
        flags: 0,
        fence_id: 0,
        context_id: 0,
        padding: 0,
    },
    pmodes: [DisplayOne {
        r: Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        },
        enabled: 0,
        flags: 0,
    }; 16],
};

fn vc_r8(off: u32) -> u8 {
    unsafe { core::ptr::read_volatile((COMMON + off as usize) as *const u8) }
}
fn vc_w8(off: u32, v: u8) {
    unsafe { core::ptr::write_volatile((COMMON + off as usize) as *mut u8, v) }
}
fn vc_r16(off: u32) -> u16 {
    unsafe { core::ptr::read_volatile((COMMON + off as usize) as *const u16) }
}
fn vc_w16(off: u32, v: u16) {
    unsafe { core::ptr::write_volatile((COMMON + off as usize) as *mut u16, v) }
}
fn vc_r32(off: u32) -> u32 {
    unsafe { core::ptr::read_volatile((COMMON + off as usize) as *const u32) }
}
fn vc_w32(off: u32, v: u32) {
    unsafe { core::ptr::write_volatile((COMMON + off as usize) as *mut u32, v) }
}
fn vc_w64(off: u32, v: u64) {
    unsafe { core::ptr::write_volatile((COMMON + off as usize) as *mut u64, v) }
}

fn vq_init(vq: &mut VirtQueue, memory: *mut u8, sel: u16, qsize: u16) -> i32 {
    let desc_size = (qsize as usize) * core::mem::size_of::<VqDesc>();
    let avail_size = 2 + 2 + (qsize as usize) * 2;
    unsafe {
        core::ptr::write_bytes(memory, 0, 16384);
        vq.desc = memory as *mut VqDesc;
        vq.avail = memory.add(desc_size) as *mut VqAvail;
        let used_off = (desc_size + avail_size + 3) & !3usize;
        vq.used = memory.add(used_off) as *mut VqUsed;
    }
    vq.size = qsize;
    vq.next_desc = 0;
    vq.last_used = 0;
    vq.free_top = 0;
    vc_w16(COMMON_QUEUE_SELECT, sel);
    vc_w16(COMMON_QUEUE_SIZE, qsize);
    vc_w64(COMMON_QUEUE_DESC, memory as u64);
    vc_w64(COMMON_QUEUE_DRIVER, (memory as u64) + desc_size as u64);
    vc_w64(
        COMMON_QUEUE_DEVICE,
        (memory as u64) + (vq.used as usize - memory as usize) as u64,
    );
    vc_w16(COMMON_QUEUE_ENABLE, 1);
    vq.notify_off = vc_r16(COMMON_QUEUE_NOTIFY_OFF);
    serial_write_str("[VG] vq ");
    serial_write_num(sel as usize);
    serial_write_str(" sz=");
    serial_write_num(qsize as usize);
    serial_write_str(" notify_off=");
    serial_write_num(vq.notify_off as usize);
    serial_write_str("\n");
    0
}

fn vq_alloc_desc(vq: &mut VirtQueue) -> i32 {
    // Descartar entradas corrompidas da free-list (2026-12-04): o
    // free_stack continha 0x00FFFFFF (valor de pixel branco do
    // stipple — overrun/corrupcao de memoria ainda sem origem
    // identificada), e o alloc o devolvia como id valido; o vg_cmd
    // setava desc.next = 0xFFFF e o TRANSFER travava a fila (o
    // dispositivo nao completa cadeia com next fora do range), e o
    // display nunca atualizava. Entrada fora de [0, size) e
    // descartada (contada em FREE_CORRUPT) e tenta-se a proxima; se
    // a lista acabar, cai no next_desc. Sem isso, um unico slot
    // corrompido trava o display inteiro.
    while vq.free_top > 0 {
        vq.free_top -= 1;
        let id = vq.free_stack[vq.free_top];
        if id >= 0 && (id as usize) < vq.size as usize {
            return id;
        }
        unsafe {
            FREE_CORRUPT += 1;
        }
    }
    if vq.next_desc >= vq.size {
        return -1;
    }
    let id = vq.next_desc;
    vq.next_desc += 1;
    id as i32
}

fn vq_free_desc(vq: &mut VirtQueue, id: i32) {
    if id < 0 || id as usize >= vq.size as usize || vq.free_top >= vq.size as usize {
        return;
    }
    // Nao empurrar duplicado (2026-12-04): um descritor liberado duas
    // vezes aparece duas vezes na free-list e o alloc o devolve para
    // d e rd do mesmo comando (d==rd), o que sobrescreve o descritor
    // do comando com o da resposta e trava a fila (next=self-loop).
    for i in 0..vq.free_top {
        if vq.free_stack[i] == id {
            return;
        }
    }
    vq.free_stack[vq.free_top] = id;
    vq.free_top += 1;
}

fn vq_post_head(vq: &mut VirtQueue, head: u16) {
    unsafe {
        let avail = &mut *vq.avail;
        let i = (avail.idx % vq.size) as usize;
        avail.ring[i] = head;
        core::arch::asm!("", options(nostack, preserves_flags));
        avail.idx = avail.idx.wrapping_add(1);
        core::arch::asm!("", options(nostack, preserves_flags));
    }
    let doorbell = unsafe { NOTIFY_MULT } as usize * (vq.notify_off as usize);
    unsafe {
        core::ptr::write_volatile((NOTIFY + doorbell) as *mut u16, 0);
    }
}

fn vq_wait(vq: &mut VirtQueue) -> i32 {
    // Gira em rodadas curtas e cede a CPU entre elas (2026-12-04):
    // girar 50M vezes sem parar atrasa o main loop do QEMU sob TCG e
    // o dispositivo demora para completar o TRANSFER; ceder deixa
    // outros processos rodarem (e o QEMU processar a fila). So cede
    // se o scheduler ja esta ativo (depois do enter_userland); no
    // init (kmain) nao ha para onde ceder e o spin puro basta.
    // Limite FAIL-FAST (2026-12-04): 100 rodadas x 50k giros + yields.
    // Os 18 primeiros comandos completam em poucas rodadas; quando o
    // TRANSFER trava (apos o Pclose), 2000 rodadas queimavam 2000
    // yields e deixavam o sistema lento (o sleep_yield(30000) do
    // xstart nao terminava em 120 s). Falhar rapido nao resolve o
    // display, mas devolve a responsividade p/ openbox/st subirem.
    for _round in 0..100u32 {
        for _ in 0..50_000u32 {
            core::hint::spin_loop();
            unsafe {
                // Leitura volatil do `used.idx`: o dispositivo escreve via
                // DMA e o compilador nao pode cachear o valor no registrador
                // entre as iteracoes (sem isso, o poll podia nunca ver a
                // conclusao e dar timeout mesmo com o dispositivo ok).
                let used_idx = core::ptr::read_volatile(&(*vq.used).idx);
                if vq.last_used != used_idx {
                    let i = (vq.last_used % vq.size) as usize;
                    let id = (*vq.used).ring[i].id as i32;
                    vq.last_used = vq.last_used.wrapping_add(1);
                    return id;
                }
            }
        }
        if crate::process::sched_active() {
            unsafe {
                crate::process::scheduler();
            }
        }
    }
    serial_write_str("[VG] vq_wait timeout free_corrupt=");
    serial_write_num(unsafe { FREE_CORRUPT } as usize);
    serial_write_str("\n");
    -1
}

fn next_fence() -> u64 {
    unsafe {
        let f = NEXT_FENCE;
        NEXT_FENCE += 1;
        f
    }
}

/// Trava da fila de controle (Fase 7): o flush 2D (tick_hook /
/// init_thread) e os submits 3D (ioctl DRM) compartilham a mesma
/// CTRLQ. Sem ela, um submit intercalado no meio de um vg_cmd
/// corrompe a fila — mesma classe de bug do `linux_frame` de 2026-12-04.
/// try_lock: quem chega segundo desiste (retorna -1) em vez de girar —
/// girar num spinlock com escalonador cooperativo trava tudo.
/// (O FlushGuard do scanout_flush continua existindo: ele serializa
/// flushes entre si; este lock serializa cadeias de comando.)
static CTRLQ_BUSY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

struct CtrlqGuard;
impl CtrlqGuard {
    fn try_acquire() -> Option<CtrlqGuard> {
        if CTRLQ_BUSY
            .compare_exchange(
                false,
                true,
                core::sync::atomic::Ordering::Acquire,
                core::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
        {
            Some(CtrlqGuard)
        } else {
            None
        }
    }
}
impl Drop for CtrlqGuard {
    fn drop(&mut self) {
        CTRLQ_BUSY.store(false, core::sync::atomic::Ordering::Release);
    }
}

/// Cadeia de comando na CTRLQ com ate 3 descritores: comando
/// (device-read), dados opcionais (device-read, ex.: o stream de
/// comandos virgl do SUBMIT_3D) e resposta (device-write).
/// Fase 7: o `vg_cmd` antigo so sabia 2 descritores; o SUBMIT_3D
/// precisa de 3. Retorna 0 ou -1 (timeout / sem descritor / lock
/// ocupado). No timeout NAO libera os descritores (ver vg_cmd).
fn vg_cmd_chain(
    cmd: *mut u8,
    cmd_len: u32,
    data: *mut u8,
    data_len: u32,
    resp: *mut u8,
    resp_len: u32,
) -> i32 {
    let _guard = match CtrlqGuard::try_acquire() {
        Some(g) => g,
        None => return -1, // outra cadeia em andamento; o chamador retenta
    };
    unsafe {
        let vq = &mut *core::ptr::addr_of_mut!(CTRLQ);
        let d = vq_alloc_desc(vq);
        if d < 0 {
            return -1;
        }
        let mut ids: [i32; 3] = [d, -1, -1];
        // Aloca os descritores antes de escrever qualquer um, para
        // nao deixar a fila pela metade em caso de falta.
        if !data.is_null() {
            let dd = vq_alloc_desc(vq);
            if dd < 0 || dd == d {
                vq_free_desc(vq, d);
                return -1;
            }
            ids[1] = dd;
        }
        if !resp.is_null() {
            let rd = vq_alloc_desc(vq);
            if rd < 0 || rd == d || rd == ids[1] {
                vq_free_desc(vq, d);
                if ids[1] >= 0 {
                    vq_free_desc(vq, ids[1]);
                }
                return -1;
            }
            ids[2] = rd;
        }
        let desc = &mut *vq.desc.add(ids[0] as usize);
        desc.addr = cmd as u64;
        desc.len = cmd_len;
        desc.flags = 0;
        desc.next = 0;
        // Encadeia os descritores presentes em ordem: cmd -> data? -> resp?
        // (ids[1] pode ser -1 quando nao ha data mas ha resp: o next do
        // cmd aponta direto para o resp, nunca para um slot vazio.)
        let mut chain: [i32; 3] = [ids[0], -1, -1];
        let mut nchain = 1usize;
        if ids[1] >= 0 {
            chain[nchain] = ids[1];
            nchain += 1;
            let ddesc = &mut *vq.desc.add(ids[1] as usize);
            ddesc.addr = data as u64;
            ddesc.len = data_len;
            ddesc.flags = 0;
            ddesc.next = 0;
        }
        if ids[2] >= 0 {
            chain[nchain] = ids[2];
            nchain += 1;
            let rdesc = &mut *vq.desc.add(ids[2] as usize);
            rdesc.addr = resp as u64;
            rdesc.len = resp_len;
            rdesc.flags = 2; // DEVICE_WRITE
            rdesc.next = 0;
        }
        for i in 0..nchain - 1 {
            let dd = &mut *vq.desc.add(chain[i] as usize);
            dd.flags = 1; // NEXT
            dd.next = chain[i + 1] as u16;
        }
        vq_post_head(vq, d as u16);
        // Espera a completion DESTE comando (wid == d). Sem isso, uma
        // completion tardia de um comando anterior que deu timeout era
        // confundida com a do comando atual: o vg_cmd liberava d/rd
        // enquanto o dispositivo ainda os usava, o proximo comando
        // realocava os descritores e o dispositivo lia/escrevia num
        // buffer em uso — dessincronizava a fila e corrompia o
        // descritor (visto em 2026-12-04: TRANSFER pendente com
        // next=0xFFFF). Completion velha: descarta e espera a nossa.
        loop {
            let wid = vq_wait(vq);
            if wid < 0 {
                // Timeout: NAO libera os descritores (2026-12-04). A versao
                // anterior liberava d/rd no timeout, mas o dispositivo pode
                // completar o comando DEPOIS (a completion chega na proxima
                // chamada) — o descritor liberado seria realocado e o
                // dispositivo escreveria a resposta num buffer em uso,
                // corrompendo a fila. O vazamento (2-3 descritores por
                // timeout) e aceitavel: a fila tem 256 e timeout e raro.
                return -1;
            }
            if wid == d {
                break;
            }
            // Completion velha de comando anterior (timeout): ignora e
            // continua esperando a nossa. Nao libera nada aqui.
        }
        for id in ids {
            if id >= 0 {
                vq_free_desc(vq, id);
            }
        }
        0
    }
}

fn vg_cmd(cmd: *mut u8, cmd_len: u32, resp: *mut u8, resp_len: u32) -> i32 {
    vg_cmd_chain(
        cmd,
        cmd_len,
        core::ptr::null_mut(),
        0,
        resp,
        resp_len,
    )
}

fn vg_cmd_checked(
    cmd: *mut u8,
    cmd_len: u32,
    resp: *mut u8,
    resp_len: u32,
    expected: u32,
) -> i32 {
    unsafe {
        if resp.is_null() || resp_len < core::mem::size_of::<CtrlHdr>() as u32 {
            return -1;
        }
        let response = &mut *(resp as *mut CtrlHdr);
        response.ty = 0xDEAD_BEEF;
        if vg_cmd(cmd, cmd_len, resp, resp_len) < 0 {
            return -1;
        }
        let got = response.ty;
        if got != expected && got != RESP_OK_NODATA {
            serial_write_str("[VG] response error got=0x");
            log_hex(got);
            serial_write_str(" expected=0x");
            log_hex(expected);
            serial_write_str("\n");
            return -1;
        }
        let request = &*(cmd as *const CtrlHdr);
        if request.flags & FLAG_FENCE != 0 {
            if response.flags & FLAG_FENCE == 0 || response.fence_id != request.fence_id {
                serial_write_str("[VG] fence response mismatch\n");
                return -1;
            }
        }
        0
    }
}

fn vq_fire(vq: &mut VirtQueue, cmd: *mut u8, cmd_len: u32) -> i32 {
    unsafe {
        while vq.last_used != core::ptr::read_volatile(&(*vq.used).idx) {
            let i = (vq.last_used % vq.size) as usize;
            let id = (*vq.used).ring[i].id as i32;
            vq.last_used = vq.last_used.wrapping_add(1);
            vq_free_desc(vq, id);
        }
    }
    let d = vq_alloc_desc(vq);
    if d < 0 {
        return -1;
    }
    unsafe {
        let desc = &mut *vq.desc.add(d as usize);
        desc.addr = cmd as u64;
        desc.len = cmd_len;
        desc.flags = 0;
        desc.next = 0;
    }
    vq_post_head(vq, d as u16);
    0
}

fn build_cursor_arrow() {
    let bits: [&str; 15] = [
        "X..........",
        "XX.........",
        "XXX........",
        "XXXX.......",
        "XXXXX......",
        "XXXXXX.....",
        "XXXXXXX....",
        "XXXXXXXX...",
        "XXXXXXXXX..",
        "XXXXXXXXXX.",
        "XXXXXX.....",
        "XXXX.XX....",
        "XXX...XX...",
        "XX.....XX..",
        "X.......XX.",
    ];
    unsafe {
        for i in 0..(CURSOR_SIZE * CURSOR_SIZE) {
            *core::ptr::addr_of_mut!(CURSOR_PIXELS).cast::<u32>().add(i) = 0;
        }
        for (r, row) in bits.iter().enumerate() {
            for (c, ch) in row.bytes().enumerate() {
                if ch == b'X' {
                    let sx = c + 1;
                    let sy = r + 1;
                    if sx < 64 && sy < 64 {
                        CURSOR_PIXELS[sy * 64 + sx] = 0xFF00_0000;
                    }
                    CURSOR_PIXELS[r * 64 + c] = 0xFFFF_FFFF;
                }
            }
        }
    }
}

fn cursor_setup(initial_x: i32, initial_y: i32) -> i32 {
    build_cursor_arrow();
    let mut create = ResourceCreate2d::default();
    let mut create_resp = CtrlHdr::default();
    create.hdr.ty = CMD_RESOURCE_CREATE_2D;
    create.hdr.flags = FLAG_FENCE;
    create.hdr.fence_id = next_fence();
    create.resource_id = 2;
    create.format = FORMAT_B8G8R8A8_UNORM;
    create.width = CURSOR_SIZE as u32;
    create.height = CURSOR_SIZE as u32;
    if vg_cmd_checked(
        &mut create as *mut _ as *mut u8,
        core::mem::size_of::<ResourceCreate2d>() as u32,
        &mut create_resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    ) < 0
    {
        serial_write_str("[VG] CURSOR_CREATE_2D failed\n");
        return -1;
    }
    let mut attach = AttachBacking::default();
    let mut attach_resp = CtrlHdr::default();
    attach.entries[0].addr = core::ptr::addr_of!(CURSOR_PIXELS) as u64;
    attach.entries[0].length = (CURSOR_SIZE * CURSOR_SIZE * 4) as u32;
    attach.hdr.ty = CMD_RESOURCE_ATTACH_BACKING;
    attach.hdr.flags = FLAG_FENCE;
    attach.hdr.fence_id = next_fence();
    attach.resource_id = 2;
    attach.nr_entries = 1;
    if vg_cmd_checked(
        &mut attach as *mut _ as *mut u8,
        core::mem::size_of::<AttachBacking>() as u32,
        &mut attach_resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    ) < 0
    {
        serial_write_str("[VG] CURSOR_ATTACH failed\n");
        return -1;
    }
    let mut transfer = Transfer2d::default();
    let mut transfer_resp = CtrlHdr::default();
    transfer.hdr.ty = CMD_TRANSFER_TO_HOST_2D;
    transfer.hdr.flags = FLAG_FENCE;
    transfer.hdr.fence_id = next_fence();
    transfer.r.w = CURSOR_SIZE as u32;
    transfer.r.h = CURSOR_SIZE as u32;
    transfer.resource_id = 2;
    if vg_cmd_checked(
        &mut transfer as *mut _ as *mut u8,
        core::mem::size_of::<Transfer2d>() as u32,
        &mut transfer_resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    ) < 0
    {
        serial_write_str("[VG] CURSOR_TRANSFER failed\n");
        return -1;
    }
    let (ix, iy) = (initial_x.max(0), initial_y.max(0));
    let mut update = UpdateCursor::default();
    update.hdr.ty = CMD_UPDATE_CURSOR;
    update.hdr.flags = FLAG_FENCE;
    update.hdr.fence_id = next_fence();
    update.pos.scanout_id = 0;
    update.pos.x = ix as u32;
    update.pos.y = iy as u32;
    // Cursor ESCONDIDO (resource_id = 0): o kernel nunca move o cursor
    // de hardware — nada chama vesa::cursor_move — entao ele ficava
    // congelado em (640,400) e o SDL mostrava essa seta parada como o
    // ponteiro do mouse, enquanto o cursor de software do X (I-beam)
    // se movia em outro lugar: dois cursores, o visivel parado. Com o
    // cursor de hardware escondido, o unico ponteiro e o do X.
    update.resource_id = 0;
    unsafe {
        if vq_fire(&mut *core::ptr::addr_of_mut!(CURSORQ), &mut update as *mut _ as *mut u8, core::mem::size_of::<UpdateCursor>() as u32) < 0 {
            serial_write_str("[VG] CURSOR_UPDATE_CURSOR failed\n");
            return -1;
        }
        CURSOR_LAST_X = ix;
        CURSOR_LAST_Y = iy;
        CURSOR_READY = true;
    }
    serial_write_str("[VG] cursor HW ok\n");
    0
}

/// Move o cursor de hardware (chamado pelo vesa quando o mouse move).
/// Retorna 0 ou -1 (sem cursor / sem mudanca de posicao = 0).
pub fn cursor_move(x: i32, y: i32) -> i32 {
    unsafe {
        if !CURSOR_READY {
            return -1;
        }
        let (w, h) = (DISPLAY_W as i32, DISPLAY_H as i32);
        let x = x.clamp(0, w - 1);
        let y = y.clamp(0, h - 1);
        if x == CURSOR_LAST_X && y == CURSOR_LAST_Y {
            return 0;
        }
        let mut cmd = MoveCursor::default();
        cmd.hdr.ty = CMD_MOVE_CURSOR;
        cmd.hdr.flags = FLAG_FENCE;
        cmd.hdr.fence_id = next_fence();
        cmd.pos.scanout_id = 0;
        cmd.pos.x = x as u32;
        cmd.pos.y = y as u32;
        if vq_fire(&mut *core::ptr::addr_of_mut!(CURSORQ), &mut cmd as *mut _ as *mut u8, core::mem::size_of::<MoveCursor>() as u32) < 0 {
            return -1;
        }
        CURSOR_LAST_X = x;
        CURSOR_LAST_Y = y;
        0
    }
}

pub fn cursor_ready() -> bool {
    unsafe { CURSOR_READY }
}

pub fn ready() -> bool {
    unsafe { READY }
}

/// Fase 7: o dispositivo ofereceu VIRTIO_GPU_F_VIRGL?
pub fn virgl_offered() -> bool {
    unsafe { VIRGL_OFFERED }
}

/// Cache do capset virgl (Fase 7), lido no init() quando VIRGL foi
/// oferecido. O `DRM_IOCTL_VIRTGPU_GET_CAPS` copia daqui.
static mut CAPSET_DATA: [u8; 1024] = [0; 1024];
static mut CAPSET_SIZE: usize = 0;
static mut CAPSET_ID: u32 = 0;
static mut CAPSET_VERSION: u32 = 0;

/// Bytes do capset virgl (id 1), ou None se nao foi lido.
pub fn capset(id: u32) -> Option<&'static [u8]> {
    unsafe {
        if id == CAPSET_ID && CAPSET_SIZE > 0 {
            Some(&CAPSET_DATA[..CAPSET_SIZE])
        } else {
            None
        }
    }
}

pub fn capset_version() -> u32 {
    unsafe { CAPSET_VERSION }
}

/// Resposta do GET_CAPSET (hdr + dados): buffer estatico, nunca na
/// stack (ver scanout_flush: buffer de DMA na stack nao e visto de
/// forma estavel pelo dispositivo).
static mut CAPSET_RESP: [u8; 24 + 1024] = [0; 24 + 1024];

/// Le o capset virgl no init (so quando VIRGL foi negociado).
/// Nao falha o boot: se o host nao responder, o capset fica vazio e
/// o DRM reporta 3D indisponivel.
fn fetch_capset() {
    unsafe {
        let mut info = GetCapsetInfo::default();
        let mut info_resp = RespCapsetInfo::default();
        info.hdr.ty = CMD_GET_CAPSET_INFO;
        info.capset_index = 0;
        if vg_cmd_checked(
            &mut info as *mut _ as *mut u8,
            core::mem::size_of::<GetCapsetInfo>() as u32,
            &mut info_resp as *mut _ as *mut u8,
            core::mem::size_of::<RespCapsetInfo>() as u32,
            RESP_OK_CAPSET_INFO,
        ) < 0
        {
            serial_write_str("[VG] GET_CAPSET_INFO failed\n");
            return;
        }
        serial_write_str("[VG] capset id=");
        serial_write_num(info_resp.capset_id as usize);
        serial_write_str(" ver=");
        serial_write_num(info_resp.capset_max_version as usize);
        serial_write_str(" size=");
        serial_write_num(info_resp.capset_max_size as usize);
        serial_write_str("\n");
        if info_resp.capset_id != CAPSET_VIRGL
            || info_resp.capset_max_size == 0
            || info_resp.capset_max_size as usize > 1024
        {
            serial_write_str("[VG] capset virgl ausente\n");
            return;
        }
        let ver = if info_resp.capset_max_version < 1 {
            1
        } else {
            info_resp.capset_max_version
        };
        let mut get = GetCapset::default();
        get.hdr.ty = CMD_GET_CAPSET;
        get.capset_id = CAPSET_VIRGL;
        get.capset_version = ver;
        let resp = &mut *core::ptr::addr_of_mut!(CAPSET_RESP);
        for b in resp.iter_mut() {
            *b = 0;
        }
        if vg_cmd_checked(
            &mut get as *mut _ as *mut u8,
            core::mem::size_of::<GetCapset>() as u32,
            resp.as_mut_ptr(),
            (24 + info_resp.capset_max_size) as u32,
            RESP_OK_CAPSET,
        ) < 0
        {
            serial_write_str("[VG] GET_CAPSET failed\n");
            return;
        }
        let n = info_resp.capset_max_size as usize;
        core::ptr::copy_nonoverlapping(
            resp.as_ptr().add(24),
            CAPSET_DATA.as_mut_ptr(),
            n,
        );
        CAPSET_SIZE = n;
        CAPSET_ID = CAPSET_VIRGL;
        CAPSET_VERSION = ver;
        serial_write_str("[VG] capset virgl cached\n");
    }
}

// --- API 3D (Fase 7) para a camada DRM (`src/kernel/drm.rs`) ---
// Todos os comandos passam pela mesma CTRLQ (nao ha terceira fila).
// `ctx_id` e `res_id` sao escolhidos pelo kernel (nunca pelo
// userspace) — ver o desenho em docs/drivers/virtio_gpu.rs.md.

pub fn ctx_create(ctx_id: u32) -> i32 {
    let mut cmd = CtxCreate::default();
    let mut resp = CtrlHdr::default();
    cmd.hdr.ty = CMD_CTX_CREATE;
    cmd.hdr.flags = FLAG_FENCE;
    cmd.hdr.fence_id = next_fence();
    cmd.hdr.context_id = ctx_id;
    cmd.nlen = 0;
    cmd.context_init = 0; // virgl classico (sem CONTEXT_INIT negociado)
    vg_cmd_checked(
        &mut cmd as *mut _ as *mut u8,
        core::mem::size_of::<CtxCreate>() as u32,
        &mut resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    )
}

pub fn ctx_destroy(ctx_id: u32) -> i32 {
    let mut cmd = CtrlHdr::default();
    let mut resp = CtrlHdr::default();
    cmd.ty = CMD_CTX_DESTROY;
    cmd.flags = FLAG_FENCE;
    cmd.fence_id = next_fence();
    cmd.context_id = ctx_id;
    vg_cmd_checked(
        &mut cmd as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        &mut resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    )
}

fn ctx_resource(cmd_ty: u32, ctx_id: u32, res_id: u32) -> i32 {
    let mut cmd = CtxResource::default();
    let mut resp = CtrlHdr::default();
    cmd.hdr.ty = cmd_ty;
    cmd.hdr.flags = FLAG_FENCE;
    cmd.hdr.fence_id = next_fence();
    cmd.hdr.context_id = ctx_id;
    cmd.resource_id = res_id;
    vg_cmd_checked(
        &mut cmd as *mut _ as *mut u8,
        core::mem::size_of::<CtxResource>() as u32,
        &mut resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    )
}

pub fn ctx_attach_resource(ctx_id: u32, res_id: u32) -> i32 {
    ctx_resource(CMD_CTX_ATTACH_RESOURCE, ctx_id, res_id)
}

pub fn ctx_detach_resource(ctx_id: u32, res_id: u32) -> i32 {
    ctx_resource(CMD_CTX_DETACH_RESOURCE, ctx_id, res_id)
}

pub fn resource_create_3d(
    res_id: u32,
    target: u32,
    format: u32,
    bind: u32,
    width: u32,
    height: u32,
    depth: u32,
    array_size: u32,
    last_level: u32,
    nr_samples: u32,
    flags: u32,
) -> i32 {
    let mut cmd = ResourceCreate3d::default();
    let mut resp = CtrlHdr::default();
    cmd.hdr.ty = CMD_RESOURCE_CREATE_3D;
    cmd.hdr.flags = FLAG_FENCE;
    cmd.hdr.fence_id = next_fence();
    cmd.resource_id = res_id;
    cmd.target = target;
    cmd.format = format;
    cmd.bind = bind;
    cmd.width = width;
    cmd.height = height;
    cmd.depth = depth;
    cmd.array_size = array_size;
    cmd.last_level = last_level;
    cmd.nr_samples = nr_samples;
    cmd.flags = flags;
    vg_cmd_checked(
        &mut cmd as *mut _ as *mut u8,
        core::mem::size_of::<ResourceCreate3d>() as u32,
        &mut resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    )
}

/// Anexa backing de memoria do guest a um recurso 3D (1 entrada).
/// `addr`/`len` sao enderecos do kernel (arena anonima), nunca
/// ponteiros de usuario crus.
pub fn resource_attach_backing(res_id: u32, addr: u64, len: u32) -> i32 {
    let mut cmd = AttachBacking::default();
    let mut resp = CtrlHdr::default();
    cmd.hdr.ty = CMD_RESOURCE_ATTACH_BACKING;
    cmd.hdr.flags = FLAG_FENCE;
    cmd.hdr.fence_id = next_fence();
    cmd.resource_id = res_id;
    cmd.nr_entries = 1;
    cmd.entries[0].addr = addr;
    cmd.entries[0].length = len;
    vg_cmd_checked(
        &mut cmd as *mut _ as *mut u8,
        core::mem::size_of::<AttachBacking>() as u32,
        &mut resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    )
}

pub fn resource_unref(res_id: u32) -> i32 {
    let mut cmd = ResourceUnref::default();
    let mut resp = CtrlHdr::default();
    cmd.hdr.ty = CMD_RESOURCE_UNREF;
    cmd.hdr.flags = FLAG_FENCE;
    cmd.hdr.fence_id = next_fence();
    cmd.resource_id = res_id;
    vg_cmd_checked(
        &mut cmd as *mut _ as *mut u8,
        core::mem::size_of::<ResourceUnref>() as u32,
        &mut resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    )
}

fn transfer_host_3d(
    to_host: bool,
    res_id: u32,
    x: u32,
    y: u32,
    z: u32,
    w: u32,
    h: u32,
    d: u32,
    offset: u64,
    level: u32,
    stride: u32,
    layer_stride: u32,
) -> i32 {
    let mut cmd = TransferHost3d::default();
    let mut resp = CtrlHdr::default();
    cmd.hdr.ty = if to_host {
        CMD_TRANSFER_TO_HOST_3D
    } else {
        CMD_TRANSFER_FROM_HOST_3D
    };
    cmd.hdr.flags = FLAG_FENCE;
    cmd.hdr.fence_id = next_fence();
    cmd.b.x = x;
    cmd.b.y = y;
    cmd.b.z = z;
    cmd.b.w = w;
    cmd.b.h = h;
    cmd.b.d = d;
    cmd.offset = offset;
    cmd.resource_id = res_id;
    cmd.level = level;
    cmd.stride = stride;
    cmd.layer_stride = layer_stride;
    vg_cmd_checked(
        &mut cmd as *mut _ as *mut u8,
        core::mem::size_of::<TransferHost3d>() as u32,
        &mut resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    )
}

pub fn transfer_to_host_3d(
    res_id: u32,
    x: u32,
    y: u32,
    z: u32,
    w: u32,
    h: u32,
    d: u32,
    offset: u64,
    level: u32,
    stride: u32,
    layer_stride: u32,
) -> i32 {
    transfer_host_3d(
        true, res_id, x, y, z, w, h, d, offset, level, stride, layer_stride,
    )
}

pub fn transfer_from_host_3d(
    res_id: u32,
    x: u32,
    y: u32,
    z: u32,
    w: u32,
    h: u32,
    d: u32,
    offset: u64,
    level: u32,
    stride: u32,
    layer_stride: u32,
) -> i32 {
    transfer_host_3d(
        false, res_id, x, y, z, w, h, d, offset, level, stride, layer_stride,
    )
}

/// Submete um stream de comandos virgl ao contexto 3D.
/// `data`/`len` apontam para um buffer do KERNEL (staging do DRM),
/// nunca para memoria de usuario: o dispositivo le via DMA enquanto
/// o `vq_wait` cede a CPU. `size` e o tamanho em bytes do stream.
pub fn submit_3d(ctx_id: u32, data: *mut u8, len: u32) -> i32 {
    let mut cmd = Submit3d::default();
    let mut resp = CtrlHdr::default();
    cmd.hdr.ty = CMD_SUBMIT_3D;
    cmd.hdr.flags = FLAG_FENCE;
    cmd.hdr.fence_id = next_fence();
    cmd.hdr.context_id = ctx_id;
    cmd.size = len;
    let rc = vg_cmd_chain(
        &mut cmd as *mut _ as *mut u8,
        core::mem::size_of::<Submit3d>() as u32,
        data,
        len,
        &mut resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
    );
    if rc < 0 {
        return -1;
    }
    if resp.ty != RESP_OK_NODATA {
        serial_write_str("[VG] SUBMIT_3D resp=0x");
        log_hex(resp.ty);
        serial_write_str("\n");
        return -1;
    }
    if resp.flags & FLAG_FENCE == 0 || resp.fence_id != cmd.hdr.fence_id {
        serial_write_str("[VG] SUBMIT_3D fence mismatch\n");
        return -1;
    }
    0
}

/// Mapeia um codigo de resposta de erro do virtio-gpu para errno
/// Linux (para os ioctls DRM devolverem algo significativo).
pub fn resp_errno(resp_ty: u32) -> i32 {
    match resp_ty {
        RESP_ERR_OUT_OF_MEMORY => -12,        // ENOMEM
        RESP_ERR_INVALID_RESOURCE_ID => -2,   // ENOENT
        RESP_ERR_INVALID_CONTEXT_ID => -2,    // ENOENT
        RESP_ERR_INVALID_PARAMETER => -22,    // EINVAL
        RESP_ERR_UNSPEC => -5,                // EIO
        _ => -5,
    }
}

pub fn scanout_addr() -> u64 {
    core::ptr::addr_of!(SCANOUT_PIXELS) as u64
}

pub fn display_width() -> u32 {
    unsafe { DISPLAY_W }
}

pub fn display_height() -> u32 {
    unsafe { DISPLAY_H }
}

/// TRANSFER_TO_HOST_2D + RESOURCE_FLUSH do scanout inteiro.
/// Contador de flushes (para re-SET_SCANOUT periodico).
static mut FLUSH_COUNT: u64 = 0;

/// Contador de entradas corrompidas descartadas da free-list (ver
/// vq_alloc_desc). Se crescer sem parar, a corrupcao e continua e
/// precisa do watchpoint para achar quem escreve no free_stack.
static mut FREE_CORRUPT: u64 = 0;

/// Trava do flush (2026-12-04): o flush pode ser chamado de dois
/// contextos (tick_hook, na syscall de um processo de usuario, e
/// init_thread) e o escalonador pode intercala-los no meio de um
/// vg_cmd, corrompendo a fila virtio (static mut CTRLQ, sem lock).
/// try_lock: quem chega segundo desiste (retorna -1) em vez de girar —
/// girar num spinlock com escalonador cooperativo trava tudo (o dono
/// nao roda para liberar). Guarda RAII: libera em TODOS os retornos.
static FLUSH_BUSY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

struct FlushGuard;
impl FlushGuard {
    fn try_acquire() -> Option<FlushGuard> {
        if FLUSH_BUSY
            .compare_exchange(
                false,
                true,
                core::sync::atomic::Ordering::Acquire,
                core::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
        {
            Some(FlushGuard)
        } else {
            None
        }
    }
}
impl Drop for FlushGuard {
    fn drop(&mut self) {
        FLUSH_BUSY.store(false, core::sync::atomic::Ordering::Release);
    }
}

/// Buffers estaticos do flush (2026-12-04): os comandos do init usam
/// buffers estaticos (DISPLAY_REQ/DISPLAY_RESP) e completam; o
/// scanout_flush usava locais na stack do chamador (Transfer2d no
/// stack da syscall/tick_hook) e o TRANSFER travava sem completar.
/// Hipotese: o dispositivo le o comando via DMA e o buffer na stack
/// (arena 0x0E000000, trocada pelo scheduler durante o vq_wait) nao
/// e visto de forma estavel. Com buffer estatico (BSS, endereco fixo)
/// o DMA sempre le o comando certo. O try_lock (FLUSH_BUSY) serializa
/// o acesso — so um contexto flusha por vez, entao o estatico e seguro.
static mut FLUSH_SCANOUT: SetScanout = SetScanout {
    hdr: CtrlHdr { ty: 0, flags: 0, fence_id: 0, context_id: 0, padding: 0 },
    r: Rect { x: 0, y: 0, w: 0, h: 0 },
    scanout_id: 0,
    resource_id: 0,
};
static mut FLUSH_TRANSFER: Transfer2d = Transfer2d {
    hdr: CtrlHdr { ty: 0, flags: 0, fence_id: 0, context_id: 0, padding: 0 },
    r: Rect { x: 0, y: 0, w: 0, h: 0 },
    offset: 0,
    resource_id: 0,
    padding: 0,
};
static mut FLUSH_FLUSHMSG: ResourceFlush = ResourceFlush {
    hdr: CtrlHdr { ty: 0, flags: 0, fence_id: 0, context_id: 0, padding: 0 },
    r: Rect { x: 0, y: 0, w: 0, h: 0 },
    resource_id: 0,
    padding: 0,
};
static mut FLUSH_RESP: CtrlHdr = CtrlHdr {
    ty: 0,
    flags: 0,
    fence_id: 0,
    context_id: 0,
    padding: 0,
};

pub fn scanout_flush() -> i32 {
    let _guard = match FlushGuard::try_acquire() {
        Some(g) => g,
        None => return -1, // outro contexto ja esta flushando
    };
    unsafe {
        if DISPLAY_W == 0 || DISPLAY_H == 0 {
            return -1;
        }
        // Defesa (2026-12-06): o DISPLAY_W/H ja foi corrompido por
        // write alem do fb (ver SCANOUT_PIXELS/redzone); se um dia
        // voltar a sair do range valido, o rect do transfer nao pode
        // ir com lixo p/ o QEMU (ele rejeita com 0x1205 e o display
        // congela). O display suportado e fixo em 1280x800 (o init
        // rejeita outro tamanho), entao fora do range usa 1280x800.
        let (dw, dh) = (
            if DISPLAY_W == 0 || DISPLAY_W > 1280 { 1280 } else { DISPLAY_W },
            if DISPLAY_H == 0 || DISPLAY_H > 800 { 800 } else { DISPLAY_H },
        );
        // Re-SET_SCANOUT periodico (2026-12-04): o flush (TRANSFER+
        // FLUSH) do init funciona e exibe o padrao da Fase 4, mas os
        // flushes posteriores nao atualizam o display (o screendump fica
        // no padrao antigo mesmo com o fb contendo o stipple do X).
        // Hipotese: a associacao scanout->recurso se perde (ou o QEMU
        // precisa de um SET_SCANOUT novo para re-publicar). A cada 50
        // flushes, re-emite SET_SCANOUT (recurso 1, scanout 0) antes do
        // transfer. Se nao resolver, o problema esta no transfer/flush
        // em si (ou no QEMU) e fica como pendencia documentada.
        FLUSH_COUNT += 1;
        if FLUSH_COUNT % 50 == 0 {
            let scanout = &mut *core::ptr::addr_of_mut!(FLUSH_SCANOUT);
            *scanout = SetScanout::default();
            scanout.hdr.ty = CMD_SET_SCANOUT;
            scanout.hdr.flags = 0; // sem fence (teste 2026-12-04)
            scanout.hdr.fence_id = 0;
            scanout.r.w = dw;
            scanout.r.h = dh;
            scanout.scanout_id = 0;
            scanout.resource_id = 1;
            let _ = vg_cmd_checked(
                scanout as *mut _ as *mut u8,
                core::mem::size_of::<SetScanout>() as u32,
                &mut *core::ptr::addr_of_mut!(FLUSH_RESP) as *mut _ as *mut u8,
                core::mem::size_of::<CtrlHdr>() as u32,
                RESP_OK_NODATA,
            );
        }
        let transfer = &mut *core::ptr::addr_of_mut!(FLUSH_TRANSFER);
        *transfer = Transfer2d::default();
        transfer.hdr.ty = CMD_TRANSFER_TO_HOST_2D;
        transfer.hdr.flags = 0; // sem fence (teste 2026-12-04)
        transfer.hdr.fence_id = 0;
        transfer.r.w = dw;
        transfer.r.h = dh;
        transfer.resource_id = 1;
        if vg_cmd_checked(
            transfer as *mut _ as *mut u8,
            core::mem::size_of::<Transfer2d>() as u32,
            &mut *core::ptr::addr_of_mut!(FLUSH_RESP) as *mut _ as *mut u8,
            core::mem::size_of::<CtrlHdr>() as u32,
            RESP_OK_NODATA,
        ) < 0
        {
            crate::serial_write_str("[VG] FLUSH transfer failed\n");
            return -1;
        }
        let flush_msg = &mut *core::ptr::addr_of_mut!(FLUSH_FLUSHMSG);
        *flush_msg = ResourceFlush::default();
        flush_msg.hdr.ty = CMD_RESOURCE_FLUSH;
        flush_msg.hdr.flags = 0; // sem fence (teste 2026-12-04)
        flush_msg.hdr.fence_id = 0;
        flush_msg.r.w = dw;
        flush_msg.r.h = dh;
        flush_msg.resource_id = 1;
        if vg_cmd_checked(
            flush_msg as *mut _ as *mut u8,
            core::mem::size_of::<ResourceFlush>() as u32,
            &mut *core::ptr::addr_of_mut!(FLUSH_RESP) as *mut _ as *mut u8,
            core::mem::size_of::<CtrlHdr>() as u32,
            RESP_OK_NODATA,
        ) < 0
        {
            crate::serial_write_str("[VG] FLUSH resource failed\n");
            return -1;
        }
        0
    }
}

/// Inicializa o virtio-gpu. Retorna 0 em sucesso, -1 sem dispositivo
/// ou com falha em qualquer passo (o chamador usa o fallback VBE).
pub fn init(initial_x: i32, initial_y: i32) -> i32 {
    serial_write_str("[VG] modern virtio-gpu\n");
    let (bus, dev, func) = match pci::find(VIRTIO_GPU_PCI_VENDOR, VIRTIO_GPU_PCI_DEVICE) {
        Some(t) => t,
        None => {
            serial_write_str("[VG] no device\n");
            return -1;
        }
    };
    serial_write_str("[VG] PCI bus=");
    serial_write_num(bus as usize);
    serial_write_str(" dev=");
    serial_write_num(dev as usize);
    serial_write_str(" func=");
    serial_write_num(func as usize);
    serial_write_str("\n");
    // /sys minimo (Fase 7, libdrm): o uevent do device PCI precisa do
    // slot real; sem isso o drmGetDevices2 nao encontra a GPU.
    crate::compat::linux::syscalls::sysfs_set_gpu_slot(bus, dev, func);
    // Habilita MMIO + bus master + I/O no command register.
    let cmd = pci::read32(bus, dev, func, 4) | 7;
    pci::write32(bus, dev, func, 4, cmd);

    // Lista de capabilities: tipo 1 = common, tipo 2 = notify.
    let mut cap = pci::read8(bus, dev, func, 0x34);
    let mut bar: u64 = 0;
    let mut common_off: u32 = 0;
    let mut notify_off: u32 = 0;
    let mut found_common = false;
    let mut found_notify = false;
    while cap != 0 {
        let ty = pci::read8(bus, dev, func, cap + 3);
        let bar_idx = pci::read8(bus, dev, func, cap + 4);
        let reg_off = pci::read32(bus, dev, func, cap + 8);
        if ty == 1 || ty == 2 {
            let this_bar = pci::bar_address(bus, dev, func, bar_idx);
            if bar == 0 {
                bar = this_bar;
            }
            if ty == 1 {
                common_off = reg_off;
                found_common = true;
            } else {
                notify_off = reg_off;
                found_notify = true;
                unsafe {
                    NOTIFY_MULT = pci::read32(bus, dev, func, cap + 16);
                }
            }
            serial_write_str("[VG] cap type=");
            serial_write_num(ty as usize);
            serial_write_str(" bar_idx=");
            serial_write_num(bar_idx as usize);
            serial_write_str(" off=0x");
            log_hex(reg_off);
            serial_write_str("\n");
        }
        cap = pci::read8(bus, dev, func, cap + 1);
    }
    if !found_common || !found_notify || bar == 0 {
        serial_write_str("[VG] missing virtio capabilities\n");
        return -1;
    }
    serial_write_str("[VG] BAR=0x");
    log_hex(bar as u32);
    serial_write_str(" notify_mult=");
    serial_write_num(unsafe { NOTIFY_MULT } as usize);
    serial_write_str("\n");
    let va = paging::map_mmio_window(bar);
    if va == 0 {
        serial_write_str("[VG] MMIO map failed\n");
        return -1;
    }
    unsafe {
        COMMON = (va + common_off as u64) as usize;
        NOTIFY = (va + notify_off as u64) as usize;
    }
    serial_write_str("[VG] MMIO mapped\n");

    // Reset + negociacao de features (aceita todas as do device, como o C).
    vc_w8(COMMON_DEVICE_STATUS, 0);
    for _ in 0..100 {
        vc_w8(COMMON_DEVICE_STATUS, 0);
    }
    vc_w8(COMMON_DEVICE_STATUS, STATUS_ACK);
    vc_w8(COMMON_DEVICE_STATUS, STATUS_ACK | STATUS_DRIVER);
    vc_w32(COMMON_DEVICE_FEATURE_SELECT, 0);
    let features = vc_r32(COMMON_DEVICE_FEATURE);
    serial_write_str("[VG] features=0x");
    log_hex(features);
    serial_write_str("\n");
    // Fase 7: registra se o host oferece 3D (virgl). Negocia uma
    // allow-list explicita (antes aceitava TODAS as features do device
    // de volta, como o C): VIRGL + EDID + os bits de transporte que o
    // driver ja usa (INDIRECT_DESC=28, EVENT_IDX=29). Com -vga virtio
    // o device oferece 0x30000002 (bits 1,28,29) e o resultado e
    // identico ao de antes; com dispositivo GL, o bit 0 (VIRGL) entra.
    // Nao negociar RESOURCE_BLOB (3) nem CONTEXT_INIT (4) na Fase 7
    // v1: eles selecionam outra ABI de userspace (Venus/blob); o alvo
    // e o virgl classico (CTX_CREATE + EXECBUFFER).
    let offered_features = features;
    let want_features: u32 =
        F_VIRGL | F_EDID | (1 << 28) | (1 << 29);
    let negotiated = offered_features & want_features;
    unsafe {
        VIRGL_OFFERED = negotiated & F_VIRGL != 0;
    }
    if unsafe { VIRGL_OFFERED } {
        serial_write_str("[VG] virgl offered (3D)\n");
    } else {
        serial_write_str("[VG] virgl NOT offered (2D only)\n");
    }
    let _ = (F_RESOURCE_UUID, F_RESOURCE_BLOB, F_CONTEXT_INIT);
    vc_w32(COMMON_DRIVER_FEATURE_SELECT, 0);
    vc_w32(COMMON_DRIVER_FEATURE, negotiated);
    vc_w8(COMMON_DEVICE_STATUS, STATUS_ACK | STATUS_DRIVER | STATUS_FEATURES_OK);
    if vc_r8(COMMON_DEVICE_STATUS) & STATUS_FEATURES_OK == 0 {
        serial_write_str("[VG] FEATURES_OK failed\n");
        return -1;
    }
    serial_write_str("[VG] features ok\n");
    let num_queues = vc_r16(COMMON_NUM_QUEUES);
    serial_write_str("[VG] queues=");
    serial_write_num(num_queues as usize);
    serial_write_str("\n");
    if num_queues < 1 {
        serial_write_str("[VG] no queues\n");
        return -1;
    }
    unsafe {
        if vq_init(&mut *core::ptr::addr_of_mut!(CTRLQ), core::ptr::addr_of_mut!(CTRLQ_MEM).cast::<u8>(), Q_CONTROL, Q_SIZE as u16) < 0 {
            serial_write_str("[VG] controlq failed\n");
            return -1;
        }
        serial_write_str("[VG] controlq ok\n");
        if num_queues >= 2 {
            if vq_init(&mut *core::ptr::addr_of_mut!(CURSORQ), core::ptr::addr_of_mut!(CURSORQ_MEM).cast::<u8>(), Q_CURSOR, Q_SIZE as u16) < 0 {
                serial_write_str("[VG] cursorq failed\n");
                return -1;
            }
            serial_write_str("[VG] cursorq ok\n");
        }
    }
    vc_w8(COMMON_DEVICE_STATUS, STATUS_ACK | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK);
    serial_write_str("[VG] DRIVER_OK\n");

    // GET_DISPLAY_INFO: o scanout segue o display do host.
    unsafe {
        DISPLAY_REQ = CtrlHdr::default();
        DISPLAY_RESP = RespDisplayInfo::default();
        DISPLAY_REQ.ty = CMD_GET_DISPLAY_INFO;
        if vg_cmd_checked(
            &mut *core::ptr::addr_of_mut!(DISPLAY_REQ) as *mut _ as *mut u8,
            core::mem::size_of::<CtrlHdr>() as u32,
            &mut *core::ptr::addr_of_mut!(DISPLAY_RESP) as *mut _ as *mut u8,
            core::mem::size_of::<RespDisplayInfo>() as u32,
            RESP_OK_DISPLAY_INFO,
        ) < 0
        {
            serial_write_str("[VG] GET_DISPLAY_INFO failed\n");
            return -1;
        }
        DISPLAY_W = DISPLAY_RESP.pmodes[0].r.w;
        DISPLAY_H = DISPLAY_RESP.pmodes[0].r.h;
    }
    serial_write_str("[VG] display ");
    serial_write_num(display_width() as usize);
    serial_write_str("x");
    serial_write_num(display_height() as usize);
    serial_write_str("\n");
    if display_width() == 0 || display_height() == 0 || display_width() > 1280 || display_height() > 800 {
        serial_write_str("[VG] display size unsupported for this test driver\n");
        return -1;
    }
    // Preenche o scanout de cinza escuro e cria o recurso 2D.
    unsafe {
        let pixels = (DISPLAY_W * DISPLAY_H) as usize;
        for i in 0..pixels {
            *core::ptr::addr_of_mut!(SCANOUT_PIXELS).cast::<u32>().add(i) = 0xFF20_2020;
        }
    }
    let mut create = ResourceCreate2d::default();
    let mut create_resp = CtrlHdr::default();
    create.hdr.ty = CMD_RESOURCE_CREATE_2D;
    create.hdr.flags = FLAG_FENCE;
    create.hdr.fence_id = next_fence();
    create.resource_id = 1;
    create.format = FORMAT_B8G8R8A8_UNORM;
    create.width = display_width();
    create.height = display_height();
    if vg_cmd_checked(
        &mut create as *mut _ as *mut u8,
        core::mem::size_of::<ResourceCreate2d>() as u32,
        &mut create_resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    ) < 0
    {
        serial_write_str("[VG] display CREATE_2D failed\n");
        return -1;
    }
    let mut attach = AttachBacking::default();
    let mut attach_resp = CtrlHdr::default();
    attach.entries[0].addr = scanout_addr();
    attach.entries[0].length = ((display_width() * display_height() * 4 + 4095) & !0xFFF) as u32;
    attach.hdr.ty = CMD_RESOURCE_ATTACH_BACKING;
    attach.hdr.flags = FLAG_FENCE;
    attach.hdr.fence_id = next_fence();
    attach.resource_id = 1;
    attach.nr_entries = 1;
    if vg_cmd_checked(
        &mut attach as *mut _ as *mut u8,
        core::mem::size_of::<AttachBacking>() as u32,
        &mut attach_resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    ) < 0
    {
        serial_write_str("[VG] display ATTACH_BACKING failed\n");
        return -1;
    }
    let mut scanout = SetScanout::default();
    let mut scanout_resp = CtrlHdr::default();
    scanout.hdr.ty = CMD_SET_SCANOUT;
    scanout.hdr.flags = FLAG_FENCE;
    scanout.hdr.fence_id = next_fence();
    scanout.r.w = display_width();
    scanout.r.h = display_height();
    scanout.scanout_id = 0;
    scanout.resource_id = 1;
    if vg_cmd_checked(
        &mut scanout as *mut _ as *mut u8,
        core::mem::size_of::<SetScanout>() as u32,
        &mut scanout_resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    ) < 0
    {
        serial_write_str("[VG] SET_SCANOUT failed\n");
        return -1;
    }
    let mut transfer = Transfer2d::default();
    let mut transfer_resp = CtrlHdr::default();
    transfer.hdr.ty = CMD_TRANSFER_TO_HOST_2D;
    transfer.hdr.flags = FLAG_FENCE;
    transfer.hdr.fence_id = next_fence();
    transfer.r.w = display_width();
    transfer.r.h = display_height();
    transfer.resource_id = 1;
    if vg_cmd_checked(
        &mut transfer as *mut _ as *mut u8,
        core::mem::size_of::<Transfer2d>() as u32,
        &mut transfer_resp as *mut _ as *mut u8,
        core::mem::size_of::<CtrlHdr>() as u32,
        RESP_OK_NODATA,
    ) < 0
    {
        serial_write_str("[VG] display TRANSFER_TO_HOST failed\n");
        return -1;
    }
    if num_queues < 2 {
        return -1;
    }
    if cursor_setup(initial_x, initial_y) < 0 {
        return -1;
    }
    // Fase 7: se o host oferece virgl, le e guarda o capset (o DRM
    // devolve ele no GET_CAPS). Nao falha o boot se nao responder.
    if virgl_offered() {
        fetch_capset();
    }
    unsafe {
        READY = true;
    }
    serial_write_str("[VG] init OK!\n");
    0
}

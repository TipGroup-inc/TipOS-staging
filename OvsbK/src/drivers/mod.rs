// OvsbOS ORRA - Drivers (Fase 4).
//
// Modulos de hardware do kernel, em Rust puro:
//   - pic: PIC 8259 (remap + EOI + despacho de IRQ);
//   - ps2_mouse: mouse PS/2 via i8042 (a logica pura vive em kernel/mouse.rs);
//   - pci: espaco de configuracao PCI (0xCF8/0xCFC);
//   - virtio_gpu: GPU VirtIO-PCI moderna (scanout + cursor de hardware);
//   - vesa: framebuffer /dev/fb0 (virtio-gpu ou VBE do Multiboot2).

pub mod pci;
pub mod pic;
pub mod pit;
pub mod ps2_mouse;
pub mod vesa;
pub mod virtio_gpu;

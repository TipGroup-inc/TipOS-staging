// OvsbOS ORRA - PCI (Fase 4).
//
// Acesso ao espaco de configuracao PCI via portas 0xCF8/0xCFC
// (mecanismo #1), porte de virtio_gpu.c do Redondo. Usado pelo
// driver virtio-gpu para encontrar o dispositivo e ler as BARs e a
// lista de capabilities do transporte VirtIO-PCI moderno.

use core::arch::asm;

fn outl(port: u16, value: u32) {
    unsafe {
        asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack, preserves_flags));
    }
}

fn inl(port: u16) -> u32 {
    let value: u32;
    unsafe {
        asm!("in eax, dx", in("dx") port, out("eax") value, options(nomem, nostack, preserves_flags));
    }
    value
}

pub fn read32(bus: u8, dev: u8, func: u8, reg: u8) -> u32 {
    let addr: u32 = 0x8000_0000
        | ((bus as u32) << 16)
        | ((dev as u32) << 11)
        | ((func as u32) << 8)
        | ((reg & 0xFC) as u32);
    outl(0xCF8, addr);
    inl(0xCFC)
}

pub fn read8(bus: u8, dev: u8, func: u8, reg: u8) -> u8 {
    let v = read32(bus, dev, func, reg & 0xFC);
    (v >> ((reg & 3) * 8)) as u8
}

pub fn read16(bus: u8, dev: u8, func: u8, reg: u8) -> u16 {
    let v = read32(bus, dev, func, reg & 0xFC);
    (v >> ((reg & 2) * 8)) as u16
}

pub fn write32(bus: u8, dev: u8, func: u8, reg: u8, value: u32) {
    let addr: u32 = 0x8000_0000
        | ((bus as u32) << 16)
        | ((dev as u32) << 11)
        | ((func as u32) << 8)
        | ((reg & 0xFC) as u32);
    outl(0xCF8, addr);
    outl(0xCFC, value);
}

/// Procura um dispositivo por vendor/device. Retorna (bus, dev, func).
pub fn find(vendor: u16, device: u16) -> Option<(u8, u8, u8)> {
    for bus in 0..256u32 {
        for dev in 0..32u32 {
            for func in 0..8u32 {
                let id = read32(bus as u8, dev as u8, func as u8, 0);
                if (id & 0xFFFF) == 0xFFFF {
                    continue;
                }
                if (id & 0xFFFF) as u16 == vendor && (id >> 16) as u16 == device {
                    return Some((bus as u8, dev as u8, func as u8));
                }
            }
        }
    }
    None
}

/// Endereco base de uma BAR (idx 0..5), com a parte alta se for 64-bit.
pub fn bar_address(bus: u8, dev: u8, func: u8, idx: u8) -> u64 {
    let reg = 0x10 + idx * 4;
    let low = read32(bus, dev, func, reg);
    let mut bar = (low & 0xFFFF_FFF0) as u64;
    if (low & 4) != 0 && idx < 5 {
        let high = read32(bus, dev, func, reg + 4);
        bar |= (high as u64) << 32;
    }
    bar
}

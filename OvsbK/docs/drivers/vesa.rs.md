# VESA / Framebuffer /dev/fb0 (Fase 4)

**Caminho do Código:** `src/drivers/vesa.rs`
**Linguagem:** Rust
**Depende de:** [virtio_gpu.rs](virtio_gpu.rs), [../kernel/paging.rs](../kernel/paging.rs) (`map_2mb_range`), [pci.rs](pci.rs) (VGA p/ DISPI)
**É dependência de:** [../kernel/syscall.rs](../kernel/syscall.rs.md) (`do_mmap`/`do_ioctl` de /dev/fb0)

## 📌 Responsabilidade
- Unificar as fontes de framebuffer do kernel e expo-las como /dev/fb0: (1) virtio-gpu, (2) tag VBE do Multiboot2, (3) Bochs DISPI.
- `mmap` devolve `fb.addr + offset`; `flush` publica o scanout; `FB_INFO` (ioctl 0x4600) devolve `FbInfo`.

## ⚙️ Detalhes de Implementação
- `init(mb_info)`: tenta virtio-gpu; sem ele, parseia a tag fb (tipo 8) do Multiboot2 e mapeia com `map_2mb_range` (o fb vive acima de 1 GB); sem ela, programa o modo 1024x768x32 via DISPI (portas 0x01CE/0x01CF) e usa a BAR0 da VGA (0xFD000000 no QEMU).
- `draw_test_pattern()`: barras de cor + retangulo branco central (prova visual no screendump).
- `cursor_move`: hardware (virtio) ou pixel de software (VBE).

## 🔗 Interligações
- **Conexão com Kernel:** `kmain` chama `vesa::init(mb_info)`; o `mmap`/`ioctl` de /dev/fb0 delegam para ca.
- **Conexão com Userland:** o shell e o servidor X desenham no fb via `mmap` + `ioctl(FB_FLUSH)`.

## 💡 Notas e Débitos Técnicos
- O GRUB 2.12 neste ambiente entrega a tag fb de TEXTO (0xb8000, 80x25) mesmo com `gfxterm` + `gfxmode=1024x768x32` (o menu e grafico, mas a tag passada ao kernel e de texto) e 1280x800 nao e modo VBE padrao do QEMU — por isso o DISPI existe e o modo pedido no header e 1024x768x32.
- O `grub.cfg` (Makefile) ativa `gfxterm`/`gfxmode` mesmo assim, para hardware real.

# Virtio-GPU - Transporte VirtIO-PCI moderno (Fase 4)

**Caminho do Código:** `src/drivers/virtio_gpu.rs`
**Linguagem:** Rust
**Depende de:** [pci.rs](pci.rs), [../kernel/paging.rs](../kernel/paging.rs) (janela MMIO 0x3FC00000)
**É dependência de:** [vesa.rs](vesa.rs) (scanout -> /dev/fb0, flush, cursor)

## 📌 Responsabilidade
- Subir o virtio-gpu (PCI 1AF4:1050) no transporte moderno: common/notify via capabilities, 2 virtqueues (controle e cursor), recurso 2D de scanout 1280x800 B8G8R8A8 com backing no buffer `SCANOUT_PIXELS` (BSS), SET_SCANOUT, cursor de hardware 64x64.
- Sem o dispositivo, `init` retorna -1 e o vesa usa o fallback VBE/DISPI.

## ⚙️ Detalhes de Implementação
- `init(x, y)`: PCI find, command register | 7, caps (tipo 1 common, tipo 2 notify), `map_mmio_window`, reset + features (aceita todas), `vq_init` das 2 filas, DRIVER_OK, GET_DISPLAY_INFO, CREATE_2D rid=1, ATTACH_BACKING, SET_SCANOUT, TRANSFER, `cursor_setup`.
- `vg_cmd`/`vg_cmd_checked`: descritores encadeados (cmd + resp), fence checado; `vq_fire`: comandos sem resposta (cursor).
- `scanout_flush()`: TRANSFER_TO_HOST_2D + RESOURCE_FLUSH do scanout inteiro.
- `cursor_move(x, y)`: MOVE_CURSOR pela fila do cursor (sem log por movimento).

## 🔗 Interligações
- **Conexão com Kernel:** `vesa::init` chama `virtio_gpu::init` primeiro; `scanout_addr` e o endereco do fb para o `mmap` de /dev/fb0.
- **Conexão com Userland:** indireta, via /dev/fb0 e ioctl FB_FLUSH.

## 💡 Notas e Débitos Técnicos
- Porte fiel de `virtio_gpu.c` do Redondo (859 linhas). Validado no QEMU com `-vga virtio`: display 1280x800, cursor HW ok, screendump com o padrao de teste.
- O display precisa ter no maximo 1280x800 (limite do buffer em BSS).

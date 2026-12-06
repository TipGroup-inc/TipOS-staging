# user_test.rs - Processo de teste em Ring 3 (Fase 3)

**Caminho do Código:** `src/kernel/user_test.rs`
**Linguagem:** Rust (`#![no_std]`, com `core::arch::asm` inline)
**Depende de:** [process.rs](process.rs.md) (`create_user_process` monta o frame de `iretq`), [syscall.rs](syscall.rs.md) (ABI nativa), [star.rs](../compat/linux/star.rs.md) (modo Linux)
**É dependência de:** [main.rs](main.rs.md) (`kmain` entra com `enter_userland`)

## 📌 Responsabilidade
- Provar, no QEMU, que a Fase 3 funciona de ponta a ponta a partir do Ring 3: `int 0x80` (write + EFAULT + yield), instrução `syscall` do modo Linux (write) e `exit`.

## ⚙️ Detalhes de Implementação
- **`user_test_entry()`** (`#[no_mangle] extern "C"`, nunca retorna): 1. `write(1, "Fase 3 - syscall write OK\n")` via `int 0x80` (num 2); 2. `write(1, buf=1, 5)` — espera retorno −14 e imprime `EFAULT OK (buf=1 -> -14)` (ou `EFAULT FALHOU`); 3. `yield` (num 17) duas vezes; 4. `write` via `syscall` Linux (num 1) — imprime `linux syscall OK`; 5. `exit(0)` (num 1) — nunca retorna.
- **`sys_nativo(num, a1, a2, a3)`**: `int 0x80` inline (`inlateout("rax")`, resto em rdi/rsi/rdx). O stub do kernel preserva todos os regs exceto rax.
- **`sys_linux(num, a1, a2, a3)`**: instrução `syscall` inline; declara `rcx`/`r11` (clobberados pela instrução) e `r8`/`r9`/`r10` (clobberados pelo tradutor Rust) como `lateout`.
- Sem libc nem heap: só asm inline e buffers `&[u8]` estáticos em `.rodata` (identity-mapped como user). Nenhuma instrução privilegiada: `cli`/`hlt` dariam #GP em Ring 3 — o fallback após o `exit` é `spin_loop`.

## 🔗 Interligações
- **Conexão com Kernel:** é o primeiro código a rodar em Ring 3 no ORRA; cada syscall dele atravessa IDT/TSS/dispatch.
- **Conexão com Userland:** é o modelo mínimo de programa Ring 3 (o shell da Fase 5 segue o mesmo padrão, com mais syscalls).

## 💡 Notas e Débitos Técnicos
- Saída esperada no QEMU (ver `build/serial-fase3.log`):
  `Fase 3 - syscall write OK`, `Fase 3 - EFAULT OK (buf=1 -> -14)`,
  `Fase 3 - linux syscall OK`, `exit pid=3 code=0 found` — todas presentes no teste de 2026-12-03.
- O teste não cobre `read` de teclado (precisa de tecla real) nem `mmap`/`ioctl` (Fase 4).

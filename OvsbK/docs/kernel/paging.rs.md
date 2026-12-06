# paging.rs - Verificação da paginação (bootstrap)

**Caminho do Código:** `[src/kernel/paging.rs]`
**Linguagem:** Rust
**Depende de:** [main.rs](main.rs), `src/boot/boot.asm` (símbolos `pml4_table`/`pdp_table`/`pd_table`)
**É dependência de:** [memory.rs](memory.rs) (o heap precisa estar mapeado)

## 📌 Responsabilidade
- Verificar se a cadeia de tabelas PML4 → PDP → PD montada pelo `boot.asm` está
  íntegra (CR3, entradas de topo e as 512 entradas da PD).
- Responder se um intervalo de memória está coberto pelo mapeamento identidade
  de 1 GB.
- **Não** cria, altera nem recarrega tabelas de paginação — isso é do bootstrap.

## ⚙️ Detalhes de Implementação
- As tabelas ficam na seção `.paging` do `boot.asm`; as posições **não** são
  fixas (o linker as posiciona conforme o layout). Por isso os endereços são
  lidos dos símbolos exportados (`pml4_table`, `pdp_table`, `pd_table`) via
  `addr_of!`, e não de constantes hardcoded.
- `verify_page_tables()` confere:
  - `CR3 == pml4_table`;
  - `PML4[0]` presente e apontando para `pdp_table`;
  - `PDP[0]` presente e apontando para `pd_table`;
  - `PD[0..512]` = `i * 2 MB | 0x87` (Present | R/W | User | PS de PDE).
- O bit PS de uma PDE de 2 MB é **0x80** (bit 7), não 0x800 — o `boot.asm`
  monta as entradas com `0x87`.
- A CPU seta **Accessed** (0x20) e **Dirty** (0x40) nas entradas já usadas; a
  comparação mascara esses dois bits (`entry & !0x60`).
- `range_is_mapped(start, end)` é a checagem que garante que o heap pode ser
  escrito pelo alocador.

## 🔗 Interligações
- **Conexão com Kernel:** `main.rs` chama `verify_page_tables()` e
  `range_is_mapped()` na Fase 2 e imprime o resultado no serial.
- **Conexão com Userland:** o mapeamento identidade é o que permite o Ring 3
  usar as mesmas tabelas (páginas com o bit `User`).

## 💡 Notas e Débitos Técnicos
- As tabelas de paginação são estáticas (fixas no linker script); a alocação
  dinâmica de novias tabelas ainda não está implementada.
- As entradas e flags são `u64` puros (sem crate de hardware) para manter o
  kernel livre de dependências extras.

## Fase 4 — mapeamento alem de 1 GB
- `map_2mb_range(va, len)`: mapeia paginas de 2 MB com VA==PA, usando a tabela extra `PD_HIGH` (PDP indice 3, ex.: fb VBE em 0xE0000000). So um bloco de 1 GB alem do primeiro e suportado.
- `map_mmio_window(phys) -> va`: janela MMIO do Redondo — entradas 510/511 da PD, VA 0x3FC00000 (virtio-gpu BAR em 0xFE000000).
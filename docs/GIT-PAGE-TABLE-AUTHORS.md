# Autoria das tabelas de páginas (proveniência via git)

Este é um registro de proveniência, não de culpa. Comandos usados:
`git blame -L <linhas> --date=short <arquivo>` e
`git log --format='%h | %an | %ad | %s' --date=short -S'<símbolo>' -- <arquivo>`.

| Símbolo / mecanismo | Commit | Autor | Data | Assunto |
|---|---|---|---|---|
| `list_add` / `list_remove` / `buddy_alloc` / coalescimento | `34694d35` | Haruna Himekawa | 2026-07-24 | `kernel: memory.c ~~ só mais um chato` |
| `pml4_create` (cópia rasa da raiz) | `34694d35` | Haruna Himekawa | 2026-07-24 | idem |
| `split_2mb_pde`, `pml4_add_user_4kb`, flags `0x87`/`0x07` | `34694d35` | Haruna Himekawa | 2026-07-24 | idem |
| `clone_identity_tables` | `6ce05558` | Haruna Himekawa | 2026-07-24 | `kernel: mach_o.c ~~ foi sem querer juro >_<` |
| `map_2mb_ensure` (loader ELF, PDPT[1] para PIE em 0x40000000) | `216c79e1` | levementesalgado | 2026-08-21 | `fix(kernel): estabilidade do Xorg em background...` |
| `pml4_add_user_range` (U/S também no PTE de 4 KB) | `02d1c9c` | Gabicnt | 2026-10-15 | `feat(wayland): compositor + foot + deps` |
| Troca das alocações de tabelas para `mmap_user` | `76f79bfc` | levementesalgado | 2026-10-31 | `chore: remove wayland e alinha main ao estado X11/FHS` |
| `pml4_deep_copy_user` (PDPT/PD/PT privados no fork) | `738d75de` | levementesalgado | 2027-02-04 | `fix(fork): copia privada das tabelas PDPT/PD/PT da metade usuario` |
| `pmm_reserve_pt` + alinhamento CR3 no `execve` | `8b8fa669` | levementesalgado | 2027-02-11 | `fix(pmm): reserva frames de page table e alinha CR3 no execve` |

Leitura dos fatos: a implementação original das tabelas e do buddy é de
Haruna Himekawa (2026-07-24). A decisão de alocar frames de tabela com
`mmap_user`, que os reintroduz na free list do buddy, veio depois (2026-10-31).
O `list_add` original escreve `prev`/`next` dentro do frame — foi esse
metadado (`0x01A3FE68`) que apareceu no offset +8 da PDPT viva. As camadas
posteriores tentaram isolar o fork e reservar os frames, mas o valor inválido
em `PDPT[1]` continua aparecendo no boot do Xorg.

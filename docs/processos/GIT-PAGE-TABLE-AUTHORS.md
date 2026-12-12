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

## Autorização e falhas técnicas por autor

Haruna Himekawa autorizou explicitamente a modificação do código que ela
escreveu; nenhuma permissão adicional é necessária para corrigir as tabelas
abaixo. Isto é proveniência de código, não atribuição de culpa.

- Haruna Himekawa (`34694d35`, `6ce05558`): implementou o buddy, `list_add`/
  `list_remove` (que gravam `prev`/`next` dentro do frame livre), `pml4_create`
  como cópia rasa da raiz, `split_2mb_pde`, `pml4_add_user_4kb` e
  `clone_identity_tables` sem tabelas privadas por processo. A falha técnica
  deixada foi o compartilhamento de PDPT/PD/PT entre pai e filho e a ausência
  de proteção para frames de tabela em relação ao metadata do buddy.
- Gabicnt (`02d1c9c`): acrescentou `pml4_add_user_range` com U/S no PTE de 4 KB,
  mas ainda sobre a raiz rasa — a correção cobria a permissão, não a
  propriedade das tabelas.
- levementesalgado (`216c79e`, `76f79bfc`, `738d75d`, `8b8fa66`): criou
  `map_2mb_ensure`, trocou a alocação das tabelas para `mmap_user` (voltando
  ao buddy), e depois tentou compensar com deep copy no fork, resize no
  `execve` e `pmm_reserve_pt`. A falha técnica é ter colocado tabelas vivas no
  mesmo pool que escreve metadados de free list; as camadas seguintes trataram
  sintomas e não eliminaram essa origem.

Estado: a primeira tentativa de pool (2 MB cortados do início do buddy) era
desalinhada para `MAX_ORDER=14` e produziu `#PF` no framebuffer. A correção foi
um pool físico separado em `0x00800000..0x009FFFFF`, fora do heap e da imagem
do kernel, nunca tocado pelo buddy. Isso eliminou o `#PF` do framebuffer e
restaurou o fault original no entry do Xorg. O diagnóstico atual mostra que o
PTE da pilha do `execve` está correto (`0x01A20067`: P|RW|US), mas o musl
`_start_c` ainda lê `0x283A0` — um endereço baixo que não pertence a essa
pilha, compatível com um ponteiro de dados ainda não relocado do PIE.

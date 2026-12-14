# docs/processos — documentação dos processos do desenvolvimento

> moe moe kyun <3 — aqui ficam os documentos que contam **como** o TipOS
> foi feito: crônicas de caçadas, planos antigos, estudos, manuais e
> comparações. Eles preservam o raciocínio da época e **não** são
> referência do código de hoje (o código mudou depois que foram escritos).

Separados de `docs/` de propósito: os documentos da raiz descrevem a
**estrutura atual**; estes descrevem o **caminho** até ela. Não precisa
mantê-los atualizados.

## Kernel legado (OvsbMk C/Zig)

| Doc | O que conta |
|-----|-------------|
| `KERNEL.md` | Documentação completa do kernel OvsbMk (C + ASM + Zig), removido do repo em 2026-12-12. Histórico no git |

## Crônicas e depuração

| Doc | O que conta |
|-----|-------------|
| `XORG-XKB-CAÇADA.md` | A caçada completa para o Xorg 21.1.13 subir e carregar o XKB |
| `X11-BOOT-DEBUG.md` | Diagnóstico do boot do X e armadilhas encontradas |
| `ST-TECLADO.md` | O teclado do st morre na 1ª tecla: cadeia verificada e consertos do kernel |
| `ABI-BIT-COMPARISON.md` | Comparação bit a bit entre manuais e o TipOS no boot do X11 |
| `GIT-PAGE-TABLE-AUTHORS.md` | Proveniência das tabelas de páginas via git |

## Manuais e estudos

| Doc | O que conta |
|-----|-------------|
| `MANUAIS-CADEIA-X11.md` | Manuais da cadeia Unix → X11 → FVWM/Xterm |
| `MANUAIS-THREADS.md` | Manuais de threads e o que faltava implementar |
| `HOTSPOT-PORTING.md` | Manual de como portar o HotSpot do OpenJDK para um SO próprio, com tabela de erros prováveis |
| `JIT-GC.md` | Estudo do JIT (C1/C2) e dos GCs (G1/ZGC) do HotSpot 26 |

## Planos e arquivos da fase de organização

| Doc | O que conta |
|-----|-------------|
| `SYSCALL-ABI.md` | Plano para centralizar a ABI de syscall (int 0x80 → `syscall` quando precisar) |
| `CR3-COW-PLANO.md` | Plano do espaço de endereço por processo (CR3) + COW |
| `Kora os Doc v1.md` | Plano de desenvolvimento quando o projeto se chamava "Kora os" |
| `tipos-plano.md` | Plano de migração OvsbMkM → TipOS (checklist concluída) |
| `tipos-vision.md` | Visão do sistema na fase de organização |
| `tipos-equipes-e-estrutura.md` | Organização do código por equipes (fase inicial) |
| `tipos-doca.md` | Arquitetura da Doca (Dock HAL); `src/dock` foi removido do repo |

Voltar pro índice atual: [`../README.md`](../README.md).

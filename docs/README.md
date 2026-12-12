# docs/ — Índice da Documentação

> moe moe kyun <3 — aqui mora a sabedoria do TipOS. O kernel atual é o
> **OvsbK (Rust)**; o OvsbMk (C/Zig) fica preservado como legado.

## 📖 Por onde começar

| Ordem | Doc | Pra quê |
|-------|-----|---------|
| 1 | [`../README.md`](../README.md) | Visão geral do TipOS (kernel Rust, FHS, desktop) |
| 2 | `KANBAN.md` | Board e regras de fluxo (Kanban/Lean + XP) |
| 3 | `tipos-tutorial.md` | Como escrever/compilar programas pro TipOS |
| 4 | `tipos-dev-stack.md` | Ferramentas e fluxo de desenvolvimento |
| 5 | `processos/` | Crônicas, planos e manuais do caminho até aqui |

## ✅ Atual (kernel Rust OvsbK)

- **`desktop-requirements.md`** — requisitos do desktop (RAM mínima,
  mapa dos ELFs, limiar medido, diagnóstico da "tela verde").
- **`init-e-memoria.md`** — script `/etc/init`, arena anônima, refcount,
  stacks, comando `mem`.
- **`low-spec-target.md`** — alvo de 10 MHz / 230 MB: escalonador MLFQ
  (feito) e o estado do alvo de RAM.
- **`rootfs-layout.md`** — FHS do TipOS (`/bin`, `/share`, `/home/user`,
  sem `/usr`) e o overlay `rootfs-extra`.
- **`SYSCALL-FRAME-LAYOUT.md`** — layout do frame de retorno ao ring 3
  (syscall / fork / clone / execve).
- **`tipos-tutorial.md`** e **`tipos-dev-stack.md`** — desenvolvimento.
- **`KANBAN.md`** — fluxo do projeto.

## 🧱 Legado (OvsbMk C/Zig)

- **`KERNEL.md`** — documentação completa do kernel antigo (C11 + NASM +
  Zig). Continua valendo para o `OvsbMk/`, que fica guardado como legado;
  **não** descreve o kernel Rust atual.

## 🕰️ Processos do desenvolvimento → `processos/`

Crônicas (caçada do Xorg/XKB, debug do X11), manuais, estudos e planos
antigos (Kora, visão, equipes, Doca). São contexto histórico: não são
referência do código de hoje. Índice completo em
[`processos/README.md`](processos/README.md).

## 📊 UML — Diagramas do projeto

Fontes `.puml` em `uml/` (edite o `.puml` e rode `plantuml -tpng
<arquivo>` pra regenerar).

> ⚠️ Os `.puml` foram atualizados em 2026-12-12 pro kernel Rust
> (OvsbK), mas as imagens `.png`/`.svg` ainda são da versão antiga do
> OvsbMk: o `plantuml` não está instalado neste ambiente. Regenerar
> quando der.

| Diagrama | O que mostra |
|----------|--------------|
| `uml/arquitetura.png` | Componentes: kernel OvsbK, overlay do TipOS, initramfs, OvsbOs |
| `uml/boot.png` | Sequência: GRUB → boot.asm → kmain → tipsh → /etc/init → desktop |
| `uml/syscall.png` | Ring 3 → ring 0: `int 0x80` nativo e `syscall` Linux |
| `uml/exec_elf64.png` | Exec de ELF64 musl (fork, spawn_elf, arena) |
| `uml/processos.png` | Ciclo de vida dos processos (PCB, scheduler RR, reap) |
| `uml/kernel_modulos.png` | Módulos do OvsbK e dependências |
| `uml/deploy.png` | Build (make all/run) → ISO + disk.img → QEMU |

## 🧹 Manutenção

- Ao mudar estrutura de diretórios ou APIs, atualize o índice e o
  `../README.md`.
- Docs que descrevem o caminho do desenvolvimento vão pra `processos/`.
- Padrão de escrita: português BR, estilo moe moe kyun <3

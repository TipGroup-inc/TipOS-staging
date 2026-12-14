<!-- moe moe kyun <3 -->
# st: teclado preso na primeira tecla (investigação 2026-12-14)

> **Status:** parcial. O kernel foi corrigido; o resto está dentro do `st`
> (binário stripped, sem fonte).

## Cadeia verificada (com sondas no serial)

1. **Driver PS/2 → fila evdev**: toda tecla chega (`KEY 30 down/up`...).
2. **X lê `/dev/input/event0`**: todo evento é lido (`EV0R n=2` por tecla).
3. **st recebe e escreve no master do pty**: pelo menos a 1ª tecla
   (`PTYI [61]` = 'a').
4. **Depois disso o st morre** com
   `couldn't read from shell: Resource temporarily unavailable` e
   `exit_group(1)`.

O trace do syscall mostrou a sequência:

```
pselect6(nfds=6)                 <- master readable + writable
write(master, "a")
read(master)  -> 4 bytes         <- prompt/eco
read(master)  -> EAGAIN          <- SEM novo select!
writev(stderr, "couldn't read...")
exit_group(1)
```

## Consertos feitos no kernel (este commit)

- **`/dev/input/event0|event1`**: fila vazia devolve `EAGAIN` quando o fd é
  non-blocking (ou cede a CPU quando blocking). Antes devolvia **0 (EOF)** e
  o X concluía que o device tinha fechado, parando de ler (só a 1ª tecla
  passava).
- **`FIONBIO`** honrado em qualquer fd (era só socket).
- **`O_NONBLOCK` do `open`** honrado em qualquer fd (era ignorado).
- **Master do pty nasce non-blocking**: o terminal-emulador multiplexa com
  `select` e lê em loop; um read blocking no fim do loop trava o processo.

## O que falta (lado do st)

O st faz um **segundo `read` sem um novo `select`**, e trata qualquer erro
dele como fatal. Hipóteses (sem fonte para confirmar): o fd do master entra
em `readfds` E `writefds` no loop principal e o ramo de escrita chama o
leitor de novo; ou o `ttyread` é chamado duas vezes por iteração.

Se um dia aparecer o fonte do st (ou um build com símbolos), o ponto é a
função em `st+0x51d0` (ttyread), que faz um único `read` e chama
`die("couldn't read from shell")` quando retorna -1.

## Como reproduzir

Boot com `-monitor unix:...` e `sendkey` via monitor; as sondas foram
removidas, mas o log em `build/keyprobe*.log` mostra o padrão. O caminho do
pty/shell em si está OK: o diagnóstico `ptyshell` mostra o prompt `~ #`.

# Manuais da cadeia Unix → X11 → FVWM/Xterm

Este documento reúne o que os manuais oficiais dizem sobre cada elo da
cadeia que o TipOS está tentando subir, e liga isso ao estado atual do
debug. É leitura de referência, não relatório de execução.

## Unix / Linux

`execve()` substitui o programa corrente por outro, com stack, heap e
segmentos de dados recém-inicializados.[10] É por isso que o kernel precisa
montar uma pilha inicial completa — argc/argv/envp/auxv — e por que o
`g_exec_return` precisava trocar o RIP/RSP no retorno da syscall: sem isso
o dash voltava a executar na própria pilha depois do `execve` do Xorg.

Para `clone()`, a ABI Linux x86-64 usa `r10` para `ctid` e `r8` para `tls`.
Isso foi confirmado no código-fonte do musl e no `clone(2)` e já está
corrigido no kernel; a thread criada pelo Xorg (PID 3) é justamente o
cenário em que isso importa.

O `dash(1)` estabelece que, em shell não interativo, a entrada padrão de
um comando assíncrono (`&`) é `/dev/null`.[13] Isso explica a necessidade
de um `/dev/null` real no VFS: o `/etc/init` lança `/bin/XORG ... &` e,
sem isso, o dash aborta antes do `execve`.

`poll(2)` / `ppoll(2)` esperam por evento em descritor de arquivo,[17] e
`listen(2)`+`accept(2)` são o par que aceita conexões de entrada num
socket.[18] O `WaitForSomething()` do Xorg usa esse caminho: depois que o
socket `/tmp/.X11-unix/X0` escuta, FVWM e Xterm conectam-se a ele.

## X11

O protocolo X11 define uma fase de "Connection Setup" com Connection
Initiation, Server Response, Server Information, Screen Information e
Visual Information.[16] Ou seja, o servidor precisa primeiro aceitar a
conexão e responder ao cliente; só depois há janela para o FVWM decorar e
para o Xterm desenhar.

## Xorg

`Xorg(1)` documenta `-logfile` para enviar o log do servidor para um
arquivo.[12] No TipOS usamos `-logfile /dev/stdout` para acompanhar a
inicialização pela serial; `-nolock` evita o lock file e `-config`
aponta para `/etc/X11/xorg.conf`.

O `xorg.conf.d(5)` documenta `Option "AutoAddDevices" "false"` como forma
de impedir que dispositivos sejam adicionados pelos backends HAL/udev.[8]
Tentamos isso para evitar o fallback `kbd` → `libinput`, mas o Xorg 21.1.13
continuou adicionando o teclado padrão. O driver `kbd` embutido falha no
`LoadModule` e o módulo `libinput` não existe na rootfs; esse fallback cria
a thread PID 3, onde ocorre o `#PF` em `0x216`.

## FVWM

O manual `fvwm(1)` documenta a inicialização do window manager e a
existência das funções `StartFunction`/`InitFunction` para lançar
aplicativos no startup; a página consultada está em [14]. No TipOS o FVWM
é lançado diretamente pelo `/etc/init`, 4 s depois do Xorg, ainda sem
configuração própria em `~/.fvwm`.

## Xterm

`xterm(1)` descreve o xterm como um emulador de terminal para o X Window
System.[15] No TipOS ele é lançado 1 s depois do FVWM, também por
`/etc/init`, e depende de: socket X ativo, fontes em `/share/fonts/X11`,
PTY/`setuid` resolvidos e TLS musl funcionando. A mensagem
`unable to reset uid` desapareceu quando implementamos `setuid/setgid` no
kernel.

## Estado ligado aos manuais

|elo|requisito do manual|estado no TipOS|
|---|---|---|
|`execve`|pilha nova, argv/envp/auxv|pronto (`b8644eb`)|
|dash `&`|stdin `/dev/null`|pronto|
|clone/TLS|`ctid` em r10, `tls` em r8|pronto (`a2d8d8d`)|
|Xorg log|`-logfile /dev/stdout`|pronto|
|xorg.conf|auto devices desligados|tentativa sem efeito no 21.1.13|
|protocolo X|Connection Setup|bloqueado antes do `ready`|
|FVWM|startup após Xorg|lançado pelo init, não confirmado|
|xterm|cliente X + PTY|lançado pelo init, não confirmado|

## Sources

[8] https://man.archlinux.org/man/extra/xorg-server/xorg.conf.d.5.en — xorg.conf.d(5) manual
[10] https://man7.org/linux/man-pages/man2/execve.2.html — execve(2)
[12] https://xorg.freedesktop.org/archive/current/doc/man/man1/Xorg.1.xhtml — Xorg(1)
[13] https://manpages.debian.org/bookworm/dash/dash.1.en.html — dash(1)
[14] https://manpages.debian.org/bookworm/fvwm/fvwm.1.en.html — fvwm(1)
[15] https://invisible-island.net/xterm/manpage/xterm.html — xterm(1)
[16] https://www.x.org/releases/current/doc/xproto/x11protocol.html — X11 Protocol
[17] https://man7.org/linux/man-pages/man2/poll.2.html — poll(2)
[18] https://man7.org/linux/man-pages/man7/socket.7.html — socket(7)

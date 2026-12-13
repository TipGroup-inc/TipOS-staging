#!/bin/sh
# TipOS :: git lg - log com ordem topológica.
#
# O repo tem commits com datas futuras (relógio errado em outra máquina),
# então o `git log` padrão (ordem por data de commit) mostra eles por
# cima da história real. --topo-order segue o grafo de verdade.
#
# Uso: tools/git-lg.sh [args extras do git log]
git log --topo-order --graph --oneline --decorate "$@"

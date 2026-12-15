#!/bin/sh
# Empacota um binário já compilado em um .flatpak (compilar dentro do Flatpak exigiria copiar todas as crates).
# Uso, na raiz do projeto: flatpak/pacote.sh <binário> <saida.flatpak>
set -eu
id=io.github.TeamStardustBR.Phalanx
runtime=25.08
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT

# o "sdk" é o próprio Platform: nada é compilado aqui dentro
flatpak build-init "$d/app" "$id" org.freedesktop.Platform org.freedesktop.Platform "$runtime"
install -Dm755 "$1" "$d/app/files/bin/phalanx-launcher"
install -Dm644 "flatpak/$id.desktop" "$d/app/files/share/applications/$id.desktop"
install -Dm644 assets/icon.svg "$d/app/files/share/icons/hicolor/scalable/apps/$id.svg"
install -Dm644 -t "$d/app/files/share/licenses/$id" LICENSE assets/AdwaitaSans-LICENSE.txt
# x11 (e não fallback-x11): a janela do jogo usa X11 mesmo em sessão Wayland
flatpak build-finish "$d/app" --command=phalanx-launcher \
    --share=network --share=ipc --socket=wayland --socket=x11 --socket=pulseaudio --device=dri
flatpak build-export "$d/repo" "$d/app"
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo "$d/repo" "$2" "$id"

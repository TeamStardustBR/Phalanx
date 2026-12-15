#!/usr/bin/env bash
# Gera .deb, .rpm e pacote do pacman a partir de um binário já compilado (precisa do fpm).
# Uso, na raiz do projeto: linux/pacotes.sh <binário> <tag, ex.: v0.1.0-beta.1> <pasta de saída>
set -euo pipefail
binario=$1 tag=$2 saida=$3
id=io.github.TeamStardustBR.Phalanx
versao=${tag#v}
nome="phalanx-$tag-linux-x86_64"

# uso: pacote <tipo> <versão> <arquivo> <dependências...>
pacote() {
    local tipo=$1 v=$2 arquivo=$3
    shift 3
    local deps=()
    for d in "$@"; do deps+=(--depends "$d"); done
    fpm -s dir -t "$tipo" -n phalanx-launcher -v "$v" -a x86_64 -p "$saida/$arquivo" \
        --license MIT --url https://github.com/TeamStardustBR/Phalanx \
        --maintainer "Team Stardust" --description "Launcher de Minecraft do Stardust RP" \
        "${deps[@]}" \
        "$binario=/usr/bin/phalanx-launcher" \
        "flatpak/$id.desktop=/usr/share/applications/$id.desktop" \
        "assets/icon.svg=/usr/share/icons/hicolor/scalable/apps/$id.svg" \
        "LICENSE=/usr/share/licenses/phalanx-launcher/LICENSE" \
        "assets/AdwaitaSans-LICENSE.txt=/usr/share/licenses/phalanx-launcher/AdwaitaSans-LICENSE.txt"
}

# as bibliotecas de janela são abertas em tempo de execução, então o fpm não as descobre sozinho.
# "~" faz 0.1.0~beta.1 ser mais antiga que 0.1.0; o pacman não aceita "-" e já ordena 0.1.0beta.1 antes.
pacote deb "${versao//-/\~}" "$nome.deb" "libc6 (>= 2.35)" libwayland-client0 libxkbcommon0 \
    libxkbcommon-x11-0 libgl1 libegl1 libx11-6 libxcursor1 libxi6 libxrandr2 xdg-utils
pacote rpm "${versao//-/\~}" "$nome.rpm" libwayland-client libxkbcommon \
    libxkbcommon-x11 libglvnd-glx libglvnd-egl libX11 libXcursor libXi libXrandr xdg-utils
pacote pacman "${versao//-/}" "$nome.pkg.tar.zst" "glibc>=2.35" wayland libxkbcommon \
    libxkbcommon-x11 libglvnd libx11 libxcursor libxi libxrandr xdg-utils

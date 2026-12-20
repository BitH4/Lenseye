#!/bin/sh
# La instalación solo se realiza al invocar este script explícitamente.
set -eu
case "${1:-}" in
    build)
        set -- build-essential pkg-config clang libclang-dev libgtk-4-dev \
            libtesseract-dev libleptonica-dev libarchive-dev libcurl4-openssl-dev \
            libpipewire-0.3-dev libspa-0.2-dev dpkg-dev gzip
        ;;
    runtime)
        set -- libc6 libgcc-s1 libglib2.0-0t64 libcairo2 libgtk-4-1 libtesseract5 \
            libleptonica6 tesseract-ocr-spa tesseract-ocr-eng libpipewire-0.3-0t64 dbus-user-session
        ;;
    test)
        set -- xvfb xauth openbox bspwm xterm x11-utils xdotool xclip fonts-dejavu-core \
            graphicsmagick zint dbus-daemon sway swaybg pipewire wireplumber xdg-desktop-portal \
            xdg-desktop-portal-wlr wtype wl-clipboard desktop-file-utils
        ;;
    *) echo "Uso: $0 build|runtime|test" >&2; exit 2 ;;
esac
exec apt-get install "$@"

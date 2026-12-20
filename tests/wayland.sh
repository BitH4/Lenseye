#!/bin/bash
# Prueba con un compositor, un bus y un servidor multimedia privados.
set -eu
if [[ ${1:-} != --isolated ]]; then
    export HOME
    HOME=$(mktemp -d)
    export XDG_RUNTIME_DIR=$HOME/run XDG_CONFIG_HOME=$HOME/.config XDG_CACHE_HOME=$HOME/.cache
    export XDG_STATE_HOME=$HOME/.local/state XDG_DATA_HOME=$HOME/.local/share
    export XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland WLR_BACKENDS=headless
    export WLR_RENDERER=gles2 WLR_LIBINPUT_NO_DEVICES=1 GSK_RENDERER=cairo GTK_A11Y=none GIO_USE_VFS=local
    unset DISPLAY WAYLAND_DISPLAY SWAYSOCK
    mkdir -m700 "$XDG_RUNTIME_DIR"
    cleanup() {
        # El portal de documentos desmonta su sistema FUSE al perder el bus.
        timeout 5 bash -c 'while mountpoint -q "$XDG_RUNTIME_DIR/doc"; do sleep .1; done'
        rm -rf --one-file-system "$HOME"
    }
    trap cleanup EXIT
    dbus-run-session -- bash "$0" --isolated
    exit
fi
[[ $WLR_BACKENDS == headless && $XDG_RUNTIME_DIR == "$HOME/run" ]]
trap 'kill $(jobs -pr) 2>/dev/null || :; wait || :' EXIT
mkdir -p "$XDG_CONFIG_HOME/xdg-desktop-portal" "$XDG_CONFIG_HOME/xdg-desktop-portal-wlr"
printf '[preferred]\ndefault=wlr\n' > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf"
printf '[screencast]\nchooser_type=none\noutput_name=HEADLESS-1\n' > "$XDG_CONFIG_HOME/xdg-desktop-portal-wlr/config"
printf 'output HEADLESS-1 resolution 1280x720\nxwayland disable\n' > "$HOME/swayconfig"
sway -c "$HOME/swayconfig" &
pipewire &
sleep 4
export WAYLAND_DISPLAY SWAYSOCK
WAYLAND_DISPLAY=$(basename "$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' -print -quit)")
SWAYSOCK=$(find "$XDG_RUNTIME_DIR" -type s -name 'sway-ipc*' -print -quit)
wireplumber &
"${WLR_PORTAL:-/usr/libexec/xdg-desktop-portal-wlr}" &
sleep 1
/usr/libexec/xdg-desktop-portal &
gm convert -size 1280x720 xc:white -font /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf \
    -pointsize 48 -fill black -draw 'text 160,100 "Hello world"' "$HOME/test.png"
swaybg -i "$HOME/test.png" &
sleep 2
bin=${TEXTLENS_BIN:-target/debug/textlens}
"$bin" daemon &
sleep 1
[[ $("$bin" status) == residente ]]
"$bin" capture
sleep 4
swaymsg -t get_tree | grep -q TextLens
wtype -M ctrl -k a -k c -m ctrl
sleep 1
[[ $(timeout 2 wl-paste -n) == 'Hello world' ]]
"$bin" stop

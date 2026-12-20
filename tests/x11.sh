#!/bin/bash
# Aísla pantalla, bus y configuración para no interactuar con el escritorio del usuario.
set -eu
if [[ ${1:-} != --isolated ]]; then
    exec xvfb-run -a -s '-screen 0 1024x768x24' dbus-run-session -- bash "$0" --isolated
fi
unset WAYLAND_DISPLAY
export XDG_SESSION_TYPE=x11 GSK_RENDERER=cairo GTK_A11Y=none GIO_USE_VFS=local
XDG_CONFIG_HOME=$(mktemp -d)
export XDG_CONFIG_HOME
trap 'kill $(jobs -pr) 2>/dev/null || :; rm -rf "$XDG_CONFIG_HOME"' EXIT
bin=${TEXTLENS_BIN:-target/debug/textlens}
if [[ ${WM:-openbox} == bspwm ]]; then
    bspwm -c /dev/null &
else
    openbox &
fi
sleep .5
xterm -fa 'DejaVu Sans Mono' -fs 25 -geometry 40x10+40+40 -bg white -fg black \
    -e sh -c 'printf "Hello world\nHola mundo\n"; exec sleep 60' &
timeout 8 xdotool search --sync --onlyvisible --class XTerm >/dev/null
sleep .5
geometry=$(LC_ALL=C xwininfo -id "$(xdotool getactivewindow)")
X=$(awk '/Absolute upper-left X/ {print $NF}' <<<"$geometry")
Y=$(awk '/Absolute upper-left Y/ {print $NF}' <<<"$geometry")
drag() {
    xdotool mousemove "$((X+$1))" "$((Y+$2))" mousedown 1 mousemove "$((X+$3))" "$((Y+$4))" mouseup 1
}
check() {
    sleep .4
    [[ $(xdotool getactivewindow getwindowname) != TextLens ]]
    [[ $(timeout 3 xclip -selection clipboard -out) == "$1" ]]
}
"$bin" daemon &
sleep .7
[[ $("$bin" status) == residente ]]
xdotool key Caps_Lock Num_Lock super+shift+t
timeout 8 xdotool search --sync --onlyvisible --name '^TextLens$' >/dev/null
xdotool key Caps_Lock Num_Lock
sleep 2
drag 8 23 93 23
xdotool key ctrl+c
check Hello
"$bin" capture --monitor 0
sleep 2
drag 204 63 136 23
xdotool key ctrl+shift+c
check $'world\nHola mundo'
"$bin" capture --quick
sleep .5
drag 0 1 309 88
sleep 1
check $'Hello world\nHola mundo'
"$bin" capture --profile accurate
timeout 8 xdotool search --sync --onlyvisible --name '^TextLens$' >/dev/null
xdotool key Escape
sleep 1
check $'Hello world\nHola mundo'
"$bin" stop
sleep .3
[[ $("$bin" status) == inactivo ]]

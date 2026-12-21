#!/bin/bash
# Aísla pantalla, bus y configuración para no interactuar con el escritorio del usuario.
set -eu
if [[ ${1:-} != --isolated ]]; then
    exec xvfb-run -a -s '-screen 0 1024x768x24' dbus-run-session -- bash "$0" --isolated
fi
unset WAYLAND_DISPLAY
export XDG_SESSION_TYPE=x11 GSK_RENDERER=cairo GTK_A11Y=none GIO_USE_VFS=local
unset OMP_THREAD_LIMIT
XDG_CONFIG_HOME=$(mktemp -d)
export XDG_CONFIG_HOME
trap 'kill $(jobs -pr) 2>/dev/null || :; rm -rf "$XDG_CONFIG_HOME"' EXIT
bin=${TEXTLENS_BIN:-target/debug/textlens}
if [[ ${WM:-openbox} == bspwm ]]; then
    bspwm -c /bin/true &
else
    openbox &
fi
sleep .5
xterm -T sh -fa 'DejaVu Sans Mono' -fs 25 -geometry 40x10+40+40 -bg white -fg black \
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
    [[ $(xdotool getactivewindow getwindowname) != TextLens* ]]
    [[ $(timeout 3 xclip -selection clipboard -out) == "$1" ]]
}
ready() {
    timeout 12 xdotool search --sync --onlyvisible --name '^TextLens .*Selecci' >/dev/null
}
copied() {
    timeout 6 bash -c 'until [[ $(xdotool getactivewindow getwindowname 2>/dev/null) == sh ]]; do sleep .1; done'
    check "$1"
}
kept() {
    ready
    sleep .2
    [[ $(xdotool getactivewindow getwindowname) == TextLens* ]]
    [[ $(timeout 3 xclip -selection clipboard -out) == "$1" ]]
}
exit_capture() {
    xdotool key Escape
    timeout 3 bash -c 'until [[ $(xdotool getactivewindow getwindowname 2>/dev/null) == sh ]]; do sleep .1; done'
}
snapshot() {
    sleep .15
    gm import -window root -depth 8 "ppm:$XDG_CONFIG_HOME/$1"
}
same_frame() {
    # Al recomponer transparencias, Cairo puede redondear un canal en ±1/255.
    gm compare -metric PAE -maximum-error 0.004 "$XDG_CONFIG_HOME/$1" "$XDG_CONFIG_HOME/$2" >/dev/null
}
mkdir -p "$XDG_CONFIG_HOME/textlens"
printf '[general]\nclose_after_copy=true\n[selection]\nhover_highlight=true\n' > "$XDG_CONFIG_HOME/textlens/config.toml"
"$bin" daemon &
sleep .7
[[ $("$bin" status) == residente ]]
if "$bin" capture --monitor 999 2>"$XDG_CONFIG_HOME/error"; then exit 1; fi
grep -q 'Monitor' "$XDG_CONFIG_HOME/error"
xdotool key Caps_Lock Num_Lock super+shift+t
ready
xdotool key Caps_Lock Num_Lock
snapshot initial
xdotool mousemove "$((X+360))" "$((Y+140))" click 1
snapshot blank
cmp "$XDG_CONFIG_HOME/initial" "$XDG_CONFIG_HOME/blank"
xdotool mousemove "$((X+40))" "$((Y+23))"
snapshot hover
cmp "$XDG_CONFIG_HOME/blank" "$XDG_CONFIG_HOME/hover"
xdotool click 1
snapshot selected
if cmp -s "$XDG_CONFIG_HOME/blank" "$XDG_CONFIG_HOME/selected"; then exit 1; fi
# El panel deja el foco y la selección en el lienzo. Esc solo cierra el panel.
xdotool key F1
snapshot help
if cmp -s "$XDG_CONFIG_HOME/selected" "$XDG_CONFIG_HOME/help"; then exit 1; fi
xdotool key Escape
snapshot dismissed
same_frame selected dismissed
xdotool mousemove "$((1024-70*${GDK_SCALE:-1}))" "$((30*${GDK_SCALE:-1}))" click 1 mousemove 460 345
snapshot button
same_frame help button
xdotool key Escape ctrl+c
kept 'Hello world'
xdotool mousemove "$((X+360))" "$((Y+140))" click 1
snapshot cleared
same_frame blank cleared
xdotool mousemove "$((X+40))" "$((Y+23))" click 1 mousemove "$((X+40))" "$((Y+63))"
xdotool key ctrl+c
kept 'Hello world'
xdotool mousemove "$((X+40))" "$((Y+63))" click 1 key ctrl+c
kept 'Hola mundo'
drag 8 23 93 23
xdotool key ctrl+c
kept Hello
exit_capture
"$bin" capture --monitor 0
ready
drag 204 63 136 23
xdotool key ctrl+shift+c
kept $'world\nHola mundo'
exit_capture
"$bin" capture --quick
sleep .5
drag 0 1 309 88
copied $'Hello world\nHola mundo'
"$bin" capture --profile accurate
timeout 8 xdotool search --sync --onlyvisible --name '^TextLens' >/dev/null
xdotool key Escape
sleep 1
check $'Hello world\nHola mundo'
# Las acciones enviadas desde el primer frame no deben perderse mientras llega el OCR.
"$bin" capture
timeout 5 xdotool search --sync --onlyvisible --name '^TextLens' >/dev/null
xdotool mousemove "$((X+40))" "$((Y+23))" click 1 key ctrl+c
kept 'Hello world'
exit_capture
"$bin" capture --profile accurate
timeout 5 xdotool search --sync --onlyvisible --name '^TextLens' >/dev/null
xdotool key r
timeout 3 xdotool search --sync --onlyvisible --name '^TextLens .*Regi' >/dev/null
drag 0 1 309 88
xdotool key ctrl+shift+c
kept $'Hello world\nHola mundo'
exit_capture
gm convert -size 700x300 xc:white -font /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf \
    -pointsize 40 -fill black -draw 'text 80,120 "Hola mundo Hello world"' "$XDG_CONFIG_HOME/sample.png"
"$bin" open "$XDG_CONFIG_HOME/sample.png"
ready
xdotool key ctrl+f
xdotool type world
xdotool key ctrl+c
kept world
xdotool key Escape
exit_capture
"$bin" capture --region
sleep .5
drag 0 1 309 88
ready
xdotool key ctrl+a ctrl+e ctrl+a
xdotool type 'Edited locally'
xdotool key ctrl+Return
check 'Edited locally'
for format in QRCODE CODE128; do
    zint -b "$format" --quietzones --scale=4 -d 'TextLens123' -o "$XDG_CONFIG_HOME/code.png"
    "$bin" open "$XDG_CONFIG_HOME/code.png"
    ready
    xdotool key q
    sleep 1
    xdotool key ctrl+Return
    check 'TextLens123'
done
# Con el residente activo, Ctrl+C sigue siendo SIGINT en la terminal enfocada.
xterm -T Interrupt -e sh -c 'trap "touch $XDG_CONFIG_HOME/interrupted; exit" INT; while :; do sleep .1; done' &
timeout 5 xdotool search --sync --onlyvisible --name '^Interrupt$' windowactivate --sync
xdotool key ctrl+c
timeout 3 bash -c 'until [[ -e "$XDG_CONFIG_HOME/interrupted" ]]; do sleep .1; done'
"$bin" stop
sleep .3
[[ $("$bin" status) == inactivo ]]
# Sin residente ni gestor de portapapeles, el dueño debe servir CLIPBOARD
# hasta que otra aplicación lo sustituya, conservando PRIMARY.
printf 'primary-sentinel' | xclip -selection primary
"$bin" open "$XDG_CONFIG_HOME/sample.png" &
owner=$!
ready
xdotool key ctrl+a Return
check 'Hola mundo Hello world'
[[ $(xclip -selection primary -out) == primary-sentinel ]]
[[ $("$bin" status) == portapapeles ]]
xterm -fa 'DejaVu Sans Mono' -T Paste -xrm 'XTerm*VT100.Translations: #override Ctrl <Key>v: insert-selection(CLIPBOARD)' \
    -e sh -c 'IFS= read -r value; [ "$value" = "Hola mundo Hello world" ] && touch "$XDG_CONFIG_HOME/pasted"' &
timeout 5 xdotool search --sync --onlyvisible --name '^Paste$' windowactivate --sync
xdotool key ctrl+v
sleep .2
xdotool key Return
timeout 5 bash -c 'until [[ -e "$XDG_CONFIG_HOME/pasted" ]]; do sleep .1; done'
printf 'replacement' | xclip -selection clipboard
timeout 5 tail --pid="$owner" -f /dev/null
wait "$owner"

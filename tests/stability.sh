#!/bin/bash
# Carga el motor una vez y mide únicamente las sesiones posteriores al calentamiento.
set -eu
if [[ ${1:-} != --isolated ]]; then
    exec xvfb-run -a -s '-screen 0 1024x768x24' dbus-run-session -- bash "$0" --isolated
fi
unset WAYLAND_DISPLAY
export XDG_SESSION_TYPE=x11 GSK_RENDERER=cairo GTK_A11Y=none GIO_USE_VFS=local OMP_THREAD_LIMIT=1
XDG_CONFIG_HOME=$(mktemp -d)
export XDG_CONFIG_HOME
trap 'kill $(jobs -pr) 2>/dev/null || :; rm -rf "$XDG_CONFIG_HOME"' EXIT
bin=${TEXTLENS_BIN:-target/debug/textlens}
openbox &
sleep .5
xterm -T 'Stability' -fa 'DejaVu Sans Mono' -fs 24 -geometry 40x10+30+30 \
    -e sh -c 'printf "Hello world\nHola mundo\n"; exec sleep 120' &
timeout 8 xdotool search --sync --onlyvisible --class XTerm >/dev/null
"$bin" daemon &
pid=$!
sleep 1
[[ $("$bin" status) == residente ]]
for i in {1..16}; do
    "$bin" capture
    timeout 12 xdotool search --sync --onlyvisible --name '^TextLens .*Selecci' >/dev/null
    xdotool key Escape
    timeout 3 bash -c 'until [[ $(xdotool getactivewindow getwindowname 2>/dev/null) == Stability ]]; do sleep .1; done'
    rss=$(awk '/^VmRSS:/ {print $2}' "/proc/$pid/status")
    descriptors=("/proc/$pid/fd/"*)
    if ((i == 5)); then
        baseline=$rss
        open=${#descriptors[@]}
    fi
done
printf 'RSS: %d → %d KiB; descriptores: %d → %d\n' "$baseline" "$rss" "$open" "${#descriptors[@]}"
# Admite variaciones del asignador sin tolerar una captura retenida por sesión.
((rss < baseline + 16384 && ${#descriptors[@]} <= open + 1))
"$bin" stop
wait "$pid"

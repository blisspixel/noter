#!/bin/sh
# Linux CI runs this as an unprivileged user in a private network namespace.
# Trace the test child tree only. Never print or upload raw trace data.
set -eu
umask 077
binary=${1:?pass a screenshot-qa enabled Noter binary}
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
export LC_ALL=C
unset WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS
export HOME="$work" XDG_DATA_HOME="$work/data" XDG_CONFIG_HOME="$work/config"
export LIBGL_ALWAYS_SOFTWARE=1

trace_sockets() {
    strace -f -qq -s 0 -e trace=socket -o "$work/sockets" -- "$@"
}

classify() {
    label=$1
    # Reject unknown families too. Ignore signal and process-exit records.
    awk -v label="$label" '
        /socket\(/ {
            if (!/socket\(AF_UNIX,/) bad++
            else local_count++
        }
        END {
            printf "%s: %d AF_UNIX sockets, %d other sockets\n", label, local_count, bad
            if (bad || (label == "X11" && !local_count)) exit 1
        }
    ' "$work/sockets"
}

# A child process creates sockets but never connects. Exercise both branches
# of the real classifier before an empty application trace can pass.
trace_sockets sh -c 'python3 -c "import socket; socket.socket().close()"; :'
grep -Fq 'socket(AF_INET,' "$work/sockets"
if classify control-ipv4; then
    echo 'Internet socket control incorrectly accepted.' >&2
    exit 1
fi
trace_sockets python3 -c 'import socket; socket.socket(socket.AF_UNIX).close()'
grep -Fq 'socket(AF_UNIX,' "$work/sockets"
classify control-local

check_local() {
    label=$1
    shift
    trace_sockets "$@"
    classify "$label"
}

check_local terminal python3 scripts/check_tui_pty.py "$binary"
check_local status env -u DISPLAY "$binary" update
check_local X11 "$binary" --theme dark --view markdown \
    --screenshot "$work/demo.png" docs/assets/noter-demo.md
test -s "$work/demo.png"

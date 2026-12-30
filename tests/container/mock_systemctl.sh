#!/bin/sh
# Mock systemctl for container testing.
#
# Handles start/stop/restart/is-active for the replay-control service.
# Manages the app process via a PID file. All other commands are no-ops.

PIDFILE="/var/run/replay-control.pid"
APP_BIN="/usr/local/bin/replay-control-app"
ENV_FILE="/etc/default/replay-control"

# Source environment if available
if [ -f "$ENV_FILE" ]; then
    . "$ENV_FILE"
fi
PORT="${PORT:-8080}"

get_pid() {
    if [ -f "$PIDFILE" ] && grep -qE "^State:[[:space:]]+[^Z[:space:]]" "/proc/$(cat "$PIDFILE")/status" 2>/dev/null; then
        cat "$PIDFILE"
    else
        echo ""
    fi
}

do_start() {
    pid=$(get_pid)
    if [ -n "$pid" ]; then
        echo "replay-control already running (pid $pid)"
        return 0
    fi
    # Redirect app output to PID 1's stdout/stderr so logs reach the
    # container's `podman logs` regardless of who called systemctl. Without
    # this, when an exec session (e.g. a test step) starts the service, the
    # app inherits the exec's pipe and dies with SIGPIPE the moment the
    # session closes — the new instance lives only a few ms.
    $APP_BIN --dangerous-disable-https --dangerous-allow-insecure-auth-over-http --port "$PORT" --site-root /usr/local/share/replay/site --storage-path /media/usb \
        </dev/null >/proc/1/fd/1 2>/proc/1/fd/2 &
    echo $! > "$PIDFILE"
    echo "Started replay-control (pid $!)"
}

do_stop() {
    pid=$(get_pid)
    if [ -n "$pid" ]; then
        kill "$pid" 2>/dev/null || true
        # Wait for process to exit
        for i in $(seq 1 50); do
            if [ -z "$(get_pid)" ]; then
                break
            fi
            sleep 0.1
        done
        # Force kill if still alive
        if [ -n "$(get_pid)" ]; then kill -9 "$pid" 2>/dev/null || true; fi
        rm -f "$PIDFILE"
        echo "Stopped replay-control (pid $pid)"
    else
        echo "replay-control is not running"
    fi
}

do_restart() {
    do_stop
    sleep 0.5
    do_start
}

do_is_active() {
    pid=$(get_pid)
    if [ -n "$pid" ]; then
        echo "active"
        return 0
    else
        echo "inactive"
        return 3
    fi
}

# Parse arguments
ACTION="$1"
SERVICE="$2"

# Only handle replay-control service
if [ "$SERVICE" != "replay-control" ] && [ "$SERVICE" != "replay-control.service" ]; then
    # No-op for other services
    exit 0
fi

case "$ACTION" in
    start)
        do_start
        ;;
    stop)
        do_stop
        ;;
    restart)
        do_restart
        ;;
    is-active)
        do_is_active
        ;;
    status)
        pid=$(get_pid)
        if [ -n "$pid" ]; then
            echo "replay-control.service - RePlay Control App"
            echo "   Active: active (running)"
            echo "   PID: $pid"
        else
            echo "replay-control.service - RePlay Control App"
            echo "   Active: inactive (dead)"
        fi
        ;;
    *)
        # No-op for unsupported commands (enable, disable, daemon-reload, etc.)
        exit 0
        ;;
esac

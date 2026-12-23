#!/bin/bash
# Start the installed app on a virtual screen, take a picture, ask it to
# end, and check that nothing keeps running.
set -euo pipefail
out=${1:-packaging/out}
home=$(mktemp -d)
export HOME=$home XDG_DATA_HOME=$home/data XDG_CONFIG_HOME=$home/config XDG_RUNTIME_DIR=$home/run
mkdir -p "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
export WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1
xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- bash -c '
  bhram-desktop & app=$!
  sleep 12
  kill -0 $app
  if command -v import >/dev/null; then import -window root "$0/started.png"; fi
  # A second start must not open a second app.
  timeout 20 bhram-desktop; sleep 1
  [ "$(pgrep -xc bhram-desktop)" = 1 ]
  kill -TERM $app; for i in $(seq 30); do kill -0 $app 2>/dev/null || break; sleep 0.5; done
  ! pgrep -x bhram-desktop && ! pgrep -x bhram && ! pgrep -x bhram-route
' "$out"
echo "started, single, ended cleanly"

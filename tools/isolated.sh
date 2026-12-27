#!/usr/bin/env bash
# Run only under an isolated X server and private D-Bus. niri renders into Xvfb.
set -euo pipefail
unset DISPLAY WAYLAND_DISPLAY NIRI_SOCKET SWAYSOCK DBUS_SESSION_BUS_ADDRESS
export XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_CONFIG_HOME=$XDG_RUNTIME_DIR/config XDG_CACHE_HOME=$XDG_RUNTIME_DIR/cache XDG_DATA_HOME=$XDG_RUNTIME_DIR/data
export QUAY_NO_UPDATE_CHECK=1
export LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe __GLX_VENDOR_LIBRARY_NAME=mesa __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
trap 'kill ${xpid:-} 2>/dev/null || true; sleep .15; rm -rf --one-file-system "$XDG_RUNTIME_DIR"' EXIT
Xvfb -displayfd 3 -screen 0 1680x1150x24 -nolisten tcp 3>"$XDG_RUNTIME_DIR/display" &
xpid=$!
for i in {1..100}; do test -s "$XDG_RUNTIME_DIR/display" && break; sleep .03; done
test -s "$XDG_RUNTIME_DIR/display"
export DISPLAY=:$(cat "$XDG_RUNTIME_DIR/display")
cat > "$XDG_RUNTIME_DIR/config.kdl" <<'KDL'
animations { off; }
window-rule { open-floating true; }
hotkey-overlay { skip-at-startup; }
KDL
dbus-run-session -- bash -ec '
  niri -c "$XDG_RUNTIME_DIR/config.kdl" >"$XDG_RUNTIME_DIR/log" 2>&1 &
  pid=$!
  trap "kill $pid 2>/dev/null || true" EXIT
  for i in {1..120}; do
    for sock in "$XDG_RUNTIME_DIR"/niri.*.sock; do
      if test -S "$sock"; then
        export NIRI_SOCKET="$sock" WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-* | rg -v "lock" | head -1)")
        test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
        unset DISPLAY
        "$@"
        exit
      fi
    done
    sleep .05
  done
  cat "$XDG_RUNTIME_DIR/log"
  exit 1
' _ "$@"

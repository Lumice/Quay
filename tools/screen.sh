#!/usr/bin/env bash
set -eu
test -f "$XDG_RUNTIME_DIR/config.kdl"
name=$1; shift
mkdir -p out
"$@" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
DISPLAY=:$(cat "$XDG_RUNTIME_DIR/display") xdotool mousemove 3 3
sleep 3
niri msg windows
for size in 1160x736 900x640; do
  niri msg action set-window-width "${size%x*}"
  niri msg action set-window-height "${size#*x}"
  niri msg action center-window
  sleep .55
  kill -0 "$pid"
  niri msg -j windows >"$XDG_RUNTIME_DIR/windows"
  geo=$(python3 -c 'import json,sys; layout=json.load(open(sys.argv[1]))[0]["layout"]; x,y=layout["tile_pos_in_workspace_view"]; w,h=layout["window_size"];print(f"{int(x)},{int(y)} {w}x{h}")' "$XDG_RUNTIME_DIR/windows")
  grim -g "$geo" "out/$name-$size.png" || grim "out/$name-$size.png"
done

"""Sample actual startup frames in the private niri session from tools/isolated.sh."""

import json
import os
import subprocess
import sys
import time
from itertools import groupby
from pathlib import Path

runtime = Path(os.environ["XDG_RUNTIME_DIR"])
assert (runtime / "config.kdl").is_file() and Path(
    os.environ["NIRI_SOCKET"]
).parent == runtime
config = Path(os.environ["XDG_CONFIG_HOME"])
data = Path(os.environ["XDG_DATA_HOME"])
assert config.parent == data.parent == runtime
env = dict(os.environ, DISPLAY=":" + (runtime / "display").read_text().strip())
(config / "rice/current").mkdir(parents=True, exist_ok=True)
(config / "rice/current/theme.env").write_text("KDE_SCHEME=Fixture\n")
(data / "color-schemes").mkdir(parents=True, exist_ok=True)
scheme = data / "color-schemes/Fixture.colors"


def palette(rgb):
    scheme.write_text(
        "[Colors:Window]\nBackgroundNormal="
        + rgb
        + "\n[Colors:View]\nBackgroundNormal=42,32,55\nForegroundNormal=250,250,250\nDecorationFocus=180,156,222\n"
    )


def windows():
    return json.loads(subprocess.check_output(["niri", "msg", "-j", "windows"]))


def mouse(*args):
    subprocess.run(["xdotool", *map(str, args)], env=env, check=True)
    time.sleep(0.2)


def color():
    # The left margin of the landing view has a uniform window background.
    raw = subprocess.check_output(["grim", "-g", "110,180 8x8", "-t", "ppm", "-"])
    return raw[-3:].hex()


def close(proc):
    if proc.poll() is None:
        if windows():
            subprocess.run(["niri", "msg", "action", "close-window"], check=True)
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait(timeout=3)
    time.sleep(0.25)


assert not windows()
palette("31,20,45")
p = subprocess.Popen(sys.argv[1:])
try:
    time.sleep(1.6)
    assert windows(), "Quay did not show a window"
    subprocess.run(["niri", "msg", "action", "set-window-height", "736"], check=True)
    subprocess.run(["niri", "msg", "action", "center-window"], check=True)
    time.sleep(0.2)
    wid = (
        subprocess.check_output(
            ["xdotool", "search", "--onlyvisible", "--name", ".*"], env=env
        )
        .decode()
        .splitlines()[-1]
    )
    mouse("windowfocus", wid, "mousemove", 1074, 58, "click", 1)
    mouse("mousemove", 595, 389, "click", 1)
    mouse("mousemove", 130, 140, "click", 1)
    time.sleep(0.75)
    assert color() == "1f142d", "Could not set System mode"
finally:
    close(p)


def check(expected, *args):
    idle = color()
    start = time.monotonic()
    proc = subprocess.Popen([*sys.argv[1:], *args])
    samples = []
    try:
        while time.monotonic() - start < 1.6:
            samples.append(color())
        groups = [(key, len(list(group))) for key, group in groupby(samples)]
        print("Startup RGB samples", groups, flush=True)
        visible = [c for c in samples if c != idle]
        assert visible and set(visible) == {expected}, (expected, groups)
        if not args:
            palette("28,44,32")
            time.sleep(0.9)
            assert color() == "1c2c20", "Live palette update failed"
    finally:
        close(proc)


# Change the system palette while the app is closed, to rule out stale caches.
palette("36,21,59")
check("24153b")
check("e9edf0", "--light")

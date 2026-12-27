"""Switch a live two-OS catalog to a three-OS archive inside tools/isolated.sh."""

import json
import os
import struct
import subprocess
import sys
import time
import zipfile
from pathlib import Path

runtime = Path(os.environ["XDG_RUNTIME_DIR"])
assert (runtime / "config.kdl").is_file() and Path(
    os.environ["NIRI_SOCKET"]
).parent == runtime
env = dict(os.environ, DISPLAY=":" + (runtime / "display").read_text().strip())


def mouse(*args):
    subprocess.run(["xdotool", *map(str, args)], env=env, check=True)
    time.sleep(0.28)


def fixture(name, paths):
    src = runtime / (name + ".zip")
    with zipfile.ZipFile(src, "w") as z:
        for i, path in enumerate(paths, 1):
            row = (
                bytes([10, len(path)]) + path + bytes([16, i, 42, 20]) + bytes([i]) * 20
            )
            body = bytes([10, len(row)]) + row
            z.writestr(
                f"{i}_1.manifest",
                struct.pack("<II", 0x71F617D0, len(body))
                + body
                + struct.pack("<II", 0x1F4812BE, 2)
                + bytes([8, i]),
            )
    return src


def launch(src):
    proc = subprocess.Popen([*sys.argv[1:], src])
    time.sleep(1.6)
    for action in (["set-window-height", "736"], ["center-window"]):
        subprocess.run(["niri", "msg", "action", *action], check=True)
    time.sleep(0.25)
    return proc


def click(x, y):
    mouse("mousemove", x, y, "click", 1)


base = [b"app.exe", b"Example.app/Contents/foo"]
p = launch(fixture("Three", base + [b"app.sh"]))
subprocess.run(["niri", "msg", "action", "close-window"], check=True)
p.wait(timeout=5)
p = launch(fixture("Two", base))
try:
    wid = (
        subprocess.check_output(
            ["xdotool", "search", "--onlyvisible", "--name", ".*"], env=env
        )
        .decode()
        .splitlines()[-1]
    )
    mouse("windowfocus", wid)
    click(1136, 139)  # macOS
    click(272, 59)  # recent sources
    click(640, 448)  # reopen Three
    time.sleep(0.45)
    assert (
        "Three"
        in json.loads(subprocess.check_output(["niri", "msg", "-j", "windows"]))[0][
            "title"
        ]
    )

    def sample(x):
        return subprocess.check_output(
            ["grim", "-g", f"{x},130 2x2", "-t", "ppm", "-"]
        )[-3:].hex()

    assert sample(1060) != sample(1130), "Linux and macOS both show selected"
    click(1074, 138)
    mouse("mousemove", 5, 5)
    assert sample(1060) != sample(1130)
    click(950, 716)  # queue only, never start a transfer
    plan = json.loads((runtime / "data/io.github.lumice.quay/queue.json").read_text())
    assert not plan["running"]
    assert [(j["platform"], j["bytes"]) for j in plan["jobs"]] == [("Linux", 3)]
    print("Picker switched from two to three platforms and queued only Linux.")
finally:
    p.terminate()
    p.wait(timeout=5)

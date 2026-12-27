"""Run only with tools/isolated.sh, inside its private Xvfb and Wayland session."""

import hashlib
import io
import json
import os
import random
import signal
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zipfile
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from cryptography.hazmat.primitives import padding
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

runtime = Path(os.environ["XDG_RUNTIME_DIR"])
assert (runtime / "config.kdl").is_file() and Path(
    os.environ["NIRI_SOCKET"]
).parent == runtime
env = dict(os.environ, DISPLAY=":" + (runtime / "display").read_text().strip())


def mouse(*args):
    subprocess.run(["xdotool", *map(str, args)], env=env, check=True)
    time.sleep(0.16)


def var(n):
    return bytes([n]) if n < 128 else bytes([128 + (n & 127)]) + var(n >> 7)


def blob(key, data):
    return var(key * 8 + 2) + var(len(data)) + data


key = bytes(range(32))
iv = bytes(range(16))
mode = os.environ.get("QUAY_SELECTION_TEST", "single")
queued = mode == "queue"
variants = mode in ("variants", "long-dark", "unresolved")
bundle = "DLCs/preorder/dlc-preorder-art_assets_all.bundle"
if mode == "long-dark":
    bundle = "tld_dlc/TFTFT/0761ea0527943f70e9f346a51f845dab.bundle"
requested_depots = []
received = []
samples = []
chunks = {}


def mapping(path, data):
    sha = hashlib.sha1(data).digest()
    chunk = (
        blob(1, sha)
        + b"\x15"
        + struct.pack("<I", zlib.adler32(data, 0))
        + b"\x20"
        + var(len(data))
        + b"\x28"
        + var(len(chunks[sha.hex()]))
    )
    return blob(
        1,
        blob(1, path.encode())
        + b"\x10"
        + var(len(data))
        + blob(5, sha)
        + blob(6, chunk),
    )


def make_manifest(depot, payload):
    meta = b"\x08" + var(depot)
    return (
        struct.pack("<II", 0x71F617D0, len(payload))
        + payload
        + struct.pack("<II", 0x1F4812BE, len(meta))
        + meta
    )


for i in range(6 if variants else 3):
    data = random.Random(i).randbytes(128 * 1024) if queued else bytes([i + 65]) * 1024
    samples.append(data)
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("file", data)
    pad = padding.PKCS7(128).padder()
    padded = pad.update(buf.getvalue()) + pad.finalize()
    encrypted = Cipher(algorithms.AES(key), modes.ECB()).encryptor().update(
        iv
    ) + Cipher(algorithms.AES(key), modes.CBC(iv)).encryptor().update(padded)
    sha = hashlib.sha1(data).digest()
    chunks[sha.hex()] = encrypted
manifest = make_manifest(
    1, b"".join(mapping(f"part{i}.txt", data) for i, data in enumerate(samples))
)


def write_variants(z):
    long_dark = mode == "long-dark"
    app = 305620 if long_dark else 1
    owner = 2091330 if long_dark else 100
    lua = f"-- MAIN APP\naddappid({app}) -- Local fixture\n"
    base = (
        ["game.exe", "game.sh", "Game.app/Contents/game"]
        if long_dark
        else ["game.exe", "Game.app/Contents/game", "game.sh"]
    )
    for i, path in enumerate(base + [bundle] * 3):
        depot = (app + i + 1) if i < 3 else owner + i - 2
        if i == 3:
            lua += (
                f"-- DLCS WITH DEPOTS\n-- Bonus (AppID: {owner})\naddappid({owner})\n"
            )
        label = f"Depot {depot}"
        if i >= 3 and mode == "variants":
            label = "Bonus (" + ["Windows", "OSX", "Linux"][i - 3] + ")"
        lua += f'addappid({depot}, 1, "{key.hex()}") -- {label}\n'
        payload = mapping(path, samples[i])
        if long_dark and i == 3:
            payload += mapping("windows-only.txt", samples[0])
        z.writestr(f"{depot}_1.manifest", make_manifest(depot, payload))
    z.writestr(f"{app}.lua", lua)


class Server(BaseHTTPRequestHandler):
    def do_GET(self):
        sha = self.path.split("/")[-1]
        data = chunks[sha]
        received.append(sha)
        requested_depots.append(int(self.path.split("/")[2]))
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


server = ThreadingHTTPServer(("127.0.0.1", 0), Server)
threading.Thread(target=server.serve_forever, daemon=True).start()


def process_for(*args):
    return subprocess.Popen(
        [*sys.argv[1:], *args],
        start_new_session=True,
        env=dict(
            os.environ,
            HTTP_PROXY="http://127.0.0.1:1",
            HTTPS_PROXY="http://127.0.0.1:1",
            NO_PROXY="127.0.0.1",
        ),
    )


def crash(proc):
    if proc.poll() is None:
        os.killpg(proc.pid, signal.SIGKILL)
        proc.wait(timeout=5)
        time.sleep(0.5)


def until(predicate, timeout=10):
    start = time.monotonic()
    while not predicate():
        if time.monotonic() - start > timeout:
            subprocess.run(["grim", "out/queue-failure.png"], check=True)
            raise AssertionError(f"Timed out with requests {received}")
        time.sleep(0.04)


def queue_test(directory, src):
    journal = Path(os.environ["XDG_DATA_HOME"]) / "io.github.lumice.quay/queue.json"

    def plan():
        return json.loads(journal.read_text())

    def start(*args):
        p = process_for(*args)
        time.sleep(1.6)
        subprocess.run(
            ["niri", "msg", "action", "set-window-height", "736"], check=True
        )
        subprocess.run(["niri", "msg", "action", "center-window"], check=True)
        time.sleep(0.2)
        wid = (
            subprocess.check_output(
                ["xdotool", "search", "--onlyvisible", "--name", ".*"], env=env
            )
            .decode()
            .splitlines()[-1]
        )
        mouse("windowfocus", wid)
        return p

    def click(x, y):
        mouse("mousemove", x, y, "click", 1)

    def host():
        click(1110, 518)
        mouse("key", "ctrl+a")
        mouse("type", "--delay", "12", "127.0.0.1:" + str(server.server_port))

    other = directory / "second.zip"
    with zipfile.ZipFile(other, "w") as z:
        z.writestr(
            "2.lua", f'addappid(2) -- Another fixture\naddappid(1, 1, "{key.hex()}")'
        )
        z.writestr("1_1.manifest", manifest)
    p = start(src)
    try:
        host()
        click(367, 387)  # Keep first two files.
        click(950, 716)
        until(journal.exists)
        assert not plan()["running"]
        click(657, 435)
        mouse("key", "ctrl+a")
        mouse("type", "--delay", "22", "0.125")
        click(802, 435)
        until(lambda: plan()["rate"] == 131072)
        crash(p)
        p = start(other)
        assert not received
        host()
        click(367, 279)
        click(367, 387)  # Keep only last file.
        click(950, 716)
        until(lambda: len(plan()["jobs"]) == 2)
        assert [j["indices"] for j in plan()["jobs"]] == [[0, 1], [2]]
        subprocess.run(["grim", "out/queue-synthetic.png"], check=True)
        mouse("key", "Escape")
        click(1110, 716)
        until(lambda: len(received) == 2)
        assert plan()["running"]
        assert (directory / "1" / "part0.txt").read_bytes() == samples[0]
        crash(p)
        assert plan()["running"]
        p = start()
        until(lambda: not plan()["jobs"])
        assert not plan()["running"]
        a, b, c = list(chunks)
        assert received == [a, b, b, c], received
        assert (directory / "1" / "part1.txt").read_bytes() == samples[1]
        assert (directory / "2" / "part2.txt").read_bytes() == samples[2]
        assert not (directory / "1" / "part2.txt").exists()
        assert not (directory / "2" / "part0.txt").exists()
        print(
            "Queue recovered in order, preserving two destinations and selections. Only the interrupted file was retried."
        )
    finally:
        crash(p)


Path(".scratch").mkdir(exist_ok=True)
Path("out").mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=Path.cwd() / ".scratch") as d:
    src = Path(d) / "fixture.zip"
    with zipfile.ZipFile(src, "w") as z:
        if variants:
            write_variants(z)
        else:
            z.writestr("1.lua", f'addappid(1, 1, "{key.hex()}") -- Local fixture')
            z.writestr("1_1.manifest", manifest)
    if queued:
        queue_test(Path(d), src)
        sys.exit(0)
    if mode == "responsive":
        # Deliberately keep the external launcher open until after the UI check.
        launcher = Path(d) / "xdg-open"
        launcher.write_text(
            '#!/bin/sh\nprintf "%s" "$1" > "$XDG_RUNTIME_DIR/launched"\n'
            'for i in $(seq 1 120); do test -e "$XDG_RUNTIME_DIR/release" && break; sleep .1; done\n'
            'touch "$XDG_RUNTIME_DIR/exited"\n'
        )
        launcher.chmod(0o755)
        os.environ["PATH"] = d + ":" + os.environ["PATH"]
    process = process_for(src)
    try:
        time.sleep(2)

        def niri(*args):
            return subprocess.check_output(["niri", "msg", *args])

        niri("action", "set-window-height", "736")
        niri("action", "center-window")
        time.sleep(0.25)
        window = json.loads(niri("-j", "windows"))[0]
        assert "Local fixture" in window["title"], window
        x, y = window["layout"]["tile_pos_in_workspace_view"]

        def click(a, b):
            mouse("mousemove", int(x) + a, int(y) + b, "click", 1)

        wid = (
            subprocess.check_output(
                ["xdotool", "search", "--onlyvisible", "--name", ".*"], env=env
            )
            .decode()
            .splitlines()[-1]
        )
        mouse("windowfocus", wid)
        click(1050, 486)
        mouse("type", "--delay", "18", "127.0.0.1:" + str(server.server_port))
        expected = [1]
        if variants:
            click(1018, 106)  # Linux
        elif mode in ("single", "responsive"):
            click(307, 247)
            click(307, 319)
        elif mode == "shift":
            click(307, 247)
            click(307, 283)
            mouse("keydown", "Shift_L")
            click(307, 319)
            mouse("keyup", "Shift_L")
            expected = [0, 1]
        elif mode in ("drag", "ctrl"):
            if mode == "drag":
                mouse("mousemove", int(x) + 420, int(y) + 283, "mousedown", 1)
                mouse("mousemove", int(x) + 420, int(y) + 319)
                mouse("mouseup", 1)
                expected = [0, 1]
            else:
                click(420, 283)
                mouse("keydown", "Control_L")
                click(420, 355)
                mouse("keyup", "Control_L")
                expected = [0, 2]
            subprocess.run(["grim", f"out/highlights-{mode}.png"], check=True)
            click(810, 617)  # Only these
        else:
            raise ValueError(mode)
        subprocess.run(["grim", "out/selection.png"], check=True)
        if os.environ.get("CHECK_INPUT"):
            sys.exit(0)
        click(1050, 684)
        time.sleep(1.3)
        if mode == "unresolved":
            assert not requested_depots
            subprocess.run(["grim", "out/resolve-files.png"], check=True)
            click(541, 469)  # Keep the third depot (103).
            click(1050, 684)
            time.sleep(1)
        subprocess.run(["grim", "out/transferred.png"], check=True)
        if variants:
            long_dark = mode == "long-dark"
            root = Path(d) / ("305620" if long_dark else "1")
            expected_ids = [305622, 2091333] if long_dark else [4, 103]
            assert sorted(requested_depots) == expected_ids, requested_depots
            assert not (root / "windows-only.txt").exists()
            assert (root / "game.sh").read_bytes() == samples[1 if long_dark else 2]
            assert (root / bundle).read_bytes() == samples[5]
            assert not (root / "game.exe").exists() and not (root / "Game.app").exists()
            expected = sorted(requested_depots)
        else:
            files = sorted((Path(d) / "1").glob("*.txt"))
            assert [f.name for f in files] == [f"part{i}.txt" for i in expected], files
            for f, i in zip(files, expected):
                assert f.read_bytes() == bytes([65 + i]) * 1024, f
        if mode == "responsive":

            def backdrop():
                # Opening Settings darkens the empty left margin.
                area = f"{int(x) + 8},{int(y) + 300} 4x4"
                return subprocess.check_output(["grim", "-g", area, "-t", "ppm", "-"])[
                    -3:
                ]

            original = backdrop()
            click(744, 684)  # Open folder
            until(lambda: (runtime / "launched").is_file(), 2)
            assert Path((runtime / "launched").read_text()) == Path(d) / "1"
            click(1013, 27)  # Settings
            until(lambda: backdrop() != original, 2)
            mouse("key", "Escape")
            until(lambda: backdrop() == original, 2)
            assert not (runtime / "exited").exists()
            (runtime / "release").touch()
            until(lambda: (runtime / "exited").exists(), 2)
            print(
                "Settings opened and closed while the file manager was still running."
            )
        click(1025, 600)
        time.sleep(0.5)
        subprocess.run(["grim", "out/verified.png"], check=True)
        print(f"{mode}: selected files {expected} match the local CDN fixture")
    finally:
        if mode == "responsive":
            (runtime / "release").touch()
        process.terminate()
        process.wait(timeout=5)

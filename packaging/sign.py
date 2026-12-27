"""Generate signed update metadata for an already tested pair of release builds."""

import base64
import hashlib
import json
import os
import subprocess
import tarfile
import tempfile
import tomllib
from pathlib import Path

root = Path(__file__).resolve().parents[1]
out = root / "out"
version = tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"]
for filename in ["tauri.conf.json", "package.json", "package-lock.json"]:
    if json.loads((root / filename).read_text())["version"] != version:
        raise SystemExit(f"Version mismatch in {filename}")
key = Path(os.environ["QUAY_SIGNING_KEY"]).expanduser().resolve(strict=True)
if root in key.parents or (os.name == "posix" and key.stat().st_mode & 0o077):
    raise SystemExit(
        "Keep the signing key outside the checkout and restrict its permissions."
    )
pubkey = root / "packaging/update.pub"
if (
    subprocess.check_output(["openssl", "pkey", "-in", key, "-pubout"])
    != pubkey.read_bytes()
):
    raise SystemExit("Signing key does not match the Quay public key")


def sign(path):
    sig = subprocess.check_output(
        ["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", path]
    )
    with tempfile.NamedTemporaryFile() as f:
        f.write(sig)
        f.flush()
        subprocess.run(
            [
                "openssl",
                "pkeyutl",
                "-verify",
                "-rawin",
                "-pubin",
                "-inkey",
                pubkey,
                "-in",
                path,
                "-sigfile",
                f.name,
            ],
            check=True,
        )
    return sig


# Check the actual release payloads before using the signing key.
marker = f"Quay/{version} (desktop)".encode()
linux = (out / "quay-linux-x64").read_bytes()
with tarfile.open(out / "Quay-linux-x64.tar.gz", "r:gz") as archive:
    packaged = archive.extractfile("Quay/quay").read()
if (
    marker not in linux
    or linux != packaged
    or linux != (root / "target/release/workbench").read_bytes()
):
    raise SystemExit("Rebuild the Linux artifacts before signing")
windows = subprocess.check_output(
    ["7z", "x", "-so", out / "Quay-Setup-x64.exe", "Quay.exe"]
)
winbuild = (
    Path(os.environ.get("WINDOWS_TARGET_DIR", root / "target/windows"))
    / "x86_64-pc-windows-gnu/release"
)
if marker not in windows or windows != (winbuild / "workbench.exe").read_bytes():
    raise SystemExit("Rebuild the Windows installer before signing")
assets = ["Quay-linux-x64.tar.gz", "Quay-Setup-x64.exe", "quay-linux-x64"]
hashes = {
    file: hashlib.sha256((out / file).read_bytes()).hexdigest() for file in assets
}
with tempfile.NamedTemporaryFile() as manifest:
    body = json.dumps(
        {"version": version, "artifacts": hashes}, sort_keys=True, separators=(",", ":")
    ).encode()
    manifest.write(body)
    manifest.flush()
    signed = sign(manifest.name)
envelope = {
    "signed": base64.b64encode(body).decode(),
    "signature": base64.b64encode(signed).decode(),
}
(out / "latest.json").write_text(json.dumps(envelope) + "\n")
hashes["latest.json"] = hashlib.sha256((out / "latest.json").read_bytes()).hexdigest()
checksums = out / "SHA256SUMS"
checksums.write_text("".join(f"{v}  {k}\n" for k, v in hashes.items()))
(out / "SHA256SUMS.sig").write_bytes(sign(checksums))
print(
    f"Signed v{version}. Upload the three assets, latest.json, SHA256SUMS and SHA256SUMS.sig."
)

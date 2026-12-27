"""Collect pinned dependency names and available license texts for binary releases."""

import json
import subprocess
from pathlib import Path

packages = {}
for target in ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu"):
    result = subprocess.check_output(
        [
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--features",
            "desktop",
            "--filter-platform",
            target,
        ]
    )
    for package in json.loads(result)["packages"]:
        if package["source"]:
            packages[package["name"] + " " + package["version"]] = (
                Path(package["manifest_path"]).parent,
                package["license"],
                package["repository"],
            )
for name in (
    "svelte",
    "@tauri-apps/api",
    "@fontsource-variable/inter",
    "@lucide/svelte",
):
    folder = Path("node_modules") / name
    data = json.loads((folder / "package.json").read_text())
    packages[name + " " + data["version"]] = (
        folder,
        data["license"],
        "https://www.npmjs.com/package/" + name,
    )

texts = {}
with open("out/NOTICE.txt", "w", encoding="utf-8") as file:
    print(Path("THIRD_PARTY.md").read_text(), file=file)
    for name, (folder, license_name, repo) in sorted(packages.items()):
        print(name, license_name, repo or "", file=file)
        for license_file in sorted(folder.iterdir()):
            if license_file.is_file() and license_file.name.upper().startswith(
                ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE")
            ):
                body = license_file.read_text(
                    encoding="utf-8", errors="replace"
                ).strip()
                if body:
                    texts.setdefault(body, []).append(name)
    for body, names in texts.items():
        print("\n---\n", ", ".join(names), "\n", body, file=file)

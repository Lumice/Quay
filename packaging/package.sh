#!/usr/bin/env bash
set -euo pipefail
mkdir -p out
rm -f out/{latest.json,SHA256SUMS.sig,SHA256SUMS,Quay-Setup-x64.exe,Quay-linux-x64.tar.gz,quay-linux-x64}
python3 packaging/notices.py
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
pkg=$dir/Quay
mkdir -p "$pkg/icons"
install -m755 target/release/workbench "$pkg/quay"
cp "$pkg/quay" out/quay-linux-x64
cp -R icons/hicolor "$pkg/icons"
cp packaging/{install.sh,quay.desktop} packaging/update.pub out/NOTICE.txt LICENSE README.md "$pkg/"
cp node_modules/@fontsource-variable/inter/LICENSE "$pkg/Inter-LICENSE"
cp node_modules/@lucide/svelte/LICENSE "$pkg/Lucide-LICENSE"
tar -C "$dir" -czf out/Quay-linux-x64.tar.gz Quay
win=$(realpath "${WINDOWS_TARGET_DIR:-target/windows}/x86_64-pc-windows-gnu/release")
version=$(node -p "require('./tauri.conf.json').version")
makensis "-DVERSION=$version" "-DWINBUILD=$win" packaging/windows.nsi
(cd out && sha256sum Quay-linux-x64.tar.gz Quay-Setup-x64.exe quay-linux-x64 > SHA256SUMS)

#!/usr/bin/env bash
# Unpack a link-only glibc sysroot for the release executable.
set -euo pipefail
mkdir -p .scratch/bionic
cd .scratch/bionic
for name in libc6 libc6-dev; do
  test -f "$name.deb" || curl -fsSL "https://archive.ubuntu.com/ubuntu/pool/main/g/glibc/${name}_2.27-3ubuntu1.6_amd64.deb" -o "$name.deb"
done
sha256sum --check <<'HASH'
96ae7d2cf38f0547ca3cccb3344c8802fdf5bcd71c4b6d9aed09558ac8cc87db  libc6-dev.deb
5b813d4512491cd8fb30b2eb9192349ee75ffe3c9f21ae136cc7b2429f70c3b2  libc6.deb
HASH
for package in libc6.deb libc6-dev.deb; do ar p "$package" data.tar.xz | tar -xJ; done
base=$PWD
cd usr/lib/x86_64-linux-gnu
sed -i -E "s| (/(usr/)?lib/)| $base\1|g" libc.so libpthread.so libm.so
for file in *.so; do
  if test -L "$file" && [[ $(readlink "$file") = /* ]]; then
    ln -sfn "$base$(readlink "$file")" "$file"
  fi
done

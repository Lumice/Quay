#!/usr/bin/env bash
set -eu
lib=$PWD/.scratch/bionic/usr/lib/x86_64-linux-gnu
exec gcc -B"$lib/" -L"$lib" -Wl,--allow-shlib-undefined "$@"

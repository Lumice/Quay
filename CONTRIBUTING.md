# Contributing to Quay

Use a current stable Rust toolchain, Node.js 24 or newer, npm, a C/C++ toolchain and pkg-config. Linux desktop builds need the GTK 3, WebKitGTK 4.1 and D-Bus development packages. Windows desktop builds need the Windows SDK and a compatible Rust toolchain. The engine can be tested without a desktop webview.

```sh
npm ci
npm run check
cargo fmt --check
cargo test --locked
npm run build
```

The desktop binary is `target/release/workbench` before packaging. Use `npm start` for local development. Set `QUAY_NO_UPDATE_CHECK=1` to skip automatic startup checks when testing. Change the repository URL and update key before distributing a fork.

## Layout

- `src/archive.rs`, `src/platform.rs` and `src/catalog.rs` read the archive and build the selection.
- `src/engine.rs`, `src/codec.rs` and `src/queue.rs` handle verified transfers and recovery.
- `src/main.rs` exposes the Tauri commands. The Svelte frontend is under `ui/`.
- `tools/fixture/` generates synthetic encrypted data for local tests. Use fictional paths and keys for new cases.

## Desktop checks on Linux

The isolated harness requires Xvfb, niri, Mesa software rendering, D-Bus, grim, xdotool, ripgrep and Python 3 with cryptography. Each invocation gets a private display and temporary application state. The queue test intentionally terminates its own test process.

```sh
tools/isolated.sh python3 -I tools/platform_switch.py target/release/workbench
tools/isolated.sh python3 -I tools/startup_theme.py target/release/workbench
env QUAY_SELECTION_TEST=queue tools/isolated.sh python3 -I tools/interaction.py target/release/workbench
```

Other selection modes include `single`, `ctrl`, `drag`, `shift`, `responsive`, `long-dark`, `variants` and `unresolved`. The default Rust tests use synthetic data. Ignored tests require separately supplied fixtures. Never upload real content or private keys.

## Benchmarking

Run from a local SSD with enough free space. The fake CDN uses HTTP loopback and alternating random and compressible data. The measured interval includes allocation, download, decoding, positional writes, sync and file verification. Sizes below are MiB.

```sh
cargo run --release --bin bench -- zstd 512
cargo run --release --bin bench -- lzma 128
```

For a pull request, include the behavior you observed, the change and a focused regression check. Include screenshots for visual changes, with personal paths removed.

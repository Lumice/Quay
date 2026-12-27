# Updates and release verification

Quay checks for a newer stable release at startup, at most once per day following a successful check. Open **Updates** in the top bar to opt out or check immediately. After you confirm, Quay downloads the appropriate x64 asset, checks the Ed25519 signature on the manifest and checks the asset’s SHA-256 digest before installation. The public verification key ships in the app. A failed verification leaves the current executable in place.

On Linux, Quay needs write access to its directory and the executable name `quay`. The update replaces that executable atomically. Close and reopen the app to run it. On Windows, Quay opens the verified per-user installer and exits. Finish the installer before opening the new version. Finish or stop transfers before installing. Versions 0.2.0 and earlier require a one-time manual upgrade. The first release used an incorrect URL when fetching the installer.

## Check a download

Obtain the [public key](../packaging/update.pub) from a trusted copy of Quay or this repository. Download SHA256SUMS and SHA256SUMS.sig along with your chosen package. With OpenSSL 3 and GNU coreutils, run these from your download directory.

```sh
openssl pkeyutl -verify -pubin -inkey update.pub -rawin -in SHA256SUMS -sigfile SHA256SUMS.sig
sha256sum --check --ignore-missing SHA256SUMS
```

Check for successful signature verification and an OK result for your specific package. The detached signature is separate from Windows Authenticode.

## Maintainer release procedure

Build from a clean tag on Linux with the development dependencies in the contributing guide, MinGW-w64, the x86_64-pc-windows-gnu Rust target, NSIS, 7-Zip, Python 3.11+ and OpenSSL 3. The compatibility script unpacks checksum-pinned glibc link files locally. The target distribution must still provide compatible GTK and WebKitGTK libraries.

```sh
npm ci
npm run web
packaging/glibc.sh
cargo rustc --release --locked --features desktop --bin workbench -- -C linker-flavor=gcc -C linker=packaging/link.sh
env CARGO_TARGET_DIR=target/windows cargo build --locked --release --features desktop --bin workbench --target x86_64-pc-windows-gnu
packaging/package.sh
```

Run the desktop smoke tests and inspect the packages. Set QUAY_SIGNING_KEY to an owner-only Ed25519 PEM file outside the repository. Never share it, put it in a build artifact or commit it. The matching public key is in packaging/update.pub. Keep an encrypted backup. Loss of the key requires a manual installation to establish trust in a new key.

Run `python3 packaging/sign.py` and independently verify the checksums. Create a GitHub Release tagged v followed by the version in Cargo.toml. Upload exactly the two user packages, quay-linux-x64, latest.json, SHA256SUMS and SHA256SUMS.sig. Publish only after verifying all files. The app fetches latest.json from the latest GitHub release. The signed payload binds a stable version to hashes of the release assets, whose URLs are derived from that version.

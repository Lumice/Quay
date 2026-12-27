<div align="center">
  <img src="icons/quay.svg" alt="" width="68">
  <h1>Quay</h1>
  <p>Pick the files you need from a Steam depot archive, queue them, and resume where you left off.</p>
  <p><a href="https://github.com/Lumice/Quay/releases/latest/download/Quay-linux-x64.tar.gz">Linux x64</a> · <a href="https://github.com/Lumice/Quay/releases/latest/download/Quay-Setup-x64.exe">Windows x64</a> · <a href="https://github.com/Lumice/Quay/releases">Release notes</a></p>
</div>

![Quay showing a synthetic archive with several platforms and a file selection](docs/quay.png)

Quay is a native Rust downloader with a Tauri and Svelte desktop interface. Both builds use the same engine. Linux needs no Wine.

## Install

**Linux** — Extract the archive and run `Quay/quay`. To add a menu entry and icons, run the included `Quay/install.sh` under your own account. The optional installer uses Bash and Python 3. Quay needs GTK 3, WebKitGTK 4.1 with its helper processes, and a working desktop file portal.

**Windows** — Run `Quay-Setup-x64.exe`. The per-user installer includes the x64 loader. Install the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) if needed. The installer does not have a Windows Authenticode certificate.

[Verify the signed checksums](docs/updates.md) before installing. If you have 0.2.0 or earlier, install the current package manually once. The updater in 0.2.0 can detect releases but fails to download them.

## Download a selection

1. Drop a ZIP into Quay, press **Ctrl+O** or choose a recent source. A source normally contains a Lua file and its corresponding depot manifests. For separate files, keep the matching Lua and `<depot>_<manifest>.manifest` files together.
2. Choose a platform and click a depot name to narrow the list. Use **Ctrl+F** to search. Drag over filenames or Shift-click a range. Ctrl-click adds individual rows. **Only these** unchecks everything else on the active platform, including hidden files. Space toggles a highlighted group.
3. Pick a dedicated destination. Quay preallocates files and repairs them in place. Existing files at matching paths can be resized or overwritten.
4. Choose **Download**, or use **Add to queue** to save multiple selections and destinations. Open **Queue** to reorder jobs or set a shared bandwidth limit in MiB/s. Zero removes the limit.

**Pause** holds the transfer. **Stop** keeps completed chunks. After an unexpected exit, Quay resumes a running queue on next launch. Keep the original archives in place. If one changed, review and requeue the selection.

**Verify files** reads the selection and checks file sizes and SHA-1 without downloading anything. A normal resume can skip unchanged files and fetch only missing or damaged chunks. **Details** shows live throughput, server, stage timings and a log.

## Platforms and appearance

Quay uses depot configuration, file names and shared folders to identify platforms. An asterisk marks an inference. If different files want the same path, **Resolve files** lets you pick a version before downloading. Identical copies share one output. The language selector for a shared file follows the base version or prefers English when available.

Dark and Light themes support custom accent colors. On Linux, **System** follows KDE colors and the desktop font, including a selected desktop color scheme, and applies changes live.

## Trust and privacy

Use only content and depot keys you are authorized to use. Quay does not supply keys, manifests or games. It parses Lua declarations as text and never executes them. File checks compare against the supplied manifest. Use a trusted source.

- The local queue stores paths, file indices, fingerprints and transfer settings. Keys stay in the source files. History, preferences and artwork caches stay on your machine.
- Automatic server discovery contacts Steam. The default chunk transport is HTTP. Enable **Use HTTPS** for transport protection. HTTP exposes request paths and chunk IDs. A custom host replaces server discovery.
- Artwork requests send the app ID to Steam's CDN. Disable them in Appearance. **Look up platforms** optionally sends the app ID to api.steamcmd.net and caches the result.
- Quay checks GitHub Releases on launch at most once per day after a successful check. Disable checks or run one manually in **Updates**. Installing a verified update requires your confirmation.

## Development

See the [build and test guide](CONTRIBUTING.md), [update and signing guide](docs/updates.md), and [security reporting instructions](SECURITY.md). Please keep private archives, keys and personal paths out of issues.

[MIT](LICENSE) · [Third-party notices](THIRD_PARTY.md) · Independent project, unaffiliated with Valve.

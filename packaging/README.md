# Installers

`node packaging/build.ts` builds the installers for the system it runs on and
writes them with their SHA-256 sums to `packaging/out/`. It needs Rust 1.97,
Node 22.18 or newer and, on Linux, `libwebkit2gtk-4.1-dev
libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev rpm patchelf file`.

| System | Files |
|---|---|
| Windows 10, 11 (x64) | `-setup.exe` (NSIS, for one user, no administrator) |
| macOS 11 and later | `.dmg`, one file for Intel and Apple processors |
| Linux (x64, arm64) | `.deb`, `.rpm`, `.AppImage` |

`.github/workflows/desktop.yml` makes them on GitHub. Push any commit to the
branch `installers` for Windows and Linux, or to `installers-all` for macOS as
well. They are then under Actions, on the page of that run, below "Artifacts",
each with a note on what the system says about unsigned software. A tag such as
`v0.2.0` also makes a draft release that you publish by hand; that is refused
while a part of the app does not reach the network. A Mac or Windows installer can only be made on that system.

## What you have to do once

Everything works without these steps, but Windows and macOS then warn people
about an unknown publisher, and the app does not look for updates. Add the
values on GitHub under Settings, Secrets and variables, Actions. Never put
them into a file here.

**Updates.** On your own computer:

    cd apps/desktop && npx tauri signer generate -w ~/bhram-update.key

Keep that file and its password safe and offline: whoever has them can send an
update to everybody, and without them you can never update installed copies.

| Kind | Name | Value |
|---|---|---|
| secret | `TAURI_SIGNING_PRIVATE_KEY` | contents of `~/bhram-update.key` |
| secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |
| variable | `BHRAM_UPDATE_PUBKEY` | contents of `~/bhram-update.key.pub` |
| variable | `BHRAM_UPDATE_URL` | `https://github.com/<you>/<repository>/releases/latest/download/latest.json` |

**macOS** (needs an Apple Developer membership): `APPLE_CERTIFICATE` (a
"Developer ID Application" certificate exported as .p12, base64),
`APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`,
`APPLE_PASSWORD` (an app-specific password), `APPLE_TEAM_ID`.

**Windows** (needs a code signing certificate): `WINDOWS_CERTIFICATE` (.pfx,
base64), `WINDOWS_CERTIFICATE_PASSWORD`. Many certificate sellers now keep the
key in their own service or on a USB token; then the signing step in the
workflow has to call their tool instead.

If only some values of a group are present the build stops and names the
missing ones.

## What a stolen key or account can do

| Stolen | Today | What stands in the way |
|---|---|---|
| GitHub account or a token that may push | change the code; start a build with any code; push a branch `pc/**`, which **runs any program on the owner's own computer**; push a version tag, which signs whatever is in it with the update, Apple and Windows keys once they are there; publish the draft | the release is a draft, but the same account can publish it. Nothing else |
| Update key (`TAURI_SIGNING_PRIVATE_KEY`) alone | nothing by itself; together with the account, a wallet that steals reaches everybody who presses Update | the app never updates by itself |
| Account without the update key | installed copies refuse a new program; they accept an **older signed one under a new number**, because the number in `latest.json` is not signed. New visitors get whatever the page offers | nothing for new visitors: `SHA256SUMS.txt` comes from the same account |
| The place Tauri's bundler gets its tools from (`linuxdeploy` and `AppRun` on GitHub, the WebView2 starter from Microsoft) | code in the AppImage and in the Windows installer, which the owner's key then signs. They cannot read that key: it is used after they are done | nothing: Tauri fetches them at build time, one from a page named "continuous" that changes, and we found no checksum |
| Apple or Windows certificate | programs under the owner's name until it is revoked | revoke it at the seller |
| A GitHub action | the four actions used are official and named by hash; a changed tag has no effect | `supply.test.ts` |
| A Rust or npm package | code in the app itself, and code that runs while building. It cannot read the signing keys, which appear only after compiling | lock files with checksums, `cargo audit`, `supply.test.ts` |

`supply.test.ts` keeps the rest closed: read-only workflows, keys only for version tags and only in one step, exact compiler versions.

## Building the same program twice

Fixed: Rust 1.97.0 and Node 22.24.0 (the workflow), every package by checksum (`Cargo.lock`, `package-lock.json`, `--locked`), the compilers ask the network for nothing but those. Whoever wants to compare builds the same tag on the same runner image and compares `bhram` and `bhram-desktop` before bundling.

Not the same yet, so **the build is not reproducible today**: paths of the building computer inside the program (needs `--remap-path-prefix`), times inside `.deb`, `.AppImage`, `.dmg` and the NSIS installer, system libraries of the runner image (`apt-get` takes the newest), and the signatures themselves. Nobody has compared two builds.

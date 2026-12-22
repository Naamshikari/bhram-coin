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

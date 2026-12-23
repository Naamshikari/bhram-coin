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

Beside the installers lie `SHA256SUMS…` and `PROVENANCE…`: the commit, the run,
the tools and the hash of every file. Both are printed in the log as well.

## Signing

GitHub builds and signs nothing. No secret is stored there, so nobody who gets
into a build, a dependency or the account can make an update that installed
copies accept. You sign on a computer of your own.

**Once.** On that computer, from a checkout of this repository:

    npm --prefix apps/desktop ci --ignore-scripts
    node apps/desktop/node_modules/@tauri-apps/cli/tauri.js signer generate -w ~/bhram-update.key

Choose a long password. Copy `bhram-update.key` to two USB sticks and keep them
in two places, then delete it from the disk. Whoever has the key and its password can
send an update to everybody; without them you can never update installed copies.
Never put either on GitHub, in a cloud folder or in a chat.
Then add two **public** values on GitHub under Settings, Secrets and variables,
Actions, Variables:

| Name | Value |
|---|---|
| `BHRAM_UPDATE_PUBKEY` | contents of `bhram-update.key.pub` |
| `BHRAM_UPDATE_URL` | `https://github.com/<you>/<repository>/releases/latest/download/latest.json` |

**For each release.**

1. Push the tag `v1.2.3`. The run makes a draft release.
2. Take the computer's hands off everything else, then:

       gh release download v1.2.3 --dir release-1.2.3
       gh run view --log <number of the run> | grep -A1 "Hash of SHA256SUMS"
       node packaging/sign-release.ts release-1.2.3 1.2.3 https://github.com/<you>/<repository>/releases/download/v1.2.3 /path/to/usb/bhram-update.key

   It compares every file with the sums, shows the hash of the sums for you to compare
   with the log, asks for the password, signs each installer for exactly this version, and
   writes `latest.json` and `SHA256SUMS.txt.minisig`.
3. Pull out the stick. Upload what was added, and publish:

       gh release upload v1.2.3 release-1.2.3/*.sig release-1.2.3/latest.json release-1.2.3/SHA256SUMS.txt.minisig
       gh release edit v1.2.3 --draft=false

**Windows and macOS** warn people about an unknown publisher until you have a
certificate from them. With one, sign the installer or the app on your own computer **before** step 2
(`signtool sign /fd sha256 /tr http://timestamp.digicert.com /td sha256 BHRAM…-setup.exe`; on the Mac
`codesign --deep --options runtime`, then `xcrun notarytool submit` and `xcrun stapler staple`), and write the
new hashes into `SHA256SUMS.txt`: a signature changes the file.

**The official network.** Once its first block exists, put it here as `genesis.bhram` and set the variable
`BHRAM_OFFICIAL_NETWORK` to its hash. The app then says of every other network that it is not the official one.

## What a stolen key or account can do

| Stolen | Today | What stands in the way |
|---|---|---|
| GitHub account, or a token that may push | change the code, build it, publish a release | installed copies refuse both a new program and an older one under a new number: the signature is missing or names another version. New visitors get whatever the page offers; `SHA256SUMS.txt` comes from the same account, its signature does not |
| Update key and its password | nothing by itself; together with the account, a wallet that steals reaches everybody who presses Update | the key lies on two sticks, not on a computer or on GitHub. The app never updates by itself |
| The places Tauri's bundler gets its tools from (`linuxdeploy` and `AppRun` on GitHub, the WebView2 starter from Microsoft) | code in the AppImage and in the Windows installer, which you then sign | nothing: Tauri fetches them at build time, one from a page named "continuous" that changes, and we found no checksum |
| Apple or Windows certificate | programs under your name until it is revoked | revoke it at the seller |
| A GitHub action | the actions used are official and named by hash; a changed tag has no effect | `supply.test.ts` |
| A Rust or npm package | code in the app itself, and code that runs while building | lock files with checksums, `cargo audit`, `supply.test.ts`. No key is near a build |

`supply.test.ts` and `packaging.test.ts` keep the rest closed: read-only workflows, no secret in any of them, exact compiler versions.

## Building the same program twice

Fixed: Rust 1.97.0 and Node 22.24.0 (the workflow), every package by checksum (`Cargo.lock`, `package-lock.json`, `--locked`). Whoever wants to compare builds the same tag on the same runner image and compares `bhram` and `bhram-desktop` before bundling.

Not the same yet, so **the build is not reproducible today**: paths of the building computer inside the program (needs `--remap-path-prefix`), times inside `.deb`, `.AppImage`, `.dmg` and the NSIS installer, and system libraries of the runner image (`apt-get` takes the newest). Nobody has compared two builds.

## Long tests

`bash packaging/heavy-tests.sh` runs them on a computer of your own. GitHub cannot start anything there.

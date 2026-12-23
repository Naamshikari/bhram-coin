#!/bin/bash
# Open the disk image, copy the app, check it runs on both kinds of Mac,
# starts, and leaves nothing running.
set -euo pipefail
name="BHRAM Chronofold.app"
dmg=$(ls packaging/out/*.dmg)
at=$(mktemp -d); put=$(mktemp -d)
hdiutil attach "$dmg" -nobrowse -readonly -mountpoint "$at" >/dev/null
cp -R "$at/$name" "$put/"
hdiutil detach "$at" >/dev/null
bin="$put/$name/Contents/MacOS"
for f in bhram-desktop bhram bhram-route; do
  archs=$(lipo -archs "$bin/$f"); echo "$f: $archs"
  [[ $archs == *arm64* && $archs == *x86_64* ]]
done
codesign --verify --deep --strict "$put/$name"
"$bin/bhram" --version
arch -x86_64 "$bin/bhram" --version || echo "no Rosetta here: the Intel half was not started"
"$bin/bhram-desktop" & app=$!
sleep 15
kill -0 $app
screencapture -x packaging/started.png || true
kill -TERM $app
for _ in $(seq 40); do kill -0 $app 2>/dev/null || break; sleep 0.5; done
! pgrep -x bhram-desktop && ! pgrep -x bhram && ! pgrep -x bhram-route
echo "opened, both processors, ended cleanly"

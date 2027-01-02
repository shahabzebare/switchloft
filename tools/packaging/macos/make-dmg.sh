#!/bin/sh
# Makes the macOS disk image (spec M2-15, R5) with hdiutil, which every Mac
# has: no third-party tool.
#
# Usage: make-dmg.sh <Switchloft.app> <out.dmg>
#
# The image holds the app and a link to /Applications to drag it onto. Its
# format is ULMO (LZMA), the smallest hdiutil writes; macOS 10.15 and later
# open it, and Switchloft needs macOS 12 (plan §0).
#
# LICENSE and NOTICE (R7) are already in the app's Contents/Resources: the
# Xcode project copies them there, before the build seals the bundle.
set -eu
app=$1
out=$2
[ -d "$app" ] || { echo "::error::No app at $app (run flutter build macos --release first)."; exit 1; }

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
# ditto keeps the bundle's symlinks, signatures and extended attributes.
ditto "$app" "$stage/$(basename "$app")"
ln -s /Applications "$stage/Applications"

mkdir -p "$(dirname "$out")"
rm -f "$out"
# hdiutil on hosted runners sometimes fails with "Resource busy"; a retry
# after a pause gets through.
tries=1
until hdiutil create -volname Switchloft -srcfolder "$stage" -fs HFS+ -format ULMO -ov "$out"; do
  if [ "$tries" -ge 3 ]; then
    echo "::error::hdiutil create failed $tries times."
    exit 1
  fi
  tries=$((tries + 1))
  sleep 15
done

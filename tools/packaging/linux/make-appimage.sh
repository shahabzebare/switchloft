#!/bin/sh
# Builds Switchloft-<version>-x86_64.AppImage from the Flutter release bundle
# (spec M2-15, R6 and R7), with appimagetool.
#
# Usage: make-appimage.sh <bundle> <version> <appimagetool> <runtime> <out folder>
#   bundle        app/build/linux/x64/release/bundle
#   appimagetool  the appimagetool AppImage release.yml downloads and checks
#   runtime       the AppImage runtime it puts in front of the image, also
#                 downloaded and checked, so appimagetool fetches nothing
#
# The AppDir:
#   AppRun                      tools/packaging/linux/AppRun: starts switchloft
#   switchloft, lib/, data/     the bundle, as flutter build leaves it
#   app.switchloft.Switchloft.desktop, app.switchloft.Switchloft.png, .DirIcon
#   LICENSE, NOTICE             (R7)
#
# Runs on Linux x86_64; appimagetool runs without FUSE (it extracts itself).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)

bundle=$1
version=$2
appimagetool=$3
runtime=$4
out=$5
[ -x "$bundle/switchloft" ] || { echo "::error::No Flutter bundle at $bundle (run flutter build linux --release first)."; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
appdir=$work/Switchloft.AppDir

mkdir -p "$appdir"
cp -a "$bundle/." "$appdir/"
install -m755 "$here/AppRun" "$appdir/AppRun"
install -m644 "$here/app.switchloft.Switchloft.desktop" "$appdir/app.switchloft.Switchloft.desktop"
install -m644 "$root/brand/icon/png/switchloft-256.png" "$appdir/app.switchloft.Switchloft.png"
ln -s app.switchloft.Switchloft.png "$appdir/.DirIcon"
install -m644 "$root/LICENSE" "$appdir/LICENSE"
install -m644 "$root/NOTICE" "$appdir/NOTICE"

mkdir -p "$out"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 "$appimagetool" --runtime-file "$runtime" \
  "$appdir" "$out/Switchloft-$version-x86_64.AppImage"

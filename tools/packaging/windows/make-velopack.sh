#!/bin/sh
# Packs the Windows release with Velopack's vpk (spec M2-15, R4): the
# Setup.exe, the full package, a delta package when there is an earlier
# release, and the release feed files, all under Velopack's default names.
#
# Usage: make-velopack.sh <Release folder> <version> <repo URL> <out folder>
#   Release folder  app/build/windows/x64/runner/Release, with LICENSE and
#                   NOTICE already in it: it becomes the install folder (R7)
#   version         the release version (1.2.3, 1.2.3-rc.1)
#   repo URL        https://github.com/<owner>/<repo>, whose newest published
#                   release the delta package is made against
#
# Pack id Switchloft, channel `release`, runtime win-x64 (without it vpk
# labels the package x86; Switchloft is x64, plan §10). `vpk download
# github` first fetches the newest published release's full package and
# feed, so `vpk pack` can make the delta against it and carry the feed
# forward; with no published release there is no delta. Only the files this
# pack writes go to <out>: the earlier release's full package stays with
# that release.
#
# Runs in Git Bash on Windows, with vpk on PATH.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)

packdir=$1
version=$2
repo=$3
out=$4
[ -f "$packdir/switchloft.exe" ] || { echo "::error::No switchloft.exe in $packdir (run flutter build windows --release first)."; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
releases=$work/releases
mkdir -p "$releases"

vpk download github --repoUrl "$repo" --channel release --outputDir "$releases"
echo "From the newest published release:"
ls -l "$releases"

# Everything vpk pack writes from here on is newer than the marker.
touch "$work/marker"
sleep 1
vpk pack --packId Switchloft --packVersion "$version" --packDir "$packdir" \
  --mainExe switchloft.exe --channel release --runtime win-x64 --outputDir "$releases" \
  --packTitle Switchloft --packAuthors "The Switchloft Authors" \
  --icon "$root/app/windows/runner/resources/app_icon.ico"

mkdir -p "$out"
find "$releases" -maxdepth 1 -type f -newer "$work/marker" -exec cp {} "$out/" \;
echo "This release's Velopack files:"
ls -l "$out"

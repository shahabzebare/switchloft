#!/bin/sh
# Builds switchloft_<version>_amd64.deb from the Flutter release bundle
# (spec M2-15, R6 and R7), with dpkg-deb from a staged tree.
#
# Usage: make-deb.sh <bundle> <version> <deb version> <out folder>
#   bundle       app/build/linux/x64/release/bundle
#   version      the release version, for the file name (1.2.3-rc.1)
#   deb version  the same in Debian's spelling, for the control file
#                (1.2.3~rc.1; release-version.sh prints both)
#
# The package:
#   /usr/lib/switchloft/        the bundle: switchloft, lib/ and data/
#   /usr/bin/switchloft         a link to it (the bundle finds lib/ and data/
#                               next to the real file)
#   /usr/share/applications/app.switchloft.Switchloft.desktop
#   /usr/share/icons/hicolor/<n>x<n>/apps/app.switchloft.Switchloft.png
#   /usr/share/doc/switchloft/LICENSE and NOTICE (R7)
#
# Depends is what dpkg-shlibdeps finds the bundle's programs and libraries
# linked against (GTK 3, GLib and the rest the Flutter engine needs), so a
# plugin that links a new system library adds it by itself. The keychain
# talks to the Secret Service over D-Bus from Rust (keyring over zbus), which
# links no library, so the package recommends a Secret Service, GNOME
# Keyring; without one Switchloft falls back to its encrypted file (plan
# §4.8).
#
# Runs on Debian or Ubuntu; needs dpkg-deb, dpkg-shlibdeps (dpkg-dev) and
# GNU coreutils.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)

bundle=$1
version=$2
deb_version=$3
out=$4
[ -x "$bundle/switchloft" ] || { echo "::error::No Flutter bundle at $bundle (run flutter build linux --release first)."; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
pkg=$work/pkg

mkdir -p "$pkg/usr/lib/switchloft" "$pkg/usr/bin" "$pkg/DEBIAN"
cp -a "$bundle/." "$pkg/usr/lib/switchloft/"
ln -s ../lib/switchloft/switchloft "$pkg/usr/bin/switchloft"
install -Dm644 "$here/app.switchloft.Switchloft.desktop" "$pkg/usr/share/applications/app.switchloft.Switchloft.desktop"
for size in 16 24 32 48 64 128 256 512; do
  install -Dm644 "$root/brand/icon/png/switchloft-$size.png" \
    "$pkg/usr/share/icons/hicolor/${size}x$size/apps/app.switchloft.Switchloft.png"
done
install -Dm644 "$root/LICENSE" "$pkg/usr/share/doc/switchloft/LICENSE"
install -Dm644 "$root/NOTICE" "$pkg/usr/share/doc/switchloft/NOTICE"
# Folders 755, files 644, programs and libraries keep their x bit.
chmod -R u=rwX,go=rX "$pkg"

# dpkg-shlibdeps wants to run in a source tree, so give it a bare one. The
# bundle's own libraries (lib/) are found there and need no package.
mkdir -p "$work/src/debian"
: > "$work/src/debian/control"
elves=$(find "$pkg/usr/lib/switchloft" -type f \( -name switchloft -o -name '*.so' \) | sort)
# shellcheck disable=SC2086 # one argument per file; the paths have no spaces
depends=$(cd "$work/src" && dpkg-shlibdeps -O --ignore-missing-info \
  -l"$pkg/usr/lib/switchloft/lib" $elves | sed -n 's/^shlibs:Depends=//p')
[ -n "$depends" ] || { echo "::error::dpkg-shlibdeps found no dependencies."; exit 1; }

installed_kb=$(du -sk --exclude=DEBIAN "$pkg" | cut -f 1)
cat > "$pkg/DEBIAN/control" <<EOF
Package: switchloft
Version: $deb_version
Architecture: amd64
Maintainer: The Switchloft Authors <https://github.com/shahabzebare/switchloft>
Installed-Size: $installed_kb
Depends: $depends
Recommends: gnome-keyring
Section: net
Priority: optional
Homepage: https://github.com/shahabzebare/switchloft
Description: Desktop client for WAHA
 Switchloft is a fast, open-source desktop client for WAHA, the WhatsApp
 HTTP API. It connects to one or more WAHA servers: one inbox across every
 session and server, session management and an ops console.
 .
 Switchloft is an independent open-source project. It is not affiliated
 with, endorsed by or sponsored by WhatsApp, Meta or devlike.pro.
EOF

mkdir -p "$out"
# xz, which every dpkg reads (Ubuntu's default, zstd, needs dpkg 1.21.18+ on
# Debian).
dpkg-deb -Zxz --root-owner-group --build "$pkg" "$out/switchloft_${version}_amd64.deb"

#!/bin/sh
# Packages target/Nagi.app (see bundle.sh) into dist/:
#   Nagi-<version>-arm64-app.zip   the app
#   Nagi-<version>-arm64.dmg.zip   a disk image with the app, zipped
#   checksum.txt                   SHA-256 of both
set -eu
cd "$(dirname "$0")/.."

app=target/Nagi.app
[ -d "$app" ] || { echo "Run scripts/bundle.sh first" >&2; exit 1; }
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name="Nagi-$version-arm64"

rm -rf dist
mkdir dist

# ditto keeps the bundle's metadata and symlinks, which zip(1) does not.
ditto -c -k --keepParent "$app" "dist/$name-app.zip"

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname "Nagi" -srcfolder "$stage" -ov -format UDZO "dist/$name.dmg"
ditto -c -k "dist/$name.dmg" "dist/$name.dmg.zip"
rm "dist/$name.dmg"

(cd dist && shasum -a 256 "$name-app.zip" "$name.dmg.zip" >checksum.txt)
echo "Packaged:"
cat dist/checksum.txt

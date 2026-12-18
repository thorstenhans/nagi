#!/bin/sh
# Builds target/Nagi.app. With --install, also copies it to /Applications
# (or to $APPLICATIONS).
set -eu
cd "$(dirname "$0")/.."

cargo build --release

app=target/Nagi.app
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/nagi "$app/Contents/MacOS/nagi"
sed "s/@VERSION@/$version/g" assets/Info.plist >"$app/Contents/Info.plist"
cp assets/icon/Nagi.icns LICENSE NOTICES.md assets/fonts/OFL.txt "$app/Contents/Resources/"
# The release workflow generates this one (cargo about generate about.hbs).
[ ! -f THIRD-PARTY-LICENSES.md ] || cp THIRD-PARTY-LICENSES.md "$app/Contents/Resources/"
# Ad-hoc signed: not a Developer ID signature, so downloaded copies need
# "Open Anyway" the first time (see README).
codesign --force --sign - "$app"
echo "Built $app"

if [ "${1:-}" = "--install" ]; then
    destination="${APPLICATIONS:-/Applications}"
    rm -rf "$destination/Nagi.app"
    cp -R "$app" "$destination/"
    echo "Installed $destination/Nagi.app"
fi

#!/bin/sh
# Makes dist/µBattery.app, to open or to drag into Applications. The icon needs Xcode 26 or later.
set -eu
cd "$(dirname "$0")"

# The same minimum as Info.plist: without it the linker targets macOS 11 and the app starts slower.
export MACOSX_DEPLOYMENT_TARGET=15.0
# The paths of the sources end up in the app: this keeps the name of whoever builds it out of them.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
cargo build --release --locked

app="dist/µBattery.app"
info="$app/Contents/Info.plist"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/ubattery "$app/Contents/MacOS/"
cp bundle/Info.plist "$info"
version=$(cargo pkgid | sed 's/.*[#@]//')
plutil -insert CFBundleShortVersionString -string "$version" "$info"
plutil -insert CFBundleVersion -string "$version" "$info"
for file in locales/*.yml; do
    plutil -insert CFBundleLocalizations -string "$(basename "$file" .yml)" -append "$info"
done
bundle/licenses.sh > "$app/Contents/Resources/Licenses.txt"
xcrun actool bundle/AppIcon.icon --compile "$app/Contents/Resources" --app-icon AppIcon \
    --platform macosx --minimum-deployment-target "$MACOSX_DEPLOYMENT_TARGET" --errors --warnings \
    --output-partial-info-plist target/icon.plist --output-format human-readable-text
# If the icon has another name, actool makes nothing and does not complain.
test -s "$app/Contents/Resources/Assets.car"
# Always last: after any later change macOS calls the app damaged.
codesign --force --sign - "$app"
echo "Ready: $PWD/$app"

#!/bin/bash
# Builds an installer package (.pkg) that installs Peeping.app into /Applications.
# Usage: packaging/macos/build-pkg.sh <rust-target> <label>
#   e.g. packaging/macos/build-pkg.sh x86_64-apple-darwin Intel
# ffmpeg is NOT bundled; users install it with `brew install ffmpeg`.
set -euo pipefail
TARGET=$1
LABEL=$2
VERSION=$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')

rustup target add "$TARGET"
cargo build --release --target "$TARGET"

ROOT=dist/pkgroot
APP="$ROOT/Applications/Peeping.app"
rm -rf "$ROOT" dist/peeping.iconset
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" dist/peeping.iconset
cp "target/$TARGET/release/peeping" "$APP/Contents/MacOS/Peeping"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

# App icon: every size Apple expects, scaled from the 1024 px PNG.
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/peeping-1024.png --out "dist/peeping.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" assets/peeping-1024.png --out "dist/peeping.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns dist/peeping.iconset -o "$APP/Contents/Resources/Peeping.icns"

pkgbuild --root "$ROOT" --identifier com.illustricious.peeping --version "$VERSION" \
  --install-location / "dist/Peeping-$VERSION-macOS-$LABEL.pkg"
ls -l dist/*.pkg

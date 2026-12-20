#!/bin/bash
# Package only the desktop executable and fixed resources. Never copy the project tree.
set -euo pipefail
cd "$(dirname "$0")/../.."
pkg="$PWD/packaging/macos"
export MACOSX_DEPLOYMENT_TARGET=13.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
if [[ "$(uname -ms)" != "Darwin arm64" ]]; then
    echo 'Build on an Apple Silicon Mac.' >&2
    exit 1
fi
install_app=false
if [[ "${1:-}" == "--install" ]]; then
    install_app=true
    shift
fi
if [[ $# -gt 1 || "${1:-}" == --* ]]; then
    echo 'Usage: build.sh [--install] [output-directory]' >&2
    exit 2
fi
out="${1:-$CARGO_TARGET_DIR/package}"
mkdir -p "$out"
stage=$(mktemp -d "$out/.wx2gpt.XXXXXX")
trap 'rm -rf "$stage"' EXIT
version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$pkg/Info.plist")
grep -qFx "version = \"$version\"" Cargo.toml
export CARGO_PROFILE_RELEASE_STRIP=symbols
# Keep developer paths out of panic locations and dependencies, including registry paths.
printf -v CARGO_ENCODED_RUSTFLAGS '%s\037%s\037%s' \
    "--remap-path-prefix=$HOME=/home" \
    "--remap-path-prefix=$CARGO_TARGET_DIR=/build" \
    "--remap-path-prefix=$PWD=/source"
export CARGO_ENCODED_RUSTFLAGS
cargo build --release --locked --bin wx2gpt
app="$stage/volume/wx2gpt.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$CARGO_TARGET_DIR/release/wx2gpt" "$app/Contents/MacOS/wx2gpt"
install -m 644 "$pkg/Info.plist" "$app/Contents/Info.plist"
install -m 644 "$pkg/wx2gpt.icns" "$app/Contents/Resources/wx2gpt.icns"
plutil -lint "$app/Contents/Info.plist"
if LC_ALL=C grep -aFq "$HOME/" "$app/Contents/MacOS/wx2gpt"; then
    echo 'Build path found in executable.' >&2
    exit 1
fi
if [[ -n "${DEVELOPER_ID_APPLICATION:-}" ]]; then
    codesign --force --options runtime --timestamp --sign "$DEVELOPER_ID_APPLICATION" "$app"
    suffix=unnotarized
else
    codesign --force --options runtime --timestamp=none --sign - "$app"
    suffix=local
    echo 'Local test build only. No Developer ID signing or notarization.' >&2
fi
codesign --verify --deep --strict --verbose=2 "$app"
install -m 644 "$pkg/Quick Start.html" "$stage/volume/Quick Start.html"
ln -s /Applications "$stage/volume/Applications"
name="wx2gpt-$version-macos-arm64-$suffix.dmg"
hdiutil create -quiet -fs HFS+ -format UDZO -volname "wx2gpt $version" \
    -srcfolder "$stage/volume" "$stage/$name"
hdiutil verify -quiet "$stage/$name"
mv "$stage/$name" "$out/$name"
(cd "$out" && shasum -a 256 "$name" > "$name.sha256")
echo "$out/$name"

if "$install_app"; then
    "$pkg/install-local.sh" "$app"
fi

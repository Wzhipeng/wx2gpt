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
package=true
if [[ "${1:-}" == "--install-only" ]]; then
    install_app=true
    package=false
    shift
elif [[ "${1:-}" == "--install" ]]; then
    install_app=true
    shift
fi
if [[ $# -gt 1 || "${1:-}" == --* ]]; then
    echo 'Usage: build.sh [--install | --install-only] [output-directory]' >&2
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
echo 'Building wx2gpt. The first build can take several minutes.'
if ! cargo build --quiet --release --locked --target aarch64-apple-darwin --bin wx2gpt; then
    echo 'Build failed. Check the Rust version, available disk space and network, then retry. No installation was changed.' >&2
    exit 1
fi
# The official OpenAI connection helper for Dot, verified by hash.
mkdir "$stage/tunnel-client"
if ! "$pkg/tunnel-client.sh" "$stage/tunnel-client"; then
    echo 'The Dot connection helper could not be prepared. No installation was changed.' >&2
    exit 1
fi
app="$stage/volume/wx2gpt.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers" "$app/Contents/Resources/tunnel-client"
install -m 755 "$CARGO_TARGET_DIR/aarch64-apple-darwin/release/wx2gpt" "$app/Contents/MacOS/wx2gpt"
install -m 755 "$stage/tunnel-client/tunnel-client" "$app/Contents/Helpers/tunnel-client"
install -m 644 "$stage/tunnel-client/licenses/"* "$app/Contents/Resources/tunnel-client/"
install -m 644 "$pkg/Info.plist" "$app/Contents/Info.plist"
install -m 644 "$pkg/wx2gpt.icns" "$app/Contents/Resources/wx2gpt.icns"
if LC_ALL=C grep -aFq "$HOME/" "$app/Contents/MacOS/wx2gpt"; then
    echo 'Build path found in executable.' >&2
    exit 1
fi
if [[ -n "${DEVELOPER_ID_APPLICATION:-}" ]]; then
    sign=(--sign "$DEVELOPER_ID_APPLICATION" --timestamp)
    suffix=unnotarized
    if [[ -n "${WX2GPT_RELEASE_KIT:-}" ]]; then
        "$pkg/updater.sh" "$app" "$WX2GPT_RELEASE_KIT"
    fi
else
    sign=(--sign - --timestamp=none)
    suffix=local
    echo 'Built locally for this Mac. No Developer ID signing or notarization.' >&2
fi
# Sign the helper first, record its final hash for the app to check at run
# time, then seal the app. Nothing in the bundle changes after this.
helper="$app/Contents/Helpers/tunnel-client"
codesign --force --options runtime "${sign[@]}" --identifier org.wx2gpt.desktop.tunnel-client "$helper"
helper_sha=$(shasum -a 256 "$helper" | cut -d ' ' -f 1)
/usr/libexec/PlistBuddy -c "Add :WX2GPTTunnelClientSHA256 string $helper_sha" "$app/Contents/Info.plist"
plutil -convert xml1 "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
codesign --force --options runtime "${sign[@]}" --identifier org.wx2gpt.desktop "$app"
codesign --verify --deep --strict --verbose=2 "$app"
if ! "$package"; then
    "$pkg/install-local.sh" "$app"
    exit 0
fi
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

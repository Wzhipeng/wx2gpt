#!/bin/bash
# Creates a notarized disk image and a signed Sparkle feed. Never uploads to GitHub.
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
: "${DEVELOPER_ID_APPLICATION:?Developer ID Application required}"
: "${NOTARY_PROFILE:?A notarytool Keychain profile is required}"
[[ "$DEVELOPER_ID_APPLICATION" == "Developer ID Application: "* ]] ||
    { echo 'Expected the full Developer ID Application identity.' >&2; exit 1; }
security find-identity -v -p codesigning | grep -F "\"$DEVELOPER_ID_APPLICATION\"" >/dev/null ||
    { echo 'Code signing identity unavailable.' >&2; exit 1; }

version=$(plutil -extract CFBundleShortVersionString raw packaging/macos/Info.plist)
out="${CARGO_TARGET_DIR:-$PWD/target}/releases"
dest="$out/v$version"
mkdir -p "$out"
[[ ! -e "$dest" ]] || { echo 'Release directory exists.' >&2; exit 1; }
work=$(mktemp -d "$out/.release.XXXXXX")
trap 'rm -rf "$work"' EXIT
export WX2GPT_RELEASE_KIT="$work/kit"
./packaging/macos/build.sh "$work/build"

name="wx2gpt-$version-macos-arm64"
mkdir "$work/release"
image="$work/release/$name.dmg"
mv "$work/build/$name-unnotarized.dmg" "$image"
codesign --timestamp --sign "$DEVELOPER_ID_APPLICATION" "$image"
xcrun notarytool submit "$image" --keychain-profile "$NOTARY_PROFILE" --wait --output-format json > "$work/result.json"
[[ $(plutil -extract status raw "$work/result.json") == Accepted ]] ||
    { echo 'Notarization was not accepted.' >&2; exit 1; }
xcrun stapler staple "$image"
xcrun stapler validate "$image"
spctl --assess --type open --context context:primary-signature --verbose "$image"
hdiutil verify -quiet "$image"
"$work/kit/bin/generate_appcast" --account org.wx2gpt.desktop --maximum-deltas 0 \
    --download-url-prefix "https://github.com/Wzhipeng/wx2gpt/releases/download/v$version/" "$work/release"
grep -Fq "sparkle:edSignature=" "$work/release/appcast.xml"
grep -Fq "org.wx2gpt.desktop" "$work/release/appcast.xml"
(cd "$work/release" && shasum -a 256 "$name.dmg" > "$name.dmg.sha256")
mv "$work/release" "$dest"
echo "Ready for final testing: $dest"

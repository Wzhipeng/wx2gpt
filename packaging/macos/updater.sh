#!/bin/bash
# Release builds only. The app loads the sealed framework with NSBundle.
set -euo pipefail
umask 077
app=${1:?Missing application}
kit=${2:?Missing scratch folder}
identity=${DEVELOPER_ID_APPLICATION:?Provide a Developer ID Application identity}
url=https://github.com/sparkle-project/Sparkle/releases/download/2.11.0/Sparkle-2.11.0.tar.xz
expected=34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e
mkdir "$kit"
if [[ -n "${SPARKLE_ARCHIVE:-}" ]]; then
    cp "$SPARKLE_ARCHIVE" "$kit/archive"
else
    curl --fail --location --proto '=https' --max-time 120 -o "$kit/archive" "$url"
fi
actual=$(shasum -a 256 "$kit/archive" | cut -d ' ' -f 1)
[[ "$expected" == "$actual" ]] || { echo 'Invalid Sparkle archive.' >&2; exit 1; }
tar -xf "$kit/archive" -C "$kit" Sparkle.framework LICENSE bin
key=$("$kit/bin/generate_keys" --account org.wx2gpt.desktop -p)
[[ "$key" =~ ^[a-zA-Z0-9+/]{43}=$ ]] || { echo 'Missing Sparkle public key.' >&2; exit 1; }

framework="$app/Contents/Frameworks/Sparkle.framework"
mkdir -p "$app/Contents/Frameworks"
ditto "$kit/Sparkle.framework" "$framework"
install -m 644 "$kit/LICENSE" "$app/Contents/Resources/Sparkle-LICENSE"
for item in XPCServices/Downloader.xpc XPCServices/Installer.xpc Autoupdate Updater.app; do
    codesign --force --sign "$identity" --timestamp --options runtime "$framework/Versions/B/$item"
done
codesign --force --sign "$identity" --timestamp --options runtime "$framework"
codesign --verify --strict --deep "$framework"

plist="$app/Contents/Info.plist"
plutil -insert SUPublicEDKey -string "$key" "$plist"
plutil -insert SUFeedURL -string "https://github.com/Wzhipeng/wx2gpt/releases/latest/download/appcast.xml" "$plist"
for option in SUVerifyUpdateBeforeExtraction SURequireSignedFeed SURequireFeedBundleIdentifier; do
    plutil -insert "$option" -bool YES "$plist"
done
for option in SUAllowsPackageUpdates SUAllowsKeyRotationBeforeExtraction SUAllowsAutomaticUpdates; do
    plutil -insert "$option" -bool NO "$plist"
done

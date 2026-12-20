#!/bin/bash
# Run from build.sh with its verified, disposable app bundle. The build trap
# removes the previous bundle after a successful swap, never the user profile.
set -euo pipefail
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
source_app=${1:?Missing staged application}
target=/Applications/wx2gpt.app
bundle=org.wx2gpt.desktop

fail() { echo "wx2gpt: $*" >&2; exit 1; }

validate_app() {
    local app="$1"
    [[ -d "$app" && ! -L "$app" ]] || fail "Invalid app directory: $app"
    [[ "$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")" == "$bundle" ]] \
        || fail "Unexpected application at $app"
    codesign --verify --deep --strict "$app"
}

[[ "$source_app" == */.wx2gpt.*/volume/wx2gpt.app ]] || fail 'Use build.sh --install.'
validate_app "$source_app"
[[ -w /Applications ]] || fail 'Applications is not writable. Use Finder to replace the app.'
if pgrep -x wx2gpt >/dev/null; then
    fail 'Quit wx2gpt before installing an update.'
fi
# Do not install a second copy when another real installation is indexed.
while IFS= read -r -d '' path; do
    [[ ! -d "$path" || "$path" -ef "$target" || "$path" -ef "$source_app" ]] && continue
    fail "Close or eject other copies and move any old installation to Applications: $path"
done < <(mdfind -0 "kMDItemCFBundleIdentifier == '$bundle'")

mode=create
if [[ -e "$target" || -L "$target" ]]; then
    validate_app "$target"
    old=$(plutil -extract CFBundleVersion raw "$target/Contents/Info.plist")
    new=$(plutil -extract CFBundleVersion raw "$source_app/Contents/Info.plist")
    [[ "$old" =~ ^[0-9]+$ && "$new" =~ ^[0-9]+$ && "$new" -ge "$old" ]] \
        || fail 'Refusing a downgrade or an unknown build number.'
    mode=replace
fi

# Use one atomic rename. Cross-volume or unsupported swaps fail without
# creating a numbered copy or removing the installed app.
xcrun swift - "$source_app" "$target" "$mode" <<'SWIFT'
import Darwin
let args = CommandLine.arguments
let flags = args[3] == "replace" ? RENAME_SWAP : RENAME_EXCL
if renamex_np(args[1], args[2], UInt32(flags)) != 0 {
    perror("wx2gpt install")
    exit(1)
}
SWIFT
echo "Installed $target"

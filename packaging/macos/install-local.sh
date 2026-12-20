#!/bin/bash
# Run from build.sh with a verified, disposable bundle. Leave the user profile alone.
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

# Copy into a private folder on the destination volume so an external
# checkout can still be installed using a single atomic rename.
incoming=$(mktemp -d "/Applications/.wx2gpt.XXXXXX")
trap 'rm -rf "$incoming"' EXIT
ditto "$source_app" "$incoming/wx2gpt.app"
source_app="$incoming/wx2gpt.app"
validate_app "$source_app"
# macOS mv has no atomic exchange option. Reuse the build toolchain and
# keep this small helper private to one installation.
xcrun clang -x c -o "$incoming/place" - <<'C'
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    if (argc != 4) return 2;
    unsigned int flags = strcmp(argv[3], "replace") == 0 ? RENAME_SWAP : RENAME_EXCL;
    if (renamex_np(argv[1], argv[2], flags) == 0) return 0;
    perror("wx2gpt install");
    return 1;
}
C
place_bundle() {
    "$incoming/place" "$source_app" "$target" "$1"
}

if pgrep -x wx2gpt >/dev/null; then
    fail 'Quit wx2gpt and try again.'
fi

# Keep the previous version until verification and any rollback have finished.
place_bundle "$mode"
if ! codesign --verify --deep --strict "$target"; then
    if [[ "$mode" == replace ]]; then
        place_bundle replace || {
            trap - EXIT
            fail "Verification and rollback failed. Previous version retained at $source_app"
        }
        fail 'Verification failed. The previous version was restored.'
    fi
    mv "$target" "$source_app"
    fail 'Verification failed. The new app was removed.'
fi
echo "Installed $target"

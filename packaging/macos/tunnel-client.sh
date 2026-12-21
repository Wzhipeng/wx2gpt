#!/bin/bash
# Fetch the official OpenAI tunnel-client for Apple Silicon, verify it and
# extract only fixed entries into an empty output folder:
#   tunnel-client          the helper, unchanged from the release
#   licenses/              LICENSE, NOTICE, third-party licenses and SPDX
# The archive is cached in $CARGO_TARGET_DIR. For offline builds, set
# WX2GPT_TUNNEL_CLIENT_ARCHIVE to a local copy; it must match the same hash.
set -euo pipefail
export PATH=/usr/bin:/bin:/usr/sbin:/sbin

version=v0.0.23
name="tunnel-client-$version-darwin-arm64"
url="https://github.com/openai/tunnel-client/releases/download/$version/$name.zip"
archive_sha=945de1baef2786169f61ea487e6ba5d97ceaa675fa4d4be6f96908eba70232e7
helper_sha=3f155c955bc34a52bcb4bca567396d82838c69b68ecf6e89c4657008b6900eb7
licenses=(LICENSE NOTICE "$name-licenses.txt" "$name.spdx.json")

out=${1:?Usage: tunnel-client.sh output-directory}
cache_dir="${CARGO_TARGET_DIR:?Set CARGO_TARGET_DIR}/tunnel-client"
cache="$cache_dir/$name.zip"

fail() { echo "tunnel-client: $*" >&2; exit 1; }
sha_of() { shasum -a 256 "$1" | cut -d ' ' -f 1; }

[[ -d "$out" && -z "$(ls -A "$out")" ]] || fail "Output must be an empty folder: $out"
work=$(mktemp -d "$out/.fetch.XXXXXX")
trap 'rm -rf "$work"' EXIT

if [[ -n "${WX2GPT_TUNNEL_CLIENT_ARCHIVE:-}" ]]; then
    [[ -f "$WX2GPT_TUNNEL_CLIENT_ARCHIVE" && ! -L "$WX2GPT_TUNNEL_CLIENT_ARCHIVE" ]] \
        || fail 'WX2GPT_TUNNEL_CLIENT_ARCHIVE is not a regular file.'
    cp "$WX2GPT_TUNNEL_CLIENT_ARCHIVE" "$work/archive.zip"
elif [[ -f "$cache" && ! -L "$cache" ]]; then
    cp "$cache" "$work/archive.zip"
else
    echo "Downloading the official tunnel-client $version."
    curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
        --max-time 300 --output "$work/archive.zip" "$url" \
        || fail 'Download failed. Check the network, or set WX2GPT_TUNNEL_CLIENT_ARCHIVE to a local copy.'
fi
[[ "$(sha_of "$work/archive.zip")" == "$archive_sha" ]] \
    || fail 'The archive does not match the expected SHA-256. Nothing was used.'
if [[ ! -f "$cache" ]]; then
    mkdir -p "$cache_dir"
    cp "$work/archive.zip" "$cache.partial"
    mv "$cache.partial" "$cache"
fi

# Only the named entries, without their folders; nothing else is unpacked.
mkdir "$work/x"
unzip -q -j "$work/archive.zip" tunnel-client "${licenses[@]}" -d "$work/x"
for entry in tunnel-client "${licenses[@]}"; do
    [[ -f "$work/x/$entry" && ! -L "$work/x/$entry" ]] || fail "Missing entry: $entry"
done
[[ "$(sha_of "$work/x/tunnel-client")" == "$helper_sha" ]] \
    || fail 'The helper does not match the expected SHA-256. Nothing was used.'

install -m 755 "$work/x/tunnel-client" "$out/tunnel-client"
mkdir "$out/licenses"
for entry in "${licenses[@]}"; do
    install -m 644 "$work/x/$entry" "$out/licenses/$entry"
done

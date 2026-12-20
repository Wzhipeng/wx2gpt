#!/bin/bash
# Source installation. Never elevate privileges, install toolchains or change Gatekeeper.
set -euo pipefail
cd "$(dirname "$0")"
case "${1:-}" in
    "") mode=install ;;
    --check|--no-open) mode=$1 ;;
    *) echo 'Usage: ./install.sh [--check | --no-open]' >&2; exit 2 ;;
esac
[[ $# -le 1 ]] || { echo 'Usage: ./install.sh [--check | --no-open]' >&2; exit 2; }

fail() { printf 'wx2gpt: %s\n' "$*" >&2; exit 1; }
[[ "$(uname -ms)" == "Darwin arm64" ]] || fail 'Use a native Apple silicon Mac terminal. Intel and Rosetta are unsupported.'
[[ "$(sw_vers -productVersion | cut -d. -f1)" -ge 13 ]] || fail 'macOS 13 or later is required.'
[[ "$EUID" != 0 ]] || fail 'Install as your normal user without sudo.'
[[ -w /Applications ]] || fail 'Applications is not writable. Ask your Mac administrator to install the app.'
xcode-select -p >/dev/null 2>&1 && xcrun --find clang >/dev/null 2>&1 ||
    fail 'Install Apple Command Line Tools with xcode-select --install, then rerun this command.'
if [[ -x "$HOME/.cargo/bin/cargo" ]] && ! command -v cargo >/dev/null; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
toolchain='Install Rust 1.88+ from https://rustup.rs or run rustup update stable. Then reopen Terminal.'
command -v cargo >/dev/null && command -v rustc >/dev/null || fail "$toolchain"
compiler=$(rustc -vV) || fail "$toolchain"
grep -q '^host: aarch64-apple-darwin$' <<<"$compiler" || fail 'Use the native aarch64-apple-darwin Rust toolchain.'
awk -F '[ .]' '/^release:/ {ok = $2 > 1 || ($2 == 1 && $3 >= 88)} END {exit !ok}' <<<"$compiler" || fail "$toolchain"
[[ -x /Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex ]] ||
    fail 'Install or update ChatGPT in /Applications and sign in to Codex. wx2gpt needs its bundled CLI.'
echo 'wx2gpt: system, build tools and ChatGPT found. The app checks your Codex sign-in.'
if pgrep -x wx2gpt >/dev/null; then
    fail 'Quit wx2gpt from the WX menu and stop any CLI gateway before installing.'
fi
[[ "$mode" != --check ]] || exit 0

# Use a predictable local output directory even when Cargo has a global target setting.
unset CARGO_BUILD_TARGET
export CARGO_TARGET_DIR="$PWD/target"
./packaging/macos/build.sh --install-only
if [[ "$mode" == install ]]; then
    /usr/bin/open /Applications/wx2gpt.app ||
        fail 'Installed successfully. Open wx2gpt from Applications and check macOS security settings.'
fi

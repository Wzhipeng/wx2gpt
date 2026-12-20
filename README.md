# wx2gpt

**English** · [简体中文](README.zh-CN.md)

Use WeChat to talk to Codex on your Mac. Start with a private, read-only chat or continue a conversation you select on the Mac. The menu bar app runs without a terminal, OpenClaw, Node.js or a separate server.

## Install

**v0.5.0 · Apple silicon · macOS 13+**. Install ChatGPT in Applications and sign in to Codex. Your ChatGPT build must include its Codex CLI and may require a newer macOS. You also need a WeChat account eligible for ClawBot.

For a source install, get Apple Command Line Tools (`xcode-select --install`) and [Rust 1.88+](https://rustup.rs/). Then run

```sh
git clone https://github.com/Wzhipeng/wx2gpt.git && cd wx2gpt && ./install.sh
```

Already cloned? Run `./install.sh`. It checks prerequisites, builds, verifies and opens `/Applications/wx2gpt.app`. Use `./install.sh --check` for preflight only. To update, quit via **WX → Quit wx2gpt**, eject previous images and run `git pull --ff-only && ./install.sh`. Keep your profile and Keychain.

**Prefer a download?** Use a Developer ID signed and notarized release when available. Drag the app into Applications, replace any old version and eject the image. A `local` DMG is a test build. Keep Gatekeeper enabled.

## Get your first reply

1. Choose **English** at the top right if needed. The interface starts in Simplified Chinese and remembers your choice. Wait for **Codex ready**.
2. Stop other programs using the same bot. Click **Pair WeChat…**, scan with your phone and confirm in WeChat. Enter a verification code only if prompted. Confirm **Pair → Done** on the Mac.
3. Wait for **Online**. In a direct chat with ClawBot, send `/projects`. The reply should list `safe`.
4. Send `/ask safe Reply OK`. Wait for the **final** reply containing `OK`. This checks the model too. Plain text now goes to the read-only chat with no tools.

## Continue a project

Open **Conversations → Add Conversation…**. Search by title or folder, select a local conversation and set an alias such as `web`. Enable **Send filtered text replies to WeChat** if you want answers. Choose **Review → Continue** and wait for reconnection.

**An existing conversation keeps its original tools and write permissions.** Status-only mode still runs tasks. Grant only trusted conversations. No project is shared by default.

| Send in WeChat | What happens |
| --- | --- |
| `/projects` | List authorized aliases and your selection. |
| `/ask web Summarize the last test results` | Ask once without switching. |
| `/use web` | After confirmation, plain text goes to this conversation for 15 minutes. |
| `/status web` | Check if wx2gpt is waiting for a result. |
| `/leave` | Return to safe chat. |

Click a command in the app to copy it. A busy conversation can queue work. Wait for `done`. After a timeout or restart, check Codex before resending. Revoke access from **Conversations**. Already submitted tasks can continue.

## If something goes wrong

| Symptom | Next step |
| --- | --- |
| Install stops | Quit wx2gpt, eject other copies and run `./install.sh --check`. Check disk space and network if the build fails. Use a normal user account without `sudo`. |
| Codex unavailable | Open or update ChatGPT, sign in to Codex, then choose **Quick guide → Check again**. |
| QR expired or network failed | Check the connection, click **New QR code** and scan the latest code. If pairing was revoked, use **Settings → Forget Pairing…** before pairing again. This clears all grants. |
| Waiting for Keychain | macOS may ask again after a local rebuild. Check the request is for wx2gpt. Use only the system dialog. Never send your password in chat. |
| No reply | Check **WX → Start**, network and Mac clock. After **Online**, send a fresh, unquoted `/help`. If that works, test `/ask safe Reply OK` separately. |
| Only status appears | Check the alias with `/projects`. Revoke and grant again with filtered replies enabled. Filters can hide sensitive answers. |

Close the window to keep running. Reopen via **WX**. Under **Settings**, enable both login and automatic connection for hands-free startup. Locking or turning off the display works while your Mac stays awake and online. On AC power, enable **Keep Mac awake** and leave the lid open. All three options start off.

## Scope and privacy

The desktop app accepts only direct text from the paired owner. It stores the bot token in Keychain and settings and delivery state in private files. The queue is in memory. Messages pass through WeChat and your configured Codex service. Avoid sending secrets.

No direct hosted Dot access, remote approvals, automatic screenshots, Slack monitoring or calls. [Manual file sharing](docs/usage/share.md) and the [local Dot bridge](docs/usage/dot.md) are separate CLI workflows.

[Desktop guide](docs/usage/desktop.md) · [Commands](docs/usage/commands.md) · [CLI](docs/usage/cli.md) · [Security](docs/security.md) · [Code map](docs/architecture.md)

## Build

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
./packaging/macos/build.sh
```

## Distribution

The build writes a DMG with an [offline guide](packaging/macos/Quick%20Start.html) and a separate SHA-256 checksum to `target/package`. Follow the [release checklist](docs/usage/distribution.md) before sharing a binary. Each user pairs their own account.

The source is public. No open-source license has been granted. [Report security issues privately](SECURITY.md).

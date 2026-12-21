# wx2gpt

**English** · [简体中文](README.zh-CN.md)

Talk to Codex on your Mac from WeChat. Pick up a project conversation on your phone, check on a task, or switch to another project.

wx2gpt keeps working with the screen locked or off, as long as your Mac stays awake and online. You don’t need OpenClaw or WeChat for Mac.

## Install

**v0.9.5 · Apple silicon · macOS 13+**

1. Install ChatGPT in Applications and sign in to Codex. Use a version that includes the Codex CLI.
2. Check that your WeChat account supports ClawBot.
3. Install Apple Command Line Tools (`xcode-select --install`) and [Rust 1.88+](https://rustup.rs/).

Run this in Terminal. Once wx2gpt opens, you can close Terminal.

```sh
git clone https://github.com/Wzhipeng/wx2gpt.git && cd wx2gpt && ./install.sh
```

## Send your first message

> **This Mac** is preselected. Anyone using your WeChat account can ask Codex to run commands and edit files with your Mac account’s permissions, without further approval. Choose **Read only** for text replies without tools.

1. Choose **English** at the bottom of the sidebar. When you see **Codex ready**, click **Pair WeChat**.
2. Scan the QR code with your own WeChat account and confirm on your phone.
3. Back on your Mac, choose a [default chat permission](docs/usage/desktop.md#routes) and click **Confirm Pairing**.
4. Once you see **Online**, send `Reply with OK` to ClawBot in WeChat.

For replies in English, turn on **Settings → WeChat replies in English**.

## Continue a project conversation

**On your Mac**, open **Conversations**. Choose **Add chat** for one conversation or **Share project** to include current and future chats in a project.

- To see answers on your phone, set **WeChat receives** to **Filtered text**. With **Status only** (the default), tasks still run with the chat’s existing permissions.
- Click **Review**, check the folder and duration, then confirm. Access never expires by default.

**In WeChat**, send `switch` and choose a chat by number. If you choose a project, pick a chat from the next list. Once you see its name, ask a question like “Which tests failed in the last run?”

| Action | Send in WeChat |
| --- | --- |
| Switch chats or projects | `switch` |
| Search by name | `switch to checkout` |
| See where your next message will go | `status` |
| Check progress | `tasks` |
| Start a read-only chat in the open project | `new` |
| Return to the default chat | `exit` |

## Common questions

- **What can the bot see?** Only the direct text messages you send it. It has no access to your other WeChat conversations.
- **Can I close the window?** Yes. wx2gpt stays in the menu bar. Press ⌘Q to quit.
- **No reply?** Check that wx2gpt is **Online** and no other app is using the same bot. Send `menu` as a new, unquoted message.
- **How do I update?** Quit wx2gpt, then run `git pull --ff-only && ./install.sh` in the project folder. Run `./install.sh --check` to check prerequisites.

[Desktop guide](docs/usage/desktop.md) · [WeChat commands](docs/usage/commands.md) · [Script notifications](docs/usage/notifications.md) · [Dot (experimental, requires cloud setup)](docs/usage/dot.md) · [Security](docs/security.md)

## Build

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
./packaging/macos/build.sh
```

[CLI](docs/usage/cli.md) · [File sharing](docs/usage/share.md) · [Architecture](docs/architecture.md) · [Release checklist](docs/usage/distribution.md) · [Report a security issue](SECURITY.md)

The source is public. No open-source license has been granted.

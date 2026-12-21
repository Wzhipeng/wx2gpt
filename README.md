# wx2gpt

**English** · [简体中文](README.zh-CN.md)

**Put your Mac to work from WeChat.**

> “Rerun the failed tests. If any still fail, find out why.”

Pick up a shared Codex conversation on your phone. Your Mac runs the task and reports back in WeChat. No remote desktop or ChatGPT mobile app needed.

- **[Codex](#continue-a-project-conversation)** · Switch projects, check progress, and queue the next step while a task runs.
- **[Dot](docs/usage/dot.md)** · Ask questions in WeChat and optionally keep excerpts of today’s replies for follow-ups. This experimental feature requires cloud setup.
- **[Custom alerts](#send-mac-alerts-to-wechat)** · Get a WeChat message when a build fails, a backup stalls, or a service recovers.
- **[Media](docs/usage/share.md)** · Use the Mac CLI to send selected images, audio, or video after you confirm on your phone.

## Install

**v0.9.6 · Apple silicon · macOS 13+**

1. Install ChatGPT in Applications and sign in to Codex. Use a version that includes the Codex CLI.
2. Make sure your WeChat account supports **ClawBot**. The Mac app provides the pairing QR code.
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

### Get changes and files back

On your Mac, click the **Filtered text ›** chip on a chat's row (or the file button in a narrow window) and turn on **Text + files**. It is off for every chat until you turn it on, and it needs **Filtered text**.

| Action | Send in WeChat |
| --- | --- |
| The code changes of the chat's last finished task, as a `.diff` | `diff` (or `diff 2` from the `tasks` list) |
| Ask for screenshots, notes or a report, sent when the task finishes | `deliver Take a screenshot of the login page` |

The diff comes only from changes Codex reported for that task. Edits made by shell commands and binary files are not included. `deliver` sends up to 5 PNG, JPEG, text, Markdown or PDF files that the task saved in its own new folder. Only text is checked for likely secrets. Images and PDFs can expose private data, so use this only with trusted projects. Anything that looks risky is withheld, not trimmed.

## Send Mac alerts to WeChat

Turn on **Settings → Notifications → Local notifications** and keep wx2gpt connected. Run this command when your build fails. You don’t have to message the bot first.

```sh
printf '%s\n' 'Build failed. Three tests need attention.' | \
  /Applications/wx2gpt.app/Contents/MacOS/wx2gpt notify --stdin --source CI --kind alert
```

Use `--kind alert` for urgent messages even during quiet hours. Switch to `--kind recovered` when the service is back.

Any app running under your Mac account can send a short message to your paired WeChat. Send summaries only. Keep logs and credentials private. [Limits and delivery status](docs/usage/notifications.md)

## Common questions

- **What can the bot see?** Only the direct text messages you send it. It has no access to your other WeChat conversations.
- **Can I lock my Mac?** Yes. Keep it awake and online with wx2gpt connected. Closing the window leaves it running in the menu bar. Press ⌘Q to quit.
- **Can I approve commands from WeChat?** Only for the default chat in **Follow Codex**, after you turn on **Settings → Approve on the phone**. Commands that need approval arrive with a one-time code. Reply `approve CODE` to run one once, or `deny CODE`. Anything unclear, late or interrupted is declined. Commands in shared desktop conversations still need the Mac.
- **No reply?** Check that wx2gpt is **Online** and no other app is using the same bot. Send `menu` as a new, unquoted message.
- **How do I update?** Quit wx2gpt, then run `git pull --ff-only && ./install.sh` in the project folder. Run `./install.sh --check` to check prerequisites.

[Desktop guide](docs/usage/desktop.md) · [WeChat commands](docs/usage/commands.md) · [Security](docs/security.md)

## Build

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
./packaging/macos/build.sh
```

[CLI](docs/usage/cli.md) · [Architecture](docs/architecture.md) · [Release checklist](docs/usage/distribution.md) · [Report a security issue](SECURITY.md)

The source is public. No open-source license has been granted.

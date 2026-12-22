# wx2gpt

**English** · [简体中文](README.zh-CN.md)

**Use WeChat to send tasks to Codex on your Mac, check progress, and get results.**

You don’t need ChatGPT on your phone or a remote desktop. Your Mac can stay locked as long as it’s awake, online, and connected through wx2gpt.

- [**Continue a project**](#continue-a-project-conversation) · Switch between shared projects and chats, or queue the next task while Codex is working.
- [**Receive files**](#get-changes-and-files-back) · Enable file delivery to get screenshots, reports, and code changes in WeChat.
- [**Set up custom alerts**](#send-mac-alerts-to-wechat) · Connect a script or monitoring tool to send alerts from your Mac to WeChat.
- [**Chat with Dot**](#ask-dot-in-wechat) · Connect to Dot in the cloud and turn on history for follow-ups on today’s replies. Experimental.
- [**Send photos, audio, and video**](docs/usage/share.md) · Select files in Terminal on your Mac and confirm on your phone.

## Install

**v1.0.2 · Apple silicon · macOS 13+**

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

Before heading out, run **Settings → Before you leave** to check WeChat, Codex, shared access and power. Plug in the Mac, leave the lid open, lock it and send `Reply with OK` again.

## Continue a project conversation

**On your Mac**, open **Conversations**. Choose **Add chat** for one conversation or **Share project** to include current and future chats in a project.

- **WeChat replies** is **Status + answer** by default. Choose **Status only** to see just the state; tasks still run with the chat’s existing permissions.
- Click **Review**, check the folder and duration, then confirm. Access never expires by default.

**In WeChat**, send `switch` and choose a chat by number. If you choose a project, pick a chat from the next list. Once you see its name, ask a question like “Which tests failed in the last run?”

Default chat is temporary. Find its questions and answers in WeChat. For a shared chat, click ↗ in wx2gpt → Conversations to open the original Codex conversation. If an older chat is missing, open wx2gpt → Conversations → Review.

| Action | Send in WeChat |
| --- | --- |
| Switch chats or projects | `switch` |
| Search by name | `switch to checkout` |
| See where your next message will go | `status` |
| Check progress | `tasks` |
| Find an answer after a restart | Send `tasks`, then `result 2` using the number shown. This never reruns a task. |
| Start a read-only chat in the open project | `new` |
| Return to the default chat | `exit` |

Each conversation handles messages in order. You can switch chats while a task runs. Updates show the conversation, task number, and status.

### Save a task or run it daily

Select a chat and send `shortcut review Check recent errors`. Confirm the chat and instructions. Use `run-task review` to repeat it, `shortcuts` to list saved tasks or `remove-task review` to delete it.

For daily runs, enable **Settings → Automation → Daily tasks** on the Mac. Select a shared project conversation, send `daily 09:00 report Summarize yesterday’s work` and confirm. Tasks inherit the chat’s permissions and may edit files. Times are local to the Mac. Missed runs are skipped.

Send `test-schedule` in a shared project chat to run a one-time check in one minute. Send `cancel` or restart to cancel. New installs send progress updates every two minutes. Change the interval in Settings → Conversation timing, or set it to 0 to turn updates off.

### Send images, documents or voice messages

- **Images**. Send a JPEG or PNG up to 4 MiB. After the prompt, send your question separately. Codex analyzes it in a temporary chat.
- **Files**. Choose a shared Codex chat and send a file up to 16 MiB. After the prompt, send your instructions. Codex gets the original file and uses the conversation's permissions and the tools on your Mac. The default read-only chat can analyze short text files.
- **Voice**. Review the WeChat transcript and destination, then send `send-voice`. If WeChat has no transcript, type your message.

Send `sample-image` to have the bot send a picture. Use `sample-file word`, `sample-file pdf` or `sample-file csv` to get a sample.

### Get changes and files back

On your Mac, click the reply chip on a chat's row (such as **Status + answer ›**, or its icon in a narrow window) and choose **Answer + files**. The same chip changes the reply level in place without a new grant. Files are off for every chat until you choose them.

| Action | Send in WeChat |
| --- | --- |
| The code changes of the chat's last finished task, as a `.diff` | `diff` (or `diff 2` from the `tasks` list) |
| Ask for screenshots, notes or a report, sent when the task finishes | `deliver Take a screenshot of the login page` |

The diff comes only from changes Codex reported for that task. Edits made by shell commands and binary files are not included. `deliver` sends up to 5 PNG, JPEG, text, Markdown or PDF files that the task saved in its own new folder. Only text is checked for likely secrets. Images and PDFs can expose private data, so use this only with trusted projects. Anything that looks risky is withheld, not trimmed.

## Ask Dot in WeChat

Turn on **Dot** and choose **Set Up Connection**.

1. Choose **Open Tunnels** and create or select a tunnel. Pick any name. Paste the generated Tunnel ID starting with `tunnel_`.
2. Choose **Open API keys**. In the same organization, create a **Restricted** key with only **Tunnels → Read and Use**. Copy it immediately, paste it in the second field and choose **Connect and verify**.
3. With the same account, open [ChatGPT Plugins](https://chatgpt.com/plugins) → **Add → Add custom MCP server**. Name it `wx2gpt`, select **Tunnel** and choose your tunnel. Choose **No authentication** because the tunnel handles access.
4. Review the notice and choose **Create as a plugin → Connect wx2gpt**. In wx2gpt, click **Plugin Connected** and send the **connection message** to your usual Dot. Never paste an API key into chat.

Once Dot answers the test, send `menu` to your bot in WeChat and select Dot. If a setup option is missing, check [OpenAI permissions](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels). See the [full guide](docs/usage/dot.md).

## Send Mac alerts to WeChat

Turn on **Settings → Notifications → Local notifications** and keep wx2gpt connected. Run this command when your build fails. You don’t have to message the bot first.

```sh
printf '%s\n' 'Build failed. Three tests need attention.' | \
  /Applications/wx2gpt.app/Contents/MacOS/wx2gpt notify --stdin --source CI --kind alert
```

Use `--kind alert` for urgent messages even during quiet hours. Switch to `--kind recovered` when the service is back. Reply with the alert’s `investigate CODE` within two minutes for a tool-free analysis of that alert alone.

Any app running under your Mac account can send a short message to your paired WeChat. Send summaries only. Keep logs and credentials private. [Limits and delivery status](docs/usage/notifications.md)

## Common questions

- **What can the bot see?** Only the direct messages you send it. It has no access to your other WeChat conversations.
- **Can I lock my Mac?** Yes. Keep it awake and online with wx2gpt connected. Closing the window leaves it running in the menu bar. Press ⌘Q to quit.
- **Can I approve commands from WeChat?** Only for the default chat in **Follow Codex**, after you turn on **Settings → Approve on the phone**. Commands that need approval arrive with a one-time code. Reply `approve CODE` to run one once, or `deny CODE`. Anything unclear, late or interrupted is declined. Commands in shared desktop conversations still need the Mac.
- **No reply?** Check that wx2gpt is **Online** and no other app is using the same bot. Send `menu` as a new, unquoted message.
- **How do I update?** For source installs, quit wx2gpt, then run `git pull --ff-only && ./install.sh` in the project folder. Run `./install.sh --check` to check prerequisites.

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

# wx2gpt

**English** · [简体中文](README.zh-CN.md)

Use WeChat to talk to Codex on your Mac. Start with a read-only chat, or continue a specific Codex conversation you have approved on that Mac. Each user pairs their own WeChat account and chooses their own conversations.

**0.3.1 · Apple silicon · Local test build.** The desktop app does not require OpenClaw, Node.js, Rust, or a server. Builds marked `local` are ad hoc signed and have no Apple notarization. macOS may block a downloaded copy. For a public release, see [Distribution](#distribution). Keep macOS security protections enabled.

**Local storage** — wx2gpt uses a bounded Rust queue in memory. No database is required. The desktop token stays in Keychain. Private files hold settings and the last received position with message hashes. Restarting clears pending work. Check Codex before repeating a request. [Delivery and upgrades](docs/security.md#gateway-delivery-semantics-at-most-once)

## Install and pair

1. Use a Mac with Apple silicon, macOS 13 or newer and a compatible **ChatGPT desktop app** in Applications. Sign in to Codex. wx2gpt uses the Codex executable bundled with ChatGPT. The installed ChatGPT version may require a newer macOS.
2. Open the DMG, drag **wx2gpt** to **Applications**, then launch the installed copy. Look for **WX** in the menu bar. Stop any other app polling the same bot.
3. Scan the QR code with WeChat on your phone. Confirm on the phone, enter a verification code on the Mac if requested, then choose **Pair** on the Mac. If the code expires, choose **WX → Pair WeChat...**. Pairing a different client can affect an existing bot binding.
4. Choose **Done**. Pairing starts the connection. Wait for **WX → Online**, then open your own ClawBot conversation in WeChat. On subsequent launches, use **WX → Start** if stopped.

### Update in place

Quit wx2gpt from the WX menu. In Finder, drag the new app to **Applications** and choose **Replace**. Eject the DMG and launch `/Applications/wx2gpt.app`. Do not keep both copies or launch the app from the disk image. Leave the Keychain and local profile in place. A changed local signing identity may require Keychain confirmation.

### Check the connection before leaving

Send each line separately as a direct text message. Do not quote a previous message.

```text
/projects
/ask safe Reply with only READY
```

The first response should list `safe`. The second should include a start notice followed by a final `[safe]` reply containing `READY`. Only the final answer checks the model. Normal chat needs no receive code. In the desktop app, plain text goes to `safe` by default. This temporary session requests read-only access and no tools. It does not open your projects.

## Continue a project conversation

A grant covers **one existing conversation**, not every chat in its folder. The conversation keeps its Codex permissions, including any tools and file writes. **Status-only hides the answer but still submits the task.** Grant only conversations you trust.

1. On the Mac, choose **WX → Stop**, then **Projects → Grant a Conversation...** from the WX menu. You can also choose **Stop and Choose Project** immediately after pairing.
2. Pick a local, unarchived conversation from the signed-in account. Enter an alias such as `web`. Use 1–16 lowercase letters, digits, hyphens or underscores, starting with a letter. `safe` is reserved.
3. Select **Send filtered text replies** to receive the answer and test results. Leave it unchecked for status only. Choose **Grant**, then **WX → Start** and wait for **Online**.
4. Keep the project and its Codex session available. From WeChat, send `/projects` and verify that `web` has the expected reply setting.

| Send in WeChat | What happens |
| --- | --- |
| `/ask web Summarize the last test run. List failures and untested cases.` | Ask once, without changing the selected chat. |
| `/use web` | After confirmation, send plain text to this conversation for 15 minutes. |
| `What evidence shows the fix works? Do not modify files.` | Follow up in the selected chat. Wait for the final reply before asking again. |
| `/status web` | Check whether wx2gpt is waiting for a result. This does not report all activity in Codex. |
| `/leave` | Return plain text to `safe` immediately. |
| `/help` | Show the command list. Availability depends on the selected mode. |

An existing chat can be busy. wx2gpt submits one queued request and waits up to 10 minutes for its matching result. `queued` is an acknowledgement. Wait for `done` and review the answer. On timeout, check Codex before repeating work. Only managed turns support [steering and stopping](docs/usage/commands.md). You cannot approve permissions from WeChat.

To remove access, stop the gateway, choose **WX → Projects → Revoke** for the alias and start again. The app supports up to 16 grants and scans up to 2,000 indexed conversations.

## Using it away from the Mac

Keep the Mac signed in, awake and online, with wx2gpt running. Locking the Mac or turning off its displays is fine while the system stays awake. On AC power, **Keep Mac Awake on Power Adapter** helps prevent idle system sleep. Closing the lid can put the Mac to sleep. **Open at Login** launches the app and **Start Automatically at Launch** starts the paired connection. Enable both for unattended startup after login.

Test from your phone after the screen turns off. Send `/projects`, then `/ask safe Reply with only SCREENOK`. Check for the final answer. To check a project as well, send `/ask web Summarize the last result in one sentence.` A sleeping or offline Mac cannot provide live replies. Old messages may be dropped.

## What reaches WeChat

| Capability | Availability in 0.3.1 |
| --- | --- |
| Codex answers and acceptance summaries | Filtered text, up to 1,500 characters. Ask for checks run, outcomes, failures and remaining gaps. The model's summary is not independent proof. |
| Images and recordings | No automatic project screenshots. With the gateway stopped, a Mac operator can [offer selected files](docs/usage/share.md) and confirm in WeChat with `/receive CODE`. Supports text, PNG/JPEG, MP4, MP3 and experimental SILK voice notes. MP3 is a file. A server acknowledgement does not guarantee a visible voice bubble. |
| Dot | No direct connection to hosted Dot in the desktop app. The optional [local MCP bridge](docs/usage/dot.md) needs a separate CLI binding and a local client that fetches and answers requests such as `/dot Reply with READY`. |
| Slack and other alerts | No background Slack listener, notification mirroring or scheduled pushes. Chat replies follow requests from the paired owner. |
| Incoming WeChat media, group chat and calls | Unsupported. Use direct, unquoted text. |

## Troubleshooting and safety

- **No reply** — Check **WX → Online**, network access, system time and competing bot clients. Send a new `/help` after startup. Only fresh single-item owner messages qualify. The limit is 4,000 UTF-8 bytes and the freshness window is 120 seconds.
- **Commands work but chat fails** — Check Codex sign-in and compatibility. The app expects `/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`. The app-server protocol can change.
- **Only status or no project** — Check `/projects`, the conversation's folder and the active Codex account. To change reply access, stop, revoke, grant again and restart. A masked answer can also indicate the credential filter.
- **Disconnect** — **Stop** pauses the gateway. **Quit wx2gpt** closes it. **Forget Pairing...** removes the local Keychain token, grants and message state. Revoke the bot in WeChat too if needed.

The desktop token stays in macOS Keychain. Only the paired owner's chat can submit requests. Text filtering is best effort. Review media and metadata yourself. Never send secrets or share a pairing QR. See [Security and delivery](docs/security.md) and [Desktop settings](docs/usage/desktop.md).

## Distribution

Share the application disk image only. Never include a developer's account, Keychain data, profile, chat history or bot credentials. The desktop app starts unpaired for a new user. For general distribution, build with a Developer ID Application identity, notarize and staple the DMG, then confirm Gatekeeper acceptance and test pairing on a clean Mac. See [Apple's distribution guidance](https://developer.apple.com/developer-id/).

## Source availability

The source is public. No open-source license has been granted. See [Security](SECURITY.md) to report a concern privately.

## Build

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
./packaging/macos/build.sh
```

For a local install or update, quit the app and use `./packaging/macos/build.sh --install`. This developer option uses Swift from the macOS developer tools to move the verified build into the fixed Applications path. It checks for other indexed copies and refuses to replace a different app or a newer build. Build on the same volume as Applications. For a package-only check, verify the mounted image read-only, then eject it. Do not leave test copies in indexed folders.

The DMG includes an offline [bilingual quick start](packaging/macos/Quick%20Start.html) next to the app. The script builds the release binary and writes the DMG and SHA-256 checksum to `target/package`. Set `DEVELOPER_ID_APPLICATION` to select a signing identity. Notarization is a separate step. The diagnostic tool in [tools/ilink_probe](tools/ilink_probe/) is excluded from the app.

[Command-line interface](docs/usage/cli.md) · [Code map](docs/architecture.md) · [All WeChat commands](docs/usage/commands.md)

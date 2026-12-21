# wx2gpt

**English** · [简体中文](README.zh-CN.md)

Use WeChat to talk to Codex on your Mac. Plain text goes to a default chat whose permission you choose on the Mac, or to a conversation you select there. The Mac app runs without a terminal, Node.js or a separate server. It lives in the Dock and in the menu bar.

## Install

**v0.9.5 · Apple silicon · macOS 13+**. Install ChatGPT in Applications and sign in to Codex. Your ChatGPT build must include its Codex CLI and may require a newer macOS. You also need a WeChat account eligible for ClawBot.

For a source install, get Apple Command Line Tools (`xcode-select --install`) and [Rust 1.88+](https://rustup.rs/). Then run

```sh
git clone https://github.com/Wzhipeng/wx2gpt.git && cd wx2gpt && ./install.sh
```

Already cloned? Run `./install.sh`. It checks prerequisites, builds, verifies and opens `/Applications/wx2gpt.app`. Use `./install.sh --check` for preflight only. To update, quit with **wx2gpt → Quit wx2gpt** (⌘Q), eject previous images and run `git pull --ff-only && ./install.sh`. Keep your profile and Keychain.

**Prefer a download?** Use a Developer ID signed and notarized release when available. Drag the app into Applications, replace any old version and eject the image. A `local` DMG is a test build. Keep Gatekeeper enabled.

## Get your first reply

1. Choose **English** at the bottom of the sidebar if needed. The interface starts in Simplified Chinese and remembers your choice. Wait for **Codex ready**.
2. Stop other programs using the same bot. Click **Pair WeChat…**, scan with your phone and confirm in WeChat. Enter a verification code only if prompted. On the Mac, choose the [default chat permission](#default-chat-permission) and **Confirm Pairing**; the pairing window then shows the next step (**Done** or **Add a Chat…**).
3. Wait for **Online**. In a direct chat with ClawBot, send `menu` (or `菜单`). Always send fresh, unquoted text, not a reply or quote. You get a short numbered menu.
4. Send `/ask safe Reply OK`. Wait for the **final** reply containing `OK`. This checks the model too. `/ask safe` always uses the read-only chat with no tools; plain text now goes to the default chat at the level you chose.

Phone replies are in Simplified Chinese by default. Turn on **Settings → WeChat replies in English** to switch.

## Default chat permission

Plain text that is not sent to a shared conversation goes to the **default chat**. Its permission is chosen on the Mac when you pair, and changed under **Settings → Default chat**. WeChat can never change it.

| Level | What the chat can do |
| --- | --- |
| **This Mac** (new pairings) | Runs commands and reads and changes any file your macOS user can, within macOS permissions. It never asks for approval. |
| **Follow Codex** | Uses this Mac's Codex settings, which may be full access. WeChat cannot approve steps: approval requests are declined and the chat says so. |
| **Workspace** | Writes in its own folder and temporary folders, and can read files elsewhere. No network. |
| **Read only** | Text replies only, no tools. |

**This Mac gives whoever controls your WeChat account the same reach as you on this Mac.** Pair only your own account. A change applies to messages written after it; anything sent before it is refused and must be sent again. Changing the level starts a fresh default chat without its earlier messages; messages after that continue in it. Unpairing clears the choice.

**Updating from 0.9.2 or earlier:** the default chat stays read only until you choose. You are asked once at launch; nothing connects until you answer. **Enable** saves the level shown (This Mac is selected first). **Keep Read Only** or Esc saves read only and you are not asked again. Return does nothing, so it never enables a level.

To go back to the default chat from a conversation, send `返回默认聊天` (`back to default chat`), `退出` (`exit`) or `/leave`. On the **Conversations** page, **Copy Return Command** copies it.

## Share a conversation or a project

Nothing is shared by default. On the Mac, open **Conversations** and choose one of these.

- **Add chat** shares one local conversation. Type to filter the list, then click a result (or use ↑/↓). Sub-agent, temporary and remote chats are not offered.
- **Share project** shares a Codex project. The review shows its name, exact folder and current conversation count. **It also covers conversations you create in that project later.** Only projects with one local folder, that do not overlap other projects, are offered.

Both pickers take an optional phone nickname. The alias such as `web` is filled in for you. **Access lasts** starts at **Never expires**; pick 1, 7 or 30 days for temporary access. **WeChat receives** starts at **Status only**; choose **Filtered text** to see answers. Choose **Review…** and check the review over the picker: the full folder, the permissions, the WeChat command, the reply mode and the duration. Choose **Grant Access** or **Share Project**; **Back to Edit** returns to the picker with your search and choices intact. Esc always goes back, and Return never grants. If the connection runs, it reconnects.

The page lists the default chat and its level first, then your grants. Search (⌘F) and **All / Chats / Projects** only filter the list; they never change access. Click a command to copy what to send in WeChat.

**Existing conversations keep their original tools and write permissions.** Status-only mode still runs tasks. Share only what you trust. Revoke under **Conversations**. The review says whether the chat is lost or may stay reachable through a shared project with the same folder, counts what stays usable (grants waiting for review are not counted) and asks separately, in red, if removing a status-only grant would let a project's text replies through. Tasks already submitted can continue.

**Updating from 0.9.0:** shared chats are now tied to the Codex account and workspace they were added with. Chats shared with 0.9.0 show **Needs review** and cannot be used from WeChat until you click **Review…** on the row and confirm; the nickname, reply mode and end date stay as they were. Shared projects are not affected.

## Use WeChat in plain words

Send `切换` (`switch`) and reply with a number. Plain text then goes to that chat. Every reply starts with where it came from and its state, then the result:

```text
商城 · 支付异常　已完成

支付测试全部通过。
```

| Send | What happens |
| --- | --- |
| `切换` · `菜单` (`switch`) | Numbered menu: recent chats, shared projects and favorites. |
| a number | Choose from the last menu. Numbers sent with or before the menu are refused. |
| `切到 支付` (`switch to 支付`) | Find a shared chat or project by name or nickname. After you open a project, this also finds its older conversations by title. |
| `下一页` · `上一页` (`next`) | Page through a list. A project lists about 200 conversations at a time; `下一页` on the last page loads more, up to 2000. |
| `只问` (`ask once`) | The next message only goes to the chosen chat, then back. |
| `上一个` · `最近` · `常用` | Previous chat, recent chats, favorites (`收藏` adds, `取消收藏` removes). |
| `任务` · `今日` | Recent tasks with details, and today's summary. |
| `状态` · `检查` | Where text goes now; a quick health check of this Mac. |
| `暂停` (`pause`) | Pause all forwarding, saved on the Mac before you are told; it survives reconnects and restarts. Only **Resume forwarding** on the Mac turns it back on. |
| `取消` · `退出` · `返回默认聊天` | Close a menu; go back to the default chat (`exit`, `back to default chat`, `normal chat`). None stops a running task. |
| `原文：TEXT` | Send `TEXT` as is, for example a lone number or a word. |

While you choose, or after a word that could not be carried out, nothing you type is forwarded until you choose, cancel or exit. A result from a chat you switched away from says where your text goes now and never moves you; a short message right after it is held so you can say where it belongs. Recents, favorites and tasks last until wx2gpt restarts. Only text is forwarded: pictures, voice and files are dropped without a reply. See [commands](docs/usage/commands.md).

Inside a shared project, `新建` (`new`) starts a conversation and `改名` (`rename`) renames one after `确认`. New conversations start read-only with no approvals. Nothing can be deleted or approved from the phone. Shortcuts still work (`/use web`, `/ask web TEXT`, `/status`, `/leave`) and are listed under **Guide → Advanced**. A busy conversation queues work once. After a timeout or restart, check Codex before resending.

## Timing

A selection ends only after it has been **idle**: time while its request runs, waits in the queue or waits for approval does not count. When the request finishes, a full idle period starts again. Running tasks are followed until they finish, with no fixed cut-off. `status` (`状态`) shows the remaining idle time without extending it. If a selection ended, the next plain message is not sent anywhere; you get a notice instead.

Change the defaults in **Settings → Conversation timing → Change…**:

| Setting | Default | Range |
| --- | --- | --- |
| Conversation idle timeout | 15 min | 1–240 |
| Menu and input timeout | 5 min | 1–15 (rename confirmation at most 5) |
| Conversations per menu page | 8 | 3–12 |
| Still-working notice | off | 5–120 min, once per request |

Saving never stops running work or changes access. New values apply to new menus, new selections and the next finished request.

## Local notifications (optional)

Turn on **Settings → Local notifications** to let your own scripts send a short text to your WeChat, for example when a backup finishes:

```sh
printf 'Nightly backup finished\n' | /Applications/wx2gpt.app/Contents/MacOS/wx2gpt notify --stdin --source Backup
```

It is off by default and only works while wx2gpt runs. Any app running as your Mac user can use it once it is on. Text comes from stdin only and always goes to the paired owner. Texts that look like they contain links, paths, network addresses, credentials or verification codes (in English or Chinese) are refused; `--fields` offers a strict `service` / `severity` / `code` / `count` template for monitors. Duplicates and floods are suppressed, and nothing is retried. Mark a text `--kind alert` to pass quiet hours; set quiet hours and an hourly limit (10 by default, up to 20) under **Settings → Notification limits**. Repeats are counted, not resent. Exit codes tell scripts whether a text was accepted, suppressed or unknown. Delivery is not guaranteed. See the [notifications guide](docs/usage/notifications.md).

## Dot (optional, experimental)

The **Dot** page can let Dot answer text you send with `/dot TEXT` or **menu → Dot**. It uses [MCP Events](https://developers.openai.com/plugins/build/mcp-events) and a [secure MCP tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels) that you set up in an eligible workspace. It does not give access to an existing Dot conversation. It is off by default and has not been verified end to end with the live service. wx2gpt cannot see or set up the cloud side. Your text is sent as typed, so leave out secrets and private paths. A 2xx answer only means the callback accepted the event, not that a model processed it. Optionally, **Remember today's Dot messages** keeps up to 20 excerpts of today's Dot replies so you can list them with `今日消息` and ask about one with `追问`; they are cleared at midnight. See the [Dot guide](docs/usage/dot.md).

## If something goes wrong

| Symptom | Next step |
| --- | --- |
| Install stops | Quit wx2gpt, eject other copies and run `./install.sh --check`. Check disk space and network if the build fails. Use a normal user account without `sudo`. |
| Codex unavailable | Open or update ChatGPT, sign in to Codex, then choose **Guide → Check again**. |
| QR expired or network failed | Check the connection, click **New QR code** and scan the latest code. If pairing was revoked, use **Settings → Forget Pairing…** before pairing again. This clears all grants. |
| Waiting for Keychain | macOS may ask again after a local rebuild. Check the request is for wx2gpt. Use only the system dialog. Never send your password in chat. |
| No reply | Check **Start** in the sidebar or the menu bar item, network and Mac clock. After **Online**, send a fresh, unquoted `/help`. If that works, test `/ask safe Reply OK` separately. |
| Only status appears | Check the alias with `/projects`. Revoke and grant again with filtered replies enabled. Filters can hide sensitive answers. |
| A number was refused | The menu expired or was replaced. Send `menu` again. |
| Nothing is forwarded | Forwarding may be paused: click **Resume forwarding** on the Mac. If the status says **Settings changed elsewhere**, choose **Start** to reconnect. |

The window opens large, scaled to your screen, and remembers the size you give it. Closing the window keeps wx2gpt running. Reopen it from the Dock or the menu bar item; quit with ⌘Q. Under **Settings**, enable both login and automatic connection for hands-free startup. Locking or turning off the display works while your Mac stays awake and online. On AC power, enable **Keep Mac awake** and leave the lid open. All three options start off.

## Scope and privacy

The desktop app accepts only direct text from the paired owner. The bot binding gives no access to your personal inbox, groups, contacts or other chat history. To ask about a friend's message, copy the relevant text into a fresh private message to the bot. wx2gpt never replies to friends. It stores the bot token in Keychain and settings and delivery state in private files. The queue is in memory. Messages pass through WeChat and your configured Codex service. Avoid sending secrets.

Dot sees only text you send with `/dot` or menu → Dot, never your WeChat identity or other chats. No remote approvals, deletions, automatic screenshots, Slack monitoring or calls. Local notifications are opt-in and send only what your own scripts pipe in. [Manual file sharing](docs/usage/share.md) is a separate CLI workflow.

[Desktop guide](docs/usage/desktop.md) · [Notifications](docs/usage/notifications.md) · [Commands](docs/usage/commands.md) · [CLI](docs/usage/cli.md) · [Security](docs/security.md) · [Code map](docs/architecture.md)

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

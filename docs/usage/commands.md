# WeChat commands

Only the bound owner's direct messages are accepted. Text messages must be
finalized, undeleted, unquoted, single-item, at most 4000 bytes, created at
most 120 s ago and not before the gateway started. Group messages are
ignored. Anything else that starts with `/` is answered "Unknown command".

## Everyday words (desktop app)

Phone replies are in Simplified Chinese by default; turn on **Settings →
WeChat replies in English** for English. Both sets of words always work.

```
切换 | 菜单 | switch | menu   numbered menu: recent chats, projects, favorites
1..999                       choose from the last delivered menu
切到 NAME | switch to NAME   find a shared chat, project or project conversation by name
只问 | ask once              the next message only goes to the chosen chat, then back
上一个 | previous            go back to the chat used before
最近 | recent                the last 3 chats you used
收藏 | favorite              keep the current chat as a favorite (up to 5)
常用 | favorites             choose from your favorites
取消收藏 | unfavorite         remove the current chat from favorites
下一页 | 上一页 | next        page through a list; on its last page, load older conversations
新建 | new                   new conversation in the open project
改名 | rename                rename the selected project conversation (confirm with 确认)
任务 | tasks                 recent tasks; reply with a number for details
今日 | today                 today's summary
状态 | status                where text goes now and what is running
检查 | check                 a short health check of this Mac
暂停 | pause                 pause all forwarding; only the Mac can resume
取消 | cancel                close a menu or prompt
返回 | back                  back to the previous list
退出 | exit                  back to the default chat
返回默认聊天 | back to default chat   the same (also 退出项目 exit project, 普通聊天 normal chat)
帮助 | help                  this list, short
原文：TEXT | literal: TEXT   send TEXT as ordinary text, even a word or a number
变更 | diff [N]              the code changes of a finished task, as a .diff (needs Answer + files)
验收 TEXT | deliver TEXT     a request whose saved files come back when it finishes (needs Answer + files)
同意 CODE | approve CODE     run a command that is waiting for approval, once (Follow Codex, opted in)
拒绝 CODE | deny CODE        decline it
```

With Dot turned on: `Dot` (any case) sends the next message to Dot; `今日消息`
(`dot inbox`) lists today's Dot replies if **Remember today's Dot messages** is
on; a number previews one; `追问` (`follow up`) then asks about it.

### Changes and delivered files

Both need **Answer + files** for that chat or project on the Mac
(click the reply chip on its row). It is off for every grant, impossible
for status-only grants, and a narrower grant for the same conversation that
has it off wins. Settings are rechecked before every send: the pairing, the
saved grant, pause, the selected conversation and the signed-in Codex
account or project. Nothing is retried.

- `变更` (`diff`) uses the newest task of the conversation you are in, once
  it has finished. `变更 N` uses number N of the `任务` list that WeChat
  confirmed as delivered; a list is never rebuilt or renumbered. It never
  picks a task from another conversation, the default chat or Dot.
- The `.diff` contains exactly the file changes Codex reported for that
  task's own turn, with paths relative to the project. Shell edits, binary
  files and other turns are not included, and the summary says so. It is
  refused whole if it is over 1 MB or 200 files, leaves the project, touches
  a credentials file such as `.env` or a private key, contains a personal
  path such as `/Users/name`, or looks like it holds a credential.
- `验收 TEXT` (`deliver TEXT`) sends TEXT to the conversation you are in,
  together with a fresh folder `.wx2gpt-deliver/<random>` inside its project.
  When the task finishes, up to 5 files that the task saved there are sent:
  PNG, JPEG, `.txt`, `.md` and `.pdf`, at most 16 MB each and 24 MB in total.
  Links, extra hard links, files from before the task, unknown names and
  text that looks like a credential or personal path are skipped and
  counted. PDFs cannot be checked. The folder and the files it held are
  removed afterwards. Nothing outside that folder is ever taken, and
  wx2gpt itself takes no screenshots. The task may still use its own tools.

### Approvals on the phone

Only the default chat in **Follow Codex**, after **Settings → Approve on the
phone** is turned on. A command approval for its running task arrives with
the full command and a one-time code. `同意 CODE` runs it once, and `拒绝 CODE`
declines it. Only a later message within 5 minutes counts. Three wrong codes,
a pause, changed access, a closed session, the end of the task or wx2gpt
stopping decline it. A command that is too long, contains hidden characters,
looks like it holds a credential, needs network or other permissions, or
runs outside the chat's folder is declined without asking. Lasting rules
and session-wide permissions are never granted. Conversations shared from
the Codex desktop app still decline approvals as before. A code-like answer
(`同意 K7Q2M`, `approve K7Q2MX now`) is refused and never sent as chat.

### What a reply looks like

Every message starts with where it comes from and its state, then a blank
line, the result and at most one next step. There is no Markdown, no codes
and no IDs.

```text
商城 · 支付异常　已完成

支付测试全部通过。

当前仍在聊「数据平台 · 昨日报表」。
```

The last line appears only when a result arrives after you switched away.
It says where your text goes now; the result never moves your selection.
A short message sent right after such a result is held and you are asked
which chat it was for, so nothing is guessed.

### Safety rules for words and numbers

A word or number counts only as the whole message, with surrounding spaces
and a trailing `。` or `？` ignored. Full-width digits work. Ordinary sentences
that contain a word are ordinary text. A number is used only against a menu
that WeChat confirmed as delivered and that was written before you replied;
a number sent in the same batch as the menu, or after it expired (5 minutes
by default) or was replaced, is refused and never sent as a prompt. Numbers
are never reused between overlapping menus.

While you are choosing, and after any navigation word that fails (an unknown
name, Dot off, nothing to follow up), forwarding is paused: plain text is
not sent anywhere until you choose, cancel or exit. A one-message choice
(`只问`, `Dot`) returns to the previous chat afterwards, if it is still
shared.

`暂停` stops every new request, Dot message and result body until you click
**Resume forwarding** on the Mac. Running tasks continue and report only
their state; their answers are not sent later. The pause is saved on the
Mac before the phone is told it worked, so it survives a reconnect, a
restart or a crash, and only the same pairing can set it. If it cannot be
saved, the reply says so, wx2gpt stops connecting and does not reconnect by
itself, and the Mac shows what to check.

### Long project lists and finding older conversations

A project list shows conversations newest first, about 200 at a time. On the
last page, `下一页` loads the next 200, up to 2000 in total; the page says
which ones it holds (for example `第 201–400 个会话`). Loading one batch waits
at most 20 seconds in total; if Codex is slower, the batch is shorter and
`下一页` continues where it stopped. Past 2000, or when you know the name,
use `切到 NAME`.

After you open a project or select one of its conversations, `切到 NAME`
also asks Codex for that project's conversations whose title contains NAME,
not only the ones listed so far. The search shows up to 10 matches, waits at
most 20 seconds, and says when the result may be incomplete; then it always
asks you to choose, even for one match. Equal titles are numbered apart
(`同名验收 (2)`) and all of them match their shared title. A project or
conversation that replies with status only never matches by title. Any
other message cancels a search or a loading list.

### How long things are kept

Recents, favorites and today's counts start fresh on restart. Opt-in Dot excerpts stay in memory until local midnight or until Dot is turned off, up to 20.

The Mac app keeps up to 50 encrypted task references. On reconnect it restores entries updated in the past seven days under the same pairing and grant. After a restart, tasks still waiting on the Mac are marked not sent. Tasks that may have reached Codex show an unknown outcome. Send `任务` (`tasks`) for the latest nine. Send `取回 2` (`result 2`) with the number from that list, or `result` for the current chat. A shared conversation with answers enabled can return a matching answer from its last ten turns. If there is no exact match, no answer is sent. There is no automatic replay.

### Shortcuts and daily tasks

| Send in Chinese | Send in English | Effect |
| --- | --- | --- |
| `添加快捷 巡检 检查最近的报错` | `shortcut check Review recent errors` | Preview a task for the current chat |
| `每天 09:00 日报 汇总进度` | `daily 09:00 report Summarize progress` | Preview a daily task for a shared conversation |
| `保存任务 CODE` | `save-task CODE` | Save the preview within two minutes |
| `快捷` | `shortcuts` | Show names, destinations and times |
| `运行快捷 巡检` | `run-task check` | Run in the saved chat without switching |
| `删除快捷 巡检` | `remove-task check` | Remove the shortcut and its schedule |

Up to 12 tasks, each with a unique name and one line of up to 500 characters. Choose a different time for each daily task. Enable **Daily tasks** on the Mac first. Times use the Mac clock. Keep wx2gpt running, connected and forwarding. A missed minute is skipped. Turning the switch off stops future daily runs, turning it back on resumes saved schedules. An already submitted task may finish.

### Pictures, files and voice

Send a JPEG or PNG up to 4 MiB for image analysis in a temporary chat. To use the original file, choose a shared Codex chat or a chat with tools, then send any file WeChat supports, up to 16 MiB. After the preview, send instructions separately within two minutes or send `分析` (`analyze`). Send `取消` (`cancel`) to discard the preview.

Codex uses the destination's existing permissions. wx2gpt stages the original bytes in a private folder outside the project. The file is removed when its task finishes. An unconfirmed result can leave a staged file for 24 hours, after which the app clears it when running. Default read-only chat can analyze UTF-8 text up to 32 KiB in a temporary session.

When WeChat supplies a voice transcript, review it and the destination. Reply `发送语音` (`send-voice`) within two minutes. Each preview applies once to the same chat. If you send a second voice message before confirming, resend the one you want to use.

Send `测试图片` (`sample-image`) to check picture delivery. `测试文件 Word` (`sample-file word`), `测试文件 PDF` (`sample-file pdf`), and `测试文件 CSV` (`sample-file csv`) send sample files.

All commands:

```
/help
/routes            (or /projects)
/status [ALIAS]
/ask ALIAS TEXT
/steer ALIAS CODE TEXT    managed, in-flight turn with matching code only
/stop ALIAS CODE          managed, in-flight turn with matching code only
/menu                     numbered menu (desktop)
/say TEXT                 literal text (desktop; same as 原文：TEXT)
/dot TEXT                 only if Dot is enabled
/use ALIAS                send later plain text to ALIAS until idle (default 15 min)
/leave                    clear the /use selection
```

Plain text (not starting with `/`) goes to the `/use` selection if one is
active. Otherwise, in the desktop app, it goes to the `safe` route. The CLI
gateway has no default route, so plain text gets a hint there. The selection
is kept in memory only and ends after the idle timeout (default 15
minutes, **Settings → Conversation timing → Change…**). Time while a request for
that conversation runs, waits in the queue or waits for approval is not
idle; its final result (answer, error, stop or lost tracking) starts a
full idle period. Other conversations, `/status`, menus and refused sends
do not count. Once a selection ended it stays ended: the next plain
message is not sent and you get a notice. Only if Codex shows that the
conversation was already running at the idle deadline (a turn started
before it and still running, or finished less than one idle period ago),
and the grant still checks out, the selection is offered back and you send
again. Activity that starts later never revives a selection; a conversation
opened in another Codex window often reports no state to wx2gpt at all. Selecting a granted
project replies with a reminder that it runs with its original permissions.
A switch requires a positive send acknowledgement. Invalid commands,
failed switches, clock rollback and a restart clear the selection. For
a single message addressed to a project, use `/ask ALIAS TEXT`.

Requests are followed by activity, not by a fixed deadline. A queued
request counts as alive while its own turn runs or its submission is listed
in the conversation's queue; another busy turn is not evidence. Following
stops with "result unknown" after 30 minutes without such evidence, after
repeated failed status reads, when the Codex connection closes, on `/stop`
or when wx2gpt stops. Nothing is resubmitted. New installs send status updates every two minutes. Set the interval to 2–120 minutes or 0 to disable updates. While daily tasks are enabled, send `定时测试` (`test-schedule`) in a shared chat for one fixed test a minute later. It is never saved. Send `取消` (`cancel`) to discard it.

`TEXT` must not start with `/`. Each conversation handles its requests in order, with up to four waiting on the Mac. Four conversations can process requests at the same time. Waiting requests use memory and are discarded when wx2gpt stops.
Receipts show the conversation and task number. “Waiting on Mac” means wx2gpt has accepted the message. “Queued in Codex” means Codex confirmed it. A separate message reports the outcome. Use `状态` (`status`) to see your current chat and `任务` (`tasks`) to check progress. Switching chats leaves earlier tasks with their original destination. Replies go only to the same binding and
conversation context that asked.

See [desktop grants](desktop.md) and [CLI route modes](cli.md) for permission details.

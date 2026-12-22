# Security and delivery

There is no network listener. wx2gpt sends WeChat API requests only to
the fixed iLink endpoint (ilinkai.weixin.qq.com). Media transfers use
novac2c.cdn.weixin.qq.com without the bot token. Update checks contact GitHub
for release metadata and, in distribution builds, a signed update feed. Only with Dot
turned on, it posts signed webhooks to the subscribed callback on an
`openai.com` or `chatgpt.com` host. With Dot's cloud access set up, the bundled
official OpenAI `tunnel-client` connects to OpenAI with your restricted key
([Dot](usage/dot.md#security)). Codex is a separate
program and uses its own model service and network, plus whatever tools the
conversation allows. wx2gpt does not control or limit that traffic.

## Privacy and safety

The following controls reduce risk. Review each grant before enabling it.

- **Credentials**: OpenClaw account files are read-only. They must be private
  regular files with one link, under private directories. wx2gpt sends the
  token only in the HTTPS `Authorization` header (TLS verified, no proxies,
  no redirects, no automatic retries, bounded responses). wx2gpt does not
  store or log it, or pass it to child processes. The desktop app keeps its
  own token only in the Keychain and reads no OpenClaw files. The QR code,
  verification code and raw pairing errors are never logged.
- **Same-user trust**: any process running as your user can already read
  these files and use the Dot sockets. With **Local notifications** on, it
  can also send short filtered texts to your own WeChat (see below). wx2gpt does not protect against your
  own account being compromised.
- **Children**: Codex runs from the fixed bundled path
  `/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`. There is
  no shell and stderr is discarded. The environment is reduced to a small
  allowlist (`HOME`, `USER`, `LOGNAME`, `CODEX_HOME`, `TMPDIR`, locale) plus a
  system `PATH`. Server tool requests are always refused, and so are
  approval requests, except one command approval at a time for the default
  chat in Follow Codex when **Approve on the phone** is on (see
  [Changes, files and approvals](#changes-files-and-approvals)).
- **Storage**: `DIR` must be 0700 and owned by you. Files are 0600 regular
  files with one link (symlinks and hard links are refused) and are written
  atomically with fsync. The checkpoint contains a schema version, a tag for
  the bot and owner, the WeChat cursor, message hashes and claim timestamps.
  It contains no message bodies, contexts or credentials. Treat the
  runtime directory as private. The checkpoint has no additional encryption.
- **Desktop history**: `tasks.json` holds up to 50 task references, labels,
  IDs, times and states. `shortcuts.json` holds up to 12 saved instructions,
  targets and optional schedules. Files use authenticated encryption with a
  key derived locally from the Keychain token and pairing. Forgetting a
  pairing deletes both. Anyone with the token and local state may read them.
  Only recent references from the same grant are restored. Running a saved
  task still requires current access. No answers, approval codes or queued
  requests are restored. Do not put secrets in shortcut text.
- **Incoming files and voice**: downloads require a matching owner reply
  within two minutes. One supported file is analyzed in a fresh, tool-free
  session. The app does not save it. Images can contain sensitive data.
  Voice transcripts require a separate confirmation and inherit the target
  chat's permissions. A transcript cannot approve a command or change chats.
- **One consumer**: an exclusive lock in `~/.wx2gpt/locks/` allows one wx2gpt
  consumer per WeChat binding across all config directories, including
  the share command and live diagnostic tool. A separate `gateway.lock`
  also prevents two gateways from sharing a runtime directory. **Stop OpenClaw's own
  WeChat channel while wx2gpt runs.** wx2gpt cannot detect another kind of
  consumer, and two consumers would split messages.
- **Terminal output** uses fixed status labels. Inventory can display local
  thread details. A share prints a short-lived receive code. Do not log
  or forward that code. File arguments may appear in shell history.
- **Replies**: every outgoing text is filtered. Bodies that look like they
  contain credentials are withheld entirely: PEM blocks, `Bearer` tokens,
  `key: value` / `key = value` secrets, cookies, credentials in URL user info or queries, and known
  key prefixes such as `sk-` or `ghp_`, even inside other text. Chinese
  labels count too: `密码`, `验证码`, `令牌` and similar followed by `：` or
  `=` and a value with at least four letters, digits or symbols, including
  full-width ones (`验证码：１２３４５６`); a plain status such as `密码错误` or
  `密码：已重置` is kept. Webhook and signed-storage addresses are withheld.
  Remaining local paths, UUIDs and long opaque strings are redacted; a path
  written straight after Chinese text is found, and Chinese folder and file
  names after it are masked with it. The whole text is screened before
  Markdown is removed and before it is shortened (answers to 1200
  characters, with a note to read the rest in Codex or Dot). This filter is best effort and does not
  guarantee that nothing sensitive is sent. Keep `allow_text_reply` off
  unless you need it.

## Access while connected

- The default chat's level (This Mac, Follow Codex, Workspace or Read only)
  is chosen on the Mac and saved per pairing with the time it was chosen; no
  phone message can change it. A message written at or before that time is
  refused before it is read as a command. The worker is pinned to the exact
  pairing and level it started with and stops when either changes. A tools
  level without a valid time counts as read only. wx2gpt refuses every
  Codex server request, except the opt-in command approvals described in
  [Changes, files and approvals](#changes-files-and-approvals).

- The worker checks the binding and the grant, including its end date and
  reply mode, when a request is accepted, again right before each write to
  Codex (after any slow read), and again before a result is sent back. A
  result for a grant that ended or was narrowed is not sent.
- When the worker starts it records a revision of the binding, all grants and
  the Dot consent. If the saved settings change while it runs, it stops
  sending anything, including menus and status, and asks for a reconnect on
  the Mac. A grant that reaches its end date on its own is removed from every
  phone list, recent and favorite at the next message.
- The last check before each write to Codex runs after every slow read:
  first the Codex side (the signed-in account and workspace for a single
  chat; the account, the project and its folder for a project), then the
  saved settings (revision, binding, pause and this grant). Late answers
  are shown only if the Codex side still checks out; otherwise the result
  is held back with a note that it could not be verified, never shown as
  status only. This narrows the window to one call; it is
  not an atomic guarantee on the Codex side.
- Lists and menus read the saved settings once per message for display;
  anything that writes still reads them fresh.
- Reads of the Codex thread index are bounded in total, not per page: a
  single-thread check, a name search and one batch of a project list each
  wait at most 20 seconds, with every page given only the time left. A check
  that runs out of time fails closed; a search or list that runs out says it
  is incomplete. Codex task durations are not limited by this.
- `暂停` from the phone is saved under the settings lock, for exactly the
  pairing the worker started with (checked after any wait for the lock, so
  an older worker never pauses a newer pairing), before the phone is told
  it worked; only then does it hold in memory as well as on disk. Until **Resume forwarding** is clicked on the
  Mac, no new request, Dot message or result body is sent; running tasks
  report only their state. Reconnects, restarts and crashes keep it. If it
  cannot be saved, the pause still holds in memory, the phone is told, the
  worker stops and is not restarted automatically, and the Mac retries the
  save once and shows a warning if that fails too. Resume never clears a
  pause that has not been saved.
- Navigation that fails, a menu choice in the same batch as its menu, a
  number for an expired or replaced menu and an unconfirmed switch all leave
  forwarding paused rather than guessing where text should go.

## Local notifications

Off by default, off for profiles from earlier versions and reset by every new
pairing. When on, any process running as your macOS user can send a short text
to the single paired owner with `wx2gpt notify --stdin`.

- **Local only**: the worker serves `notify.sock` (0600, in the 0700 desktop
  directory) only while it runs. Both sides check that the peer is the same
  user. There is no network listener, daemon, Slack credential or other
  endpoint. Requests are bounded, time out, and must be complete lines.
- **No targeting**: input is stdin text and an optional short label. There is
  no recipient, address, URL, file or command input.
- **Fail closed**: control, escape, invisible and direction-changing
  characters are refused. Text that looks like a credential, a link of any
  kind, a webhook host, a signed link, a local path, a UUID or a mail-like
  identifier is refused rather than redacted. This is best effort and cannot
  guarantee that nothing sensitive is sent.
- **Rechecked**: the worker filters again and rechecks the saved switch and
  that the pairing is exactly the one the worker started with (bot, owner,
  pairing time, server and default chat level) before every check and send,
  so turning it off, forgetting or re-pairing, even by the same owner,
  takes effect for the next request. Policy and quiet-hour changes apply
  live.
- **At most once**: duplicates within 10 minutes, sends within 15 s of the
  previous one and sends over the hourly cap (10 by default, 1–20) are
  suppressed. These limits are kept in memory by each running worker. Each
  submission is sent at most once, never retried, and an unclear result is
  reported as unknown (exit 6). These messages carry no reply context; the server accepting one
  does not prove it was shown.
- Output, logs and process arguments omit the body. The limiter keeps only
  hashes. Up to eight filtered alerts are held in memory for two minutes
  for one-time, owner-confirmed analysis. Only that explicit response sends
  the alert to an isolated Codex session without tools. No alert goes to
  Dot or switches the selected chat.

## Shared projects

A project grant is a standing permission for every conversation in that
project, including future ones. It is opt-in, reviewed on the Mac with the
exact folder, and pinned to the project id, one canonical local folder,
the paired WeChat owner and a hash of the Codex account and workspace.
Projects with several, remote, moved, nested or overlapping folders are
refused. Every use (listing, searching, history, sending, creating and
renaming) rechecks the account, `project/read` and that no other project's
folder equals, contains or sits inside this one; otherwise nothing is
listed or written. It also checks that the conversation is a direct,
local, non-archived, non-sub-agent conversation of that project and
folder. A conversation without a project id is therefore only ever
attributed to a folder that belongs to exactly one project.
A project never widens the reply mode of an individual grant for the same
conversation.

The phone sees only filtered titles (no paths, ids or previews). Numbered
choices are bound to the ids shown in a delivered menu, expire after 5
minutes and fail closed. New conversations are started with a read-only
sandbox, approval policy `never` and `ephemeral: false`, and the response is
checked before the first turn. If `thread/start` fails with a definite
Codex error, nothing was created. If the connection fails or the reply
cannot be read, a conversation may exist: the phone is told to check Codex
first, the first message is not sent and nothing is retried. Existing
conversations get one `thread/queue/add`. Approvals in shared conversations
are never answered from WeChat, and there is no remote deletion, resume or
retry.

Timing preferences never widen access. An idle-expired selection is final:
later requests, results, status checks or clock changes do not revive it,
and the next plain message is refused rather than sent elsewhere. It is
offered back only after a fresh grant check shows a turn that started no
later than the idle deadline and was running then. Queue checks compare
only our `clientUserMessageId`; submission payloads are not read.

## Changes, files and approvals

All three are off by default and turned on only on the Mac.

- **Answer + files** is a per-grant reply level and the only opt-in for
  files. It needs a reviewed grant. New grants from the Mac default to
  **Status + answer**; existing grants, reshares and CLI defaults are never
  changed silently. Choosing **Status only** turns files off for good. A narrower grant
  for the same conversation that has it off wins. Changing it reconnects
  the worker.
- `变更` / `diff` sends the file changes Codex reported for one task's own
  turn (matched by its `clientUserMessageId`), never the working tree. Paths
  are made relative to the project. A change outside the project, to a
  credentials file (`.env`, private keys), with a personal path, that looks
  like a credential, over 1 MB or over 200 files is refused whole, not cut
  or redacted.
- `验收` / `deliver` gives the task a fresh `0700` folder with a random name
  under `<project>/.wx2gpt-deliver/`. The project path is opened one
  component at a time without following links. Files are read only through
  that folder's descriptor, without following links, and must be plain
  files of this user with one link, created after the folder, with an
  allowed name and matching content, within the size and count limits.
  Text must pass the same checks as diffs. PDFs and images are not
  inspected. Cleanup removes only files it verified, never recursively, and
  leaves a shared folder it did not create.
- Before each file goes out, wx2gpt rechecks the saved access (pairing,
  grant, pause, revision) and the Codex account or project: before the
  upload ticket, between the ticket and the CDN transfer, and before the
  message that delivers it. Nothing is retried.
- **Approve on the phone** applies only to the default chat in Follow
  Codex. It is cleared on leaving Follow Codex, on a new pairing and on
  Forget Pairing. Only `item/commandExecution/requestApproval` for the
  running turn is held, and only if it is a local command in the chat's
  folder with nothing more to grant (no network context, no additional
  permissions) and offers a plain one-time `accept`. The command must be
  short enough to show whole, with no control, bidi or invisible
  characters, no likely credential and no personal path. It is shown
  exactly, with a one-time code, and answered only by a later message with
  that code within 5 minutes. The answer is `accept` or `cancel`/`decline`,
  never a session-wide permission or an execpolicy amendment. A timeout, a
  pause, changed access, an unconfirmed prompt, a closed session, the end of
  the turn, `serverRequest/resolved` or a stop declines it.

## One-time sharing

Only a local operator can select files. A random challenge binds a single
in-memory offer to a fresh direct message from the configured owner. An
unmatched request cannot trigger uploads. Sharing uses the same binding
lock as the gateway and does not persist incoming context, file contents,
or a new polling cursor. It consumes no Codex or Dot permissions.

The media CDN receives a scoped upload URL and encrypted bytes. It never
receives the bot bearer token. The iLink service receives the media key,
content hash, size and recipient as required by the protocol. Treat the
service as a recipient of the original data. The transport does not
provide end-to-end secrecy from WeChat. Binary files and their metadata
are sent as selected and are not inspected for secrets. Review them first.

## Gateway delivery semantics (at-most-once)

The inbound queue holds up to 64 messages and applies backpressure when full.
There is no database dependency or durable job queue. The gateway keeps up to
4,096 claim hashes. Expired hashes are pruned on writes and live hashes
cannot be evicted to make room.

Before upgrading from 0.2.x, stop all consumers. Version 1 checkpoints only
identify the bot. Confirm the CLI owner before starting. The first successful
checkpoint write upgrades the file to version 2 and binds it to the bot and
owner together. The offline `check` command leaves the file unchanged.
Older versions cannot read this format. A different owner needs a fresh CLI
directory and a fresh grant review. Do not delete or replace the live checkpoint.

Each accepted message is durably claimed, together with the advanced cursor,
**before** any side effect. Duplicates and replays are refused. Nothing is
retried: if a Codex submission or WeChat send has no clear acknowledgement,
wx2gpt reports "unknown/uncertain" and stops there.

On stop (Ctrl-C) or crash, in-flight requests are abandoned and **not
replayed** on restart. Claimed messages that were not yet handled are lost,
and wx2gpt keeps no copy of message text. Messages sent while wx2gpt was not
running are never executed later. A request queued into an existing
conversation may still run in the desktop app after wx2gpt stops; check
Codex.

A malformed poll response does not advance the cursor. If a binding is
rejected or a checkpoint write fails, the dispatcher stops accepting buffered
work. A submission already made to Codex may continue there.

If the dedup table is full of live entries, extra inputs are rejected
(`INTAKE_REJECTED`) to preserve existing claims.

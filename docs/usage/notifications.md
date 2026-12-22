# Local notifications (macOS)

Scripts and apps on your Mac can send a short text to your own paired WeChat:

```sh
printf 'Nightly backup finished\n' | /Applications/wx2gpt.app/Contents/MacOS/wx2gpt notify --stdin --source Backup
```

The message shows the source and notification type on the first line, followed by your text.

## Turning it on

**Settings → Notifications → Local notifications** is off by default. It stays off for
existing profiles and is reset to off by every new pairing. Turning it on asks
for consent:

- Any process running as your macOS user can then send a short, filtered text
  to the paired WeChat, even if you have not chatted recently.
- Turning it off takes effect for the next request. Neither direction restarts
  the connection or interrupts phone work.

It only works while wx2gpt runs and is paired. There is no network listener,
no startup daemon, no Slack connection and no stored credential beyond the
existing pairing. Notifications do not switch chats. For `--kind alert`, reply `investigate CODE`
(`排查 CODE`) within two minutes for an optional analysis of the filtered text
in a separate Codex chat without tools. No notification goes to Dot. The
phone cannot issue local notification commands.

## Command

```text
wx2gpt notify --stdin [--source LABEL] [--kind info|alert|recovered] [--fields] [--dry-run]
wx2gpt notify --check
```

- The text comes from stdin only. There is no address, URL, file, command or
  recipient option: the message always goes to the single paired owner.
- `--source` is an optional short label of up to 24 characters: ASCII letters
  and digits, Han characters (for example `备份`), single spaces and `- _ .`,
  starting with a letter. It is shown on the first line; without it the
  line says `本机` (`This Mac`).
- `--kind` is `info` (default), `alert` or `recovered`. It sets the state
  word on the first line (`通知`, `告警`, `已恢复`) and decides whether quiet
  hours hold the notification back.
- `--fields` switches stdin to a strict template (see below): nothing
  free-form is sent.
- `--check` asks the running app whether notifications are available. It
  reads and sends nothing.
- `--dry-run` checks the text and reports availability separately. It sends
  nothing and never prints the text.

Output is one fixed status word on stdout (success) or stderr. It never
contains the text, the source or any identifier.

| Exit | Meaning | What to do |
| --- | --- | --- |
| 0 | Accepted by the WeChat server, or check passed. Acceptance is not proof that the message was shown. | Nothing. |
| 2 | Usage error or unusable input: empty, larger than 4 KiB, not UTF-8, control or escape characters, invisible or direction-changing characters, bad `--source`, or `--fields` input that is not exactly the template. | Fix the caller. |
| 3 | Refused: the text may contain a credential, link, path or identifier. | Send a summary without it. |
| 4 | Unavailable: not paired, notifications off, or wx2gpt not running. The message says which. | Turn it on or start wx2gpt. |
| 5 | Suppressed: the same text within 10 minutes, less than 15 s since the last one, over the hourly limit, or not an alert during quiet hours. Nothing was sent. | Wait; do not loop. |
| 6 | Unknown: the request reached wx2gpt but the result is unclear. It may have been sent. | **Do not retry.** |
| 7 | Failed: WeChat rejected the send. | Check the connection; a later, different text may work. |

## What is sent

A notification reads like every other wx2gpt message: the source and a
state on the first line, a blank line, then the text.

```text
备份　告警

最近一次备份失败。
```

- The first non-empty line is the title, cut at 80 characters. Up to seven
  more lines follow, each cut at 160 characters. Longer input keeps six of
  them and ends with a `…` line, so a notification has at most eight lines.
  Blank lines are collapsed; tabs become spaces; Windows and Unicode line
  separators become line breaks. Emoji presentation selectors (as in ⚠️) are
  removed; other invisible characters are refused.
- Input that looks like it could hold a secret is **refused, not redacted**:
  key prefixes and token-like strings, `key=value` or `Authorization`
  patterns, private keys, any `://` link, `www.` addresses, Slack webhook
  hosts, signed-link parameters, local paths, UUIDs and mail-like
  identifiers. Also refused, in English, Simplified and Traditional Chinese:
  - credential words with a value, in prose ("the password is …",
    `密码是 …`, `PIN 4711`) or assigned (`Password: …`, `{"密码": "…"}`,
    `DB_PASS=…`, `api.key: …`), whatever the value's length or script;
  - verification codes after words such as "your code is", "OTP",
    `验证码` or `驗證碼`, however the digits are spaced, quoted, punctuated,
    written full-width or split over lines;
  - network addresses: IPv4 and IPv6 addresses, `host:port`, `host/path`
    (as in `example.invalid/path`), `localhost` and private host names
    (`.local`, `.internal`, `.lan`, `.corp`, `.home`, `.invalid`).

  Full-width letters and curly or corner quotes are normalised first, and
  line breaks do not split a match. Ordinary status text such as error
  rates, counts, latencies, versions, times, `密码错误` or "Password reset
  successful" still goes through. These checks are best effort. They reduce
  the risk of leaking something by accident; they cannot guarantee it. Only
  send summaries you would be comfortable reading on your phone. `--dry-run`
  and the worker apply exactly the same checks.
- The worker checks the text again, then rechecks the saved switch and that
  the pairing is exactly the one the worker started with (bot, owner,
  pairing time, server and default chat level; a re-pair by the same owner
  counts as a change), then applies the duplicate and
  rate limits, then sends once without a reply context. Sends are never
  retried. Delivery without a recent chat is not guaranteed by the server.
- Repeats of the same text within 10 minutes are not sent; the next time it
  is sent, one line says how many times it came in between.
- Bodies are never logged or stored. The limiter keeps only hashes and times
  in memory, so limits hold across separate `notify` invocations until
  wx2gpt stops.

## Strict template (`--fields`)

For monitors, `--fields` accepts only these lines on stdin, each at most
once, and nothing else:

```text
service=payments      required: a short plain label, as for --source
severity=error        required: info, warning, error or critical
code=E5003            optional: 1-16 of A-Z 0-9 _ -; digits alone at most 3 (e.g. 503)
count=12              optional: a whole number up to 1000000
```

It sends one line, here `payments: error E5003 ×12`, which still goes
through every check above. Anything else (another field, a repeated field,
lower-case or long numeric codes, free text) exits with 2 and sends nothing:

```sh
printf 'service=payments\nseverity=error\ncode=E5003\ncount=12\n' |
  /Applications/wx2gpt.app/Contents/MacOS/wx2gpt notify --stdin --fields --source Monitor --kind alert
```

## Quiet hours and the hourly limit

**Settings → Notification limits → Edit** sets both, with a labeled menu for each. Quiet hours are off
by default; choose 22:00–07:00, 23:00–08:00 or 21:00–09:00. During quiet
hours only `--kind alert` is sent; other kinds exit with 5 and are not
queued for later. If the Mac clock cannot be read, quiet hours count as
active. The hourly limit is 10 by default and can be set from 1 to 20. Both
take effect for the next notification without reconnecting.

## Recipe: a monitor job

Have your job write a sanitized one-line summary, then branch on the exit
status:

```sh
#!/bin/sh
WX=/Applications/wx2gpt.app/Contents/MacOS/wx2gpt
summary="Disk check: 12% free on the backup volume"
printf '%s\n' "$summary" | "$WX" notify --stdin --source Monitor
case $? in
  0) : ;;                       # accepted
  4|5) : ;;                     # unavailable or suppressed: try at the next run
  6) echo "notification state unknown; not retrying" >&2 ;;
  *) echo "notification not sent" >&2 ;;
esac
```

Test first with `--dry-run`. In Settings, **Test from Terminal → Copy Example**
copies a dry run with a sample text.

## How it works

The app's worker opens `~/.wx2gpt/desktop/notify.sock` while it runs. The
socket is mode 0600 in the 0700 desktop directory, and both sides check that
the peer is the same macOS user. Requests are one bounded JSON line. A
connection that stops mid-message is not answered. At most two connections are
served at a time, and sends are handled one at a time. See
[architecture](../architecture.md) and [security](../security.md).

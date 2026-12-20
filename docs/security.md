# Security and delivery

There is no network listener. wx2gpt sends WeChat API requests only to
the fixed iLink endpoint (ilinkai.weixin.qq.com). Explicit media sharing
also uploads encrypted objects to novac2c.cdn.weixin.qq.com. Codex is a separate
program and uses its own model service and network, plus whatever tools the
conversation allows. wx2gpt does not control or limit that traffic.

## Privacy and safety

The following controls reduce risk. Review each grant before enabling it.

- **Credentials**: OpenClaw account files are read-only. They must be private
  regular files with one link, under private directories. wx2gpt uses the
  token only in the HTTPS `Authorization` header (TLS verified, no proxies,
  no redirects, no automatic retries, bounded responses). wx2gpt does not
  store or log it, or pass it to child processes. The desktop app keeps its
  own token only in the Keychain and reads no OpenClaw files. The QR code,
  verification code and raw pairing errors are never logged.
- **Same-user trust**: any process running as your user can already read
  these files and use the Dot socket. wx2gpt does not protect against your
  own account being compromised.
- **Children**: Codex runs from the fixed bundled path
  `/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`. There is
  no shell and stderr is discarded. The environment is reduced to a small
  allowlist (`HOME`, `USER`, `LOGNAME`, `CODEX_HOME`, `TMPDIR`, locale) plus a
  system `PATH`. Server tool and approval requests are always refused.
- **Storage**: `DIR` must be 0700 and owned by you. Files are 0600 regular
  files with one link (symlinks and hard links are refused) and are written
  atomically with fsync. `state.json` holds only an account tag, the WeChat
  cursor and message-claim hashes: no text, contexts or tokens.
- **One consumer**: an exclusive lock in `~/.wx2gpt/locks/` allows one wx2gpt
  consumer per WeChat binding, across all config dirs. **Stop OpenClaw's own
  WeChat channel while wx2gpt runs.** wx2gpt cannot detect another kind of
  consumer, and two consumers would split messages.
- **Terminal output** uses fixed status labels. Inventory can display local
  thread details. A share prints a short-lived receive code. Do not log
  or forward that code. File arguments may appear in shell history.
- **Replies**: every outgoing text is filtered. Bodies that look like they
  contain credentials are withheld entirely: PEM blocks, `Bearer` tokens,
  `key: value` / `key = value` secrets, cookies, credentials in URL user info or queries, and known
  key prefixes such as `sk-` or `ghp_`, even inside other text. Remaining
  local paths, UUIDs and long opaque strings are redacted, and replies are
  capped at 1500 characters. This filter is best effort and does not
  guarantee that nothing sensitive is sent. Keep `allow_text_reply` off
  unless you need it.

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

If the dedup table is full of live entries, extra inputs are rejected
(`INTAKE_REJECTED`) to preserve existing claims.

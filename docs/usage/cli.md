# Command-line interface

The foreground gateway reads an existing OpenClaw binding. Stop other
consumers of that binding before starting it. For direct QR pairing, use
the [desktop app](desktop.md). The two modes have separate configuration
and state directories.

```sh
wx2gpt                   # start the Mac app (macOS)
wx2gpt init DIR          # create a NEW private (0700) runtime dir with an empty config
wx2gpt check DIR         # offline: validate DIR, config.json, binding files and state
wx2gpt share --desktop --live FILE...   # one-time transfer from a paired desktop profile
wx2gpt share --legacy --live FILE...    # one-time transfer from the original binding
wx2gpt inventory         # local only: list non-archived Codex conversations
wx2gpt run DIR --live    # run the gateway (explicit foreground polling)
wx2gpt dot-mcp DIR       # stdio MCP server for a local Dot agent (gateway must run)
wx2gpt notify --stdin [--source LABEL] [--dry-run]   # opt-in: one filtered text to your WeChat
wx2gpt notify --check    # local only: are notifications available now?
```

`notify` needs the Mac app running with **Local notifications** on. See
[local notifications](notifications.md) for limits and exit codes.

`inventory` prints thread id, cwd and thread name on your terminal only, to
help you fill in `config.json`. Nothing from it is sent anywhere.

See [Send to your WeChat](share.md) for accepted formats, file permissions and delivery limits.

## Configuration

`DIR/config.json` must be a private (0600) regular file. Unknown keys are
rejected. Keep `DIR` short, for example `~/.wx2gpt/run`. With Dot enabled,
the socket path `DIR/dot.sock` must fit the macOS Unix socket path limit
(about 100 bytes). Example (no real data):

```json
{
  "version": 1,
  "dot_enabled": false,
  "routes": [
    {
      "alias": "notes",
      "mode": "managed",
      "cwd": "/Users/you/projects/notes",
      "allow_text_reply": true
    },
    {
      "alias": "web",
      "mode": "existing",
      "cwd": "/Users/you/projects/web",
      "thread_id": "01234567-89ab-7cde-8f01-23456789abcd",
      "allow_existing_permissions": true,
      "allow_text_reply": false
    }
  ]
}
```

| Field | Meaning |
| --- | --- |
| `alias` | 1-16 chars `[a-z0-9_-]`, starting with a letter, unique. The only name used in WeChat. |
| `mode` | `managed` or `existing`. |
| `cwd` | Existing absolute canonical directory (no symlinks or `..`). |
| `thread_id` | `existing` only: lowercase canonical UUID of a local, non-archived conversation, unique. |
| `allow_existing_permissions` | `existing` only, must be `true`: explicit opt-in (see below). |
| `allow_text_reply` | Default `false`: reply with status only. `true`: also send the filtered final answer. |
| `dot_enabled` | Default `false`. Enables `/dot` and the local Dot socket. |

In the CLI gateway there is no default route and no fallback. Targets come
only from this file (or, in the desktop app, from local grants), never from
WeChat text, paths or raw ids.

### Route modes

- **managed**: wx2gpt starts its own `codex app-server` child per route (on
  first use) and an ephemeral thread. It requests `sandbox: read-only`,
  `approvalPolicy: never`, no environments, isolated dynamic tools and
  text-only instructions. Before any turn starts, the response must echo
  back:
  - `thread.ephemeral: true`
  - the same `cwd`
  - `sandbox.type: "readOnly"`
  - `approvalPolicy: "never"`

  These are Codex's own settings. wx2gpt checks that Codex reports them but
  cannot enforce them. The same thread is reused while the child lives. If
  a turn start has an unknown outcome or a turn times out, wx2gpt closes that
  session so a later `/ask` cannot merge into an untracked turn. The next
  `/ask` starts a fresh session. Each turn gets a short random code that
  `/steer` and `/stop` must quote.
- **existing**: sends your text to one of your existing desktop Codex
  conversations by queueing it (`thread/queue/add`, once, with a fresh
  `clientUserMessageId`). The result is correlated strictly by that id.
  **The conversation runs with its own original permissions, sandbox and
  tools, whatever they are.** That is why `allow_existing_permissions: true`
  is required. wx2gpt never resumes, starts, steers or stops existing
  conversations.

See [WeChat commands](commands.md) and [local Dot setup](dot.md).

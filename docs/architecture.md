# Code map

[main.rs](../src/main.rs) calls the shared [library](../src/lib.rs) entry point in [cli.rs](../src/cli.rs). With no arguments on
macOS, the Mac app (a regular Dock app with a menu bar item) supervises a
separate worker. The foreground CLI and the worker both call
[gateway/runtime.rs](../src/gateway/runtime.rs) with a validated
configuration. Only the worker reads the desktop token for polling. The app
handles saving and forgetting that token.

The [macOS app](../src/desktop/macos/) is grouped by feature:

| Folder | Holds |
| --- | --- |
| [mod.rs](../src/desktop/macos/mod.rs) | The controller: app and window delegate, actions, worker supervision, launch. |
| [app/](../src/desktop/macos/app/) | Main and status menus, the status item, and [startup checks](../src/desktop/macos/app/readiness.rs) of the local Codex account without a model prompt. |
| [window/](../src/desktop/macos/window/) | The resizable window. [layout.rs](../src/desktop/macos/window/layout.rs) is pure frame math with tests; [sidebar.rs](../src/desktop/macos/window/sidebar.rs), [controls.rs](../src/desktop/macos/window/controls.rs) and [pages/](../src/desktop/macos/window/pages/) (conversations, Dot, settings, guide) draw from a cached snapshot, so a resize does no I/O. |
| [access/](../src/desktop/macos/access/) | The searchable [picker](../src/desktop/macos/access/picker/), conversation grants and revocation, and the [project picker](../src/desktop/macos/access/project_picker.rs) with its review. |
| [pairing/](../src/desktop/macos/pairing/) | The QR pairing window and in-memory QR image. |
| [dot/](../src/desktop/macos/dot/) | The guided Dot setup: its per-tick state, the page's actions and the transient clipboard copy. The steps come from the pure [dot_setup](../src/desktop/dot_setup/) model. |
| [placement/](../src/desktop/macos/placement/) | Centres every sheet, picker and the QR window over the app window, kept on the visible part of its display; the frame math is pure and tested. |
| [settings/](../src/desktop/macos/settings/) | The conversation timing dialog and the login item. |
| [localization.rs](../src/desktop/macos/localization.rs), [notifications.rs](../src/desktop/macos/notifications.rs) | Chinese and English strings; the notification switch. |

Only authorized titles and paths appear in the conversation list. Access decisions use the original thread ID and directory.

## Follow a message

1. [WeChat](../src/wechat/) separates QR pairing, the account, the HTTP
   client, inbound validation and persistent checkpoints. The gateway
   [poller](../src/gateway/polling.rs) verifies the sender and claims the
   message together with the next cursor before handing off any work.
2. [Commands](../src/gateway/commands.rs) parses owner messages.
   [Dispatch](../src/gateway/dispatch.rs) resolves the selected route and
   checks whether it can accept a request. Each route owns its busy flag,
   managed session and active turn in [gateway/mod.rs](../src/gateway/mod.rs).
3. The destination determines how the response is matched.

   | Destination | Submission and response |
   | --- | --- |
   | [Existing](../src/gateway/routes/existing.rs) | Verify the thread (a single local chat) and its entry in the local index, then the pinned Codex account as the last read, queue once, then match the client message ID in turn history. |
   | [Managed](../src/gateway/routes/managed.rs) | Verify an isolated ephemeral session, then track events for the exact thread and turn. Turn codes guard steering and interruption. |
   | [Project](../src/gateway/routes/project.rs) | Check the thread's membership, then (last) the Codex account and the project's single, non-overlapping folder, then queue once (existing) or `thread/start` read-only, recheck, and `turn/start` (new). [search.rs](../src/gateway/routes/search.rs) finds older conversations by title within a time budget. |
   | [Dot events](../src/dot/events/) | Opt-in desktop Dot. A verified webhook subscription receives one signed `wx.requested` event per `/dot`; one `wx_reply` answers it. |
   | [Local Dot](../src/dot/) | The optional CLI bridge keeps requests in memory. Its local socket and MCP adapter allow one answer per fetched request. |

   Plain words and numbers go through the phone layer first:

   | Piece | Role |
   | --- | --- |
   | [intake.rs](../src/gateway/intake.rs) | Numbers each received batch. A choice only counts for text from a later batch, written after its menu was confirmed. |
   | [phone/intent.rs](../src/gateway/phone/intent.rs) | The Chinese and English word list (`切换`, `只问`, `原文：` …). |
   | [phone/state.rs](../src/gateway/phone/state.rs) | Selection, pause, menus, one-message forms, recents, favorites and the hold after a late result. Pure, with wall and monotonic timestamps and no I/O. |
   | [phone/numbering.rs](../src/gateway/phone/numbering.rs), [catalog.rs](../src/gateway/phone/catalog.rs) | Numbers never reused across overlapping menus; name search. |
   | [phone/nav.rs](../src/gateway/phone/nav.rs) | Offering, choosing, switching and refusing. A failed navigation pauses. |
   | [words.rs](../src/gateway/phone/words.rs), [lists.rs](../src/gateway/phone/lists.rs), [edits.rs](../src/gateway/phone/edits.rs), [reports.rs](../src/gateway/phone/reports.rs), [forms.rs](../src/gateway/phone/forms.rs), [views.rs](../src/gateway/phone/views.rs) | One file per kind of action: words, lists and pages, new and rename, tasks and today, one-message inputs, and the texts. |
   | [copy/](../src/gateway/copy/) | The one formatter for every phone message: source and state, blank line, result, one next step. Answers are screened before they are shortened. |
   | [tasks/](../src/gateway/tasks/) | Bounded task book and encrypted restart journal. Only task references are restored. |
   | [actions/](../src/gateway/actions/) | Owner-confirmed shortcuts, scheduled dispatch, transcripts and tool-free reviews. |
   | [storage.rs](../src/gateway/storage.rs) | Pairing-bound, authenticated storage for the task journal and shortcuts. |
   | [forward.rs](../src/gateway/forward.rs), [dot_link.rs](../src/gateway/dot_link.rs), [health.rs](../src/gateway/health.rs) | Sending text and results, Dot, and `检查` / `暂停`. |
   | [results/](../src/gateway/results/) | `变更` / `diff` (a task's reported changes as a `.diff`) and `验收` / `deliver` (the per-task export folder in [export.rs](../src/gateway/results/export.rs)), gated by the per-grant opt-in before every send. |
   | [approvals.rs](../src/gateway/approvals.rs) | Opt-in command approvals for the default chat in Follow Codex: prompt, one-time code, and declining on any change. |

   [ports.rs](../src/gateway/ports.rs) is the seam for tests: the outbox,
   the Codex runner and `Access`, which rechecks the binding and each grant
   (end date and reply mode) live, saves a phone pause and reports a saved
   one. `Access::view` reads the saved settings once for a whole list or
   menu; single decisions read fresh. The worker remembers an access
   revision when it starts; if the saved settings change, it stops all
   sends and reports `access-changed`. Every write to Codex passes
   `write_gate` right before it, after any blocking read (revision,
   binding, saved and in-memory pause, this grant). On the desktop,
   [ProfileStore::update](../src/desktop/profile/mod.rs) is the one
   writer of desktop.json: a file lock, then load, change and save, so
   concurrent changes never overwrite each other.
   [tests/](../src/gateway/tests/) runs whole phone conversations against
   fakes.
4. [Codex](../src/codex/) owns the process connection, inventory, protocol
   checks and turn correlation. [projects.rs](../src/codex/projects.rs)
   parses projects, the account tag and project thread scope.
   [changes.rs](../src/codex/changes.rs) turns one turn's `fileChange` items
   into a diff, and [approvals.rs](../src/codex/approvals.rs) checks a held
   command approval. Route policy stays in the gateway.
5. [Redaction](../src/redaction.rs) filters answers that the route allows
   through. The WeChat client replies in the original message context.
   A failed or uncertain submission is never automatically resubmitted.

## Queues and recovery

The [polling thread](../src/gateway/polling.rs) hands validated messages to
the dispatcher over a bounded Rust channel with 64 slots. Each route admits
one active bridge request. Existing conversations use the Codex queue.
The local Dot adapter keeps at most four pending requests in arrival order.

[Checkpoints](../src/wechat/checkpoint.rs) store the cursor and recent
message hashes in one private JSON file. An in-memory hash index makes
duplicate checks independent of queue length. See [delivery semantics](security.md#gateway-delivery-semantics-at-most-once)
for interruption and upgrade behavior.

## Local notifications

[notify/](../src/notify/) is opt-in and separate from phone routing. The CLI
([cli.rs](../src/notify/cli.rs)) reads stdin, optionally composes the
[strict template](../src/notify/fields.rs), runs the
[filter](../src/notify/message.rs) (with the stricter notification rules in
[screen.rs](../src/notify/screen.rs)) and talks to the worker over the
owner-only socket in [service.rs](../src/notify/service.rs), using the line
framing in [platform/ipc.rs](../src/platform/ipc.rs) shared with Dot. The
worker filters again, rechecks the saved opt-in for the bot and owner it
actually uses, applies the [limiter](../src/notify/limits.rs) and sends once
with `Client::send_notification`. Daily task results also use this transport
without a reply context. Only the paired owner's explicit confirmation can
start an analysis of an alert.
Nothing reaches Codex, Dot or the phone state.

## One-time outbound transfers

The [share command](../src/share/mod.rs) snapshots the local files, then
uses the binding lock and the gateway's owner and freshness checks. Each
offer lives in one process. An exact response consumes it before the first
upload. The [media module](../src/wechat/media/) validates supported
containers, constructs the typed item and handles the CDN upload. Both
text and media use the same owner-bound send function. A server response
does not attest that a phone displayed or played the item.

## Where to change behavior

| Change | Start here | Check alongside it |
| --- | --- | --- |
| Add a chat command | [Grammar](../src/gateway/commands.rs) and [dispatch](../src/gateway/dispatch.rs) | [Command guide](usage/commands.md) and route selection tests |
| Adjust grant policy | [Owner grants](../src/desktop/profile/grants.rs) | [Worker setup](../src/desktop/profile/mod.rs) and [CLI validation](../src/gateway/config.rs) |
| Change timing or request following | [Timing](../src/gateway/timing.rs) and [phone state](../src/gateway/phone/mod.rs) | Idle, expiry and `Follow` tests, [Mac timing dialog](../src/desktop/macos/settings/timing.rs) |
| Change phone words or menus | [Words](../src/gateway/phone/intent.rs), [state](../src/gateway/phone/state.rs) and the action files beside it | [Command guide](usage/commands.md), [phone state tests](../src/gateway/phone/tests.rs) and [flow tests](../src/gateway/tests/flows.rs) |
| Change phone wording | [copy/](../src/gateway/copy/) and [phone/views.rs](../src/gateway/phone/views.rs) | [Copy tests](../src/gateway/copy/tests.rs) and the Mac [guide page](../src/desktop/macos/window/pages/guide.rs) |
| Change local notifications | [Filter](../src/notify/message.rs), [screen](../src/notify/screen.rs), [template](../src/notify/fields.rs), [limits](../src/notify/limits.rs), [service](../src/notify/service.rs) | [Notifications guide](usage/notifications.md) and [notify tests](../src/notify/tests.rs) |
| Change Dot events | [Service](../src/dot/events/mod.rs), [webhook](../src/dot/events/webhook.rs), [MCP](../src/dot/events/mcp.rs) | [Dot guide](usage/dot.md) and events tests (fake transport) |
| Change the Dot setup steps or wording | [Steps](../src/desktop/dot_setup/mod.rs), [instructions](../src/desktop/dot_setup/instructions.rs), [page copy](../src/desktop/macos/window/pages/dot/copy.rs) | `dot_setup` tests and the [Dot guide](usage/dot.md) |
| Change the bundled connection helper | [tunnel/](../src/desktop/tunnel/) (input checks, helper verification, process, health, supervision) and [packaging](../packaging/macos/tunnel-client.sh) | Tunnel tests with stand-in helpers and a signed test bundle |
| Change a menu item, page or dialog | [AppKit controller and views](../src/desktop/macos/) | [Layout tests](../src/desktop/macos/window/layout.rs), [worker lifecycle](../src/desktop/worker.rs) and [desktop guide](usage/desktop.md) |
| Change login or credential storage | [Pairing](../src/wechat/pairing/mod.rs) and [Keychain](../src/desktop/keychain.rs) | [Profile tests](../src/desktop/profile/tests.rs) and [security](security.md) |
| Update disk or child-process rules | [Platform](../src/platform/) | File ownership, atomic writes and the child environment allowlist |
| Change the app bundle | [macOS packaging](../packaging/macos/) | Bundle identifier, version, resource list and signature |

## Development checks

Run the [build checks](../README.md#build) from the repository root. Unit
tests use local fixtures and do not require a paired account. Test files live
with the module they exercise. Keep real bindings and personal paths out of
fixtures.

[lib.rs](../src/lib.rs) preserves the small standalone routing API. The
desktop and CLI binary use the gateway dispatcher for live requests.

[ilink_probe](../tools/ilink_probe/) is a separate diagnostic binary. Its
Codex check accepts only dedicated fixture threads in the project directory
recorded at compile time. Rebuild it after moving the checkout. The probe shares the production WeChat client, binding lock, inbound
checks and Codex transport. Live runs require exclusive use of the binding. Packaging
builds only the main application.

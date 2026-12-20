# Code map

[main.rs](../src/main.rs) starts [cli.rs](../src/cli.rs). With no arguments on
macOS, the menu bar app supervises a separate worker. The foreground CLI and
the worker both call [gateway/runtime.rs](../src/gateway/runtime.rs) with a
validated configuration. Only the worker reads the desktop token for polling.
The menu bar app handles saving and forgetting that token.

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
   | [Existing](../src/gateway/existing.rs) | Verify the thread and project in the local index, queue once, then match the client message ID in turn history. |
   | [Managed](../src/gateway/managed.rs) | Verify an isolated ephemeral session, then track events for the exact thread and turn. Turn codes guard steering and interruption. |
   | [Local Dot](../src/dot/) | The optional CLI bridge keeps requests in memory. Its local socket and MCP adapter allow one answer per fetched request. |

4. [Codex](../src/codex/) owns the process connection, inventory, protocol
   checks and turn correlation. Route policy stays in the gateway.
5. [Redaction](../src/redaction.rs) filters answers that the route allows
   through. The WeChat client replies in the original message context.
   A failed or uncertain submission is never automatically resubmitted.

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
| Change a menu item or dialog | [AppKit controller and views](../src/desktop/macos/) | [Worker lifecycle](../src/desktop/worker.rs) and [desktop guide](usage/desktop.md) |
| Change login or credential storage | [Pairing](../src/wechat/pairing.rs) and [Keychain](../src/desktop/keychain.rs) | [Profile tests](../src/desktop/profile/tests.rs) and [security](security.md) |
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
recorded at compile time. Rebuild it after moving the checkout. Live probe
runs consume messages and require exclusive use of the binding. Packaging
builds only the main application.

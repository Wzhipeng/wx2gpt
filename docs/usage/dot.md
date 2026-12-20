# Local Dot integration

This is a request queue for a **local MCP client**. The menu bar app leaves Dot disabled. Scanning the desktop QR does not connect an existing cloud Dot or supply credentials to the CLI.

## Try a local request

1. Use an existing [CLI binding](cli.md). Stop the desktop gateway and any other consumer of the same bot. The CLI reads an existing OpenClaw account, without running OpenClaw.
2. Create a fresh directory once. Keep the path short for the Unix socket. Skip initialization if you already have a CLI configuration.

```sh
WX=/Applications/wx2gpt.app/Contents/MacOS/wx2gpt
DIR="$HOME/.wx2gpt-dot"
"$WX" init "$DIR"
```

3. Edit `config.json` inside that directory. Set `"dot_enabled": true` and keep existing routes. An empty `"routes": []` is valid for a Dot-only test. Leave the file private (0600). In the same shell, run the check, then start the foreground gateway if it passes.

```sh
"$WX" check "$DIR" && "$WX" run "$DIR" --live
```

4. Configure a trusted local MCP client to run the installed executable as a stdio server. Set the two arguments to `dot-mcp` and the full absolute directory path. Use the actual path, since clients may not expand shell variables.
5. Check that the CLI reports `dot=on`. With an empty route list, `/projects` reports no configured Codex routes even when Dot is enabled. Send `/dot Reply with READY` in the bot chat. Have the client call `wx_next`, take the returned request ID, then call `wx_reply` with that ID and the text `READY`. Look for the reply on the phone. The client must fetch each request. Starting the server alone does not produce an answer.

## Request lifecycle

With `dot_enabled: true`, `/dot TEXT` holds one request in memory with an
opaque random id. Requests expire after 10 minutes, at most 4 are pending,
and each can be answered once. The gateway serves them on `DIR/dot.sock`, an
owner-only Unix socket. Peer uid is checked and at most 4 connections are
served at a time.

The stdio server exposes two tools:

- `wx_next` takes no arguments and fetches the next pending request.
- `wx_reply {id, text}` answers a request you fetched, once.

There are no recipient or route parameters, and no access to Codex.
Unsolicited, duplicate or expired replies are rejected. A confirmed send means the API returned a message ID. Check the phone for actual receipt.

Any process running as your user can use this socket. Only run clients you trust. The adapter has no cloud endpoint, event subscription or hosted Dot account login. Keep the socket local.

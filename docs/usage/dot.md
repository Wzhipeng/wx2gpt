# Dot

## Desktop: Dot through MCP Events (opt-in, experimental)

The **Dot** page lets Dot answer text you send with `/dot TEXT` or **menu → Dot**. It uses [MCP Events](https://developers.openai.com/plugins/build/mcp-events) with webhook delivery and a [secure MCP tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels) that **you** configure. You need a workspace that is eligible for these features. Turning this on does not connect an existing Dot conversation.

**Experimental:** this has been tested with the official `tunnel-client` (v0.0.23) dev proxy and a local signed receiver, not yet end to end with a live workspace tunnel. It is off by default and never turned on by an update. wx2gpt never sets up anything in the cloud, does not log in to any other service and reuses no tokens.

### Set up

1. Pair WeChat. On the **Dot** page choose **Turn On Dot…** and confirm with **Turn On Local Access**. This only opens the event service on this Mac; the cloud side is yours to set up below. Choose **Start**.
2. In your own workspace tunnel, add a stdio MCP server that runs `wx2gpt dot-events` (**Copy Server Command** copies it). With the official `tunnel-client`, for a tunnel id in `$tid`:

   ```sh
   tunnel-client init --profile wx2gpt --sample sample_mcp_stdio_local \
     --tunnel-id "$tid" --health-listen-addr 127.0.0.1:0 \
     --mcp-command "/Applications/wx2gpt.app/Contents/MacOS/wx2gpt dot-events"
   ```

   `tunnel-client doctor` and the running tunnel read `CONTROL_PLANE_API_KEY` from the environment at run time. Never put the key in the profile, a script or wx2gpt; wx2gpt neither needs nor stores it. wx2gpt must be running with Dot on, on the same Mac and user.
3. Choose **Show Activation Code…**. Subscribe to the event `wx.requested` with webhook delivery and `{"activation_code": "<code>"}` as arguments. The code works once, within 10 minutes. Any wrong attempt uses it up. Showing a new code cancels the old one. The subscription must be refreshed with the same callback within 24 hours; after that it expires and needs a new code.
4. Choose **Test Connection**. One fixed test request (no user data) goes through the subscription; when your agent answers it with `wx_reply`, the page shows **Agent reply** as done. Nothing is sent to WeChat. Then send `/dot Reply with READY` in WeChat.

Once Dot is on, the page shows four separate stages, each only from what this Mac observed:

- **Local event service**: the gateway runs with Dot on.
- **Event subscription**: verified once the callback answered a signed challenge with the exact value. It expires after 24 hours unless refreshed.
- **Agent reply**: the agent answered the test, or a WeChat request, with a matching `wx_reply`. A 2xx answer from Dot's endpoint alone is shown as waiting, never as working. If the test is refused or no answer comes within 10 minutes, the page says so; check the tunnel with `tunnel-client doctor` and the subscription.
- **WeChat reply**: shows when the WeChat API accepted a `wx_reply` in this session. That is not proof that anyone read it.

None of these claims that your tunnel or Dot account is configured correctly.

### What Dot can see and do

- Event `wx.requested` carries only `{request_id, text}`: the text after `/dot` or the text you send after choosing Dot in the menu, exactly as typed. To ask about something, paste that text after `/dot` yourself. Leave out secrets and private paths. Never your WeChat identity, contexts, other chats, paths or Codex conversations. Only your own direct messages to the bot count; group and other chats are never read.
- Tools: `wx_request {request_id}` re-reads one accepted request, and `wx_reply {request_id, text}` answers it once, only to the chat that sent it. There is no recipient parameter and no way to list or poll requests. Requests expire after 10 minutes; at most 4 are pending.
- One subscription at a time, bound to the paired owner. A refresh must use the same callback before it expires. Another callback cannot replace or remove it. To change it, turn Dot off and on.
- Events are sent once and never retried. A request that did not get a 2xx answer is dropped and you are told.

### Today's messages (opt-in)

On the **Dot** page, **Remember today's Dot messages** keeps a short excerpt of
each Dot reply this Mac forwarded today, in memory only: at most 20, each cut
short and screened like any reply. They are cleared at local midnight, when
the switch is turned off, when Dot disconnects and when wx2gpt restarts. The
list covers only Dot replies this Mac forwarded, never other Dot or cloud
conversations.

On the phone, `今日消息` (`dot inbox`) lists them, a number previews one
(nothing is sent), and `追问` (`follow up`) sends your next messages to Dot,
each quoting that excerpt. Dot replies that are too long or look like they
hold a credential point you to Dot, not Codex. While forwarding is paused,
Dot replies say only that a reply came.

### Security

- Callbacks must be `https://` on `openai.com` or `chatgpt.com` (or their subdomains), on the default port, with no user info or fragment. Every DNS answer must be a public address; the connection is pinned to those addresses. No proxy, no redirects, no retries, 10 s timeouts.
- Each request is signed with HMAC-SHA256 (`webhook-id`, `webhook-timestamp`, `webhook-signature: v1,…`) using the `whsec_` secret from the subscription.
- The callback URL and secret are treated as credentials and kept together in the Keychain (service `org.wx2gpt.desktop.dot`). `~/.wx2gpt/desktop/dot-events.json` holds only the subscription id, an owner tag and the refresh time. Nothing is logged.
- **Turn Off Dot…**, **Forget Pairing…** and pairing a different account remove the subscription and its Keychain item locally, even if the callback is unreachable.
- Any process running as your user can reach the local socket. Only add `dot-events` to a Tunnel you control.

## Legacy local bridge (CLI)

This is a separate request queue for a **local MCP client** and a CLI gateway. It is unrelated to the desktop Dot tab.

### Try a local request

1. Use an existing [CLI binding](cli.md). Stop the desktop gateway and any other consumer of the same bot.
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
5. Check that the CLI reports `dot=on`. Send `/projects` to confirm that `/dot` is enabled even with an empty route list. Send `/dot Reply with READY` in the bot chat. Have the client call `wx_next`, take the returned request ID, then call `wx_reply` with that ID and the text `READY`. Look for the reply on the phone. The client must fetch each request. Starting the server alone does not produce an answer.

### Request lifecycle

With `dot_enabled: true`, `/dot TEXT` holds one request in memory with an
opaque random id. Requests expire after 10 minutes, at most 4 are pending,
and each can be answered once. The gateway serves them on `DIR/dot.sock`, an
owner-only Unix socket. Peer uid is checked and at most 4 connections are
served at a time.

The stdio server exposes two tools:

- `wx_next` takes no arguments and fetches the next pending request.
- `wx_reply {id, text}` answers a request you fetched, once.

There are no recipient or route parameters, and no access to Codex.
Unsolicited, duplicate or expired replies are rejected. A confirmed send means the API returned a message ID, not that the phone showed it.

Any process running as your user can use this socket. Only run clients you trust. This bridge has no cloud endpoint or event subscription. Keep the socket local.

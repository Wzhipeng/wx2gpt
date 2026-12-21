# Dot

## Desktop: guided Dot setup (opt-in, experimental)

The **Dot** page lets your own Dot in ChatGPT answer what you send it from WeChat (`/dot TEXT` or **menu → Dot**). It uses [MCP Events](https://developers.openai.com/plugins/build/mcp-events) with webhook delivery and a [secure MCP tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels) in **your own** OpenAI workspace. The page always shows one next step and a checklist of what this Mac has observed. There are no commands to type.

**Experimental:** it is off by default and never turned on by an update. You sign in to OpenAI and authorize everything yourself, in the same personal workspace you use for Dot. Don't use someone else's account. wx2gpt opens only the fixed pages below, and only when you click.

### Set up

1. **Turn on.** Pair WeChat, choose **Turn On Dot…**, confirm, then **Start**.
2. **Cloud access.** The main button walks through these in order:
   - **Open Tunnels** ([platform.openai.com › Tunnels](https://platform.openai.com/settings/organization/tunnels)): create a tunnel named `wx2gpt` and keep the tab open. Creating it needs Tunnels Read and Manage.
   - **Open API Keys** ([API keys](https://platform.openai.com/settings/organization/api-keys)), in a new tab: create a **restricted** key with Tunnels **Read** and **Use** only. Never use an admin key; wx2gpt refuses one.
   - **Enter Key and Tunnel ID…**: paste the key first (it is shown only once), then go back and copy the Tunnel ID. Choose whether to keep the key only until wx2gpt quits or in this Mac's Keychain.

   wx2gpt then starts the bundled official OpenAI connection helper and shows **Connected**, or what to fix: the key was refused, it lacks permission, the tunnel wasn't found, OpenAI is unreachable, or the app needs moving to Applications.
3. **Plugin.** Choose **Open ChatGPT Plugins** ([chatgpt.com/plugins](https://chatgpt.com/plugins)), then **+ › Add custom MCP server › Connection: Tunnel ›** choose your `wx2gpt` tunnel **› Create as a plugin**. Turn the plugin on in the cloud Dot conversation you will use, then choose **I've Turned It On…**. wx2gpt can't see your ChatGPT account, so it relies on your confirmation. Some accounts need Work Cloud for custom plugins.
4. **Instructions.** Choose **Create Instructions…**. You get one complete message with a one-time code. Paste it into that cloud Dot conversation (not into WeChat or a local Codex project). Dot subscribes to `wx.requested` with webhook delivery and answers with `wx_reply`. The code works once, within 10 minutes. Creating new instructions cancels the old ones. **Copy Instructions** marks the copy as transient and concealed for clipboard managers and removes it after 2 minutes, unless you copied something else.
5. **Test.** Once the subscription is verified, wx2gpt sends one fixed test request (no user data). When Dot answers it, the page shows the exact WeChat message to try next.

The checklist shows each stage only from what this Mac observed: the WeChat connection, Dot on this Mac, cloud connection, plugin (your confirmation), subscription (verified, waiting, or expired after 24 hours without renewal), Dot's answer to the test, and a WeChat reply accepted by the WeChat API (not proof that anyone read it).

**Disconnect Cloud Access…**, **Turn Off Dot…**, **Forget Pairing…** and pairing another account stop the helper and remove the subscription and any saved key from this Mac. Your tunnel and key on the OpenAI Platform stay; delete them there if you no longer need them. Changing the Tunnel ID or switching to your own tunnel asks first, then ends the current subscription.

### Advanced: your own tunnel

If you already run `tunnel-client` yourself, choose **Use My Own Tunnel…**. wx2gpt removes any key it saved and doesn't start or check your tunnel. The sheet shows the server command, `wx2gpt dot-events`, to add as a stdio MCP server. With the official `tunnel-client`, for a tunnel ID in `$tid`:

```sh
tunnel-client init --profile wx2gpt --sample sample_mcp_stdio_local \
  --tunnel-id "$tid" --health-listen-addr 127.0.0.1:0 \
  --mcp-command "/Applications/wx2gpt.app/Contents/MacOS/wx2gpt dot-events"
```

`tunnel-client` reads `CONTROL_PLANE_API_KEY` from the environment at run time. Never put the key in the profile or a script. wx2gpt must be running with Dot on, on the same Mac and user.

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
- **Connection helper.** The official `tunnel-client` v0.0.23 for Apple silicon is bundled at `wx2gpt.app/Contents/Helpers/tunnel-client`, with its licenses in `Contents/Resources/tunnel-client`. It is never looked up in `PATH` or the environment. Before each start, wx2gpt checks that the app's code signature is intact and that the helper matches the SHA-256 recorded at packaging. Otherwise it refuses and says to reinstall.
- It runs with fixed flags, a minimal environment and a private health socket in a fresh `0700` folder. It reads the key once from a pipe, so the key is never in arguments, logs, files or the environment of `dot-events`. A saved key has its own Keychain item (service `org.wx2gpt.desktop.tunnel`).
- There is one helper process at most. Retries are bounded, and a refused key stops retrying. It is stopped on disconnect, turning Dot off, forgetting the pairing, stopping and quitting. `dot-events` exits with the app, so nothing is left running.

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

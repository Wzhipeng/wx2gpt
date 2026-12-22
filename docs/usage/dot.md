# Dot

## Desktop: guided Dot setup (opt-in, experimental)

The **Dot** page lets your own Dot in ChatGPT answer what you send it from WeChat (`/dot TEXT` or **menu → Dot**). It uses [MCP Events](https://developers.openai.com/plugins/build/mcp-events) with webhook delivery and a [secure MCP tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels) in **your own** OpenAI workspace. The page always shows one next step and a checklist of what this Mac has observed. There are no commands to type.

**Experimental.** Dot is off by default. Sign in to OpenAI yourself. For a personal account, use its own Platform organization. If you use a team workspace, check that your tunnel is linked to it. Your account needs permission to use tunnels and add custom plugins.

### Set up

Pair WeChat, open **Dot** in wx2gpt and choose **Turn On Dot…**. Connect WeChat if prompted.

1. **Connect this Mac.** Choose **Set Up Connection…**. Each field has a link to OpenAI. Copy both values from the same organization.
   - [Open Tunnels](https://platform.openai.com/settings/organization/tunnels). Create or select a tunnel. You can choose a name such as `wx2gpt`. Paste its generated **Tunnel ID** starting with `tunnel_`. Creating a tunnel requires **Read** and **Manage** on your account.
   - [Open API keys](https://platform.openai.com/settings/organization/api-keys). Create a **Restricted** key with only **Tunnels → Read** and **Use**. Copy the full `sk-` key immediately. It is shown once. Paste it only into the second field, never into chat.
   - Choose **Connect and verify**. The app starts the OpenAI helper and checks the connection. By default, the key is forgotten when the app quits. Choose Keychain to keep it on this Mac.
2. **Enable the plugin.** In [ChatGPT Plugins](https://chatgpt.com/plugins), choose **Add → Add custom MCP server**. Name it `wx2gpt`. Select **Tunnel** and the same tunnel. For wx2gpt, choose **No authentication** because the tunnel handles access. Review the notice, then select **Create as a plugin → Connect wx2gpt**. Open your personal Dot in that same account. Return to wx2gpt and choose **Plugin Connected…**. This is your confirmation. The app cannot inspect ChatGPT settings.
3. **Connect your Dot conversation.** Choose **Create Connection Message… → Copy Connection Message**. Send the whole message in that same cloud Dot conversation. It contains a one-time code valid for 10 minutes. A new message invalidates the previous code. wx2gpt clears its copy from the clipboard after 2 minutes unless you copied something else.

When Dot subscribes, wx2gpt sends a fixed test without user data. Wait for Dot to answer, then send the suggested message to your bot in WeChat. A successful test verifies the Dot connection. Questions and replies are in WeChat. For delivery status, open your Dot’s profile and choose **Activity**, then open the wx2gpt connection task.

If the test times out, check the plugin in your Dot conversation and choose **Test Again**. To switch conversations after a failed test, choose **Reconnect Dot…** and confirm. This clears pending Dot replies while keeping your tunnel, key and Codex chats. Generate a fresh connection message and send it to the new Dot conversation.

If a page or option is missing, check your organization, workspace and [tunnel permissions](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels). The plugin operator also needs **Tunnels → Read** and **Use**. An admin key is never needed.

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

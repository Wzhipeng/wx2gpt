# WeChat commands

Only the bound owner's direct text messages are accepted. They must be
finalized, undeleted, unquoted, single-item, at most 4000 bytes, created at
most 120 s ago and not before the gateway started. Group messages are
ignored. Anything else that starts with `/` is answered "Unknown command".

Desktop app (default language Simplified Chinese, English in Settings):

```
菜单 | menu | /menu       numbered menu of chats and shared projects
1..999                    choose from the last delivered menu (menu timeout, default 5 min)
下一页 | 下页 | next       next page of a project list (page size, default 8)
新建 | new                new conversation in the open project; next message is its first prompt
改名 | 重命名 | rename    rename the selected project conversation
确认 | confirm            confirm a rename
状态 | status             selection and pending state
返回 | back               back to the root menu
退出 | exit               back to safe chat
/say TEXT                 send TEXT literally (a number or a menu word)
```

A word or number counts only as the whole message, with surrounding spaces
ignored. Full-width digits work. A number is used only against a menu that
WeChat confirmed as delivered, is younger than the menu timeout it was sent with and was not
replaced, and it is bound to that menu's items, never to their position in
a newer list. Otherwise the number is refused and never sent as a prompt.
A clock change, restart, a new menu, `/use`, `/leave` or any access change
invalidates menus and pending prompts. A prompt (`new`, `rename`) that was
not delivered or has expired swallows the next message with a warning.
Lists show only filtered titles; never paths, ids or previews.

All commands:

```
/help
/routes            (or /projects)
/status [ALIAS]
/ask ALIAS TEXT
/steer ALIAS CODE TEXT    managed, in-flight turn with matching code only
/stop ALIAS CODE          managed, in-flight turn with matching code only
/menu                     numbered menu (desktop)
/say TEXT                 literal text (desktop)
/dot TEXT                 only if Dot is enabled
/use ALIAS                send later plain text to ALIAS until idle (default 15 min)
/leave                    clear the /use selection
```

Plain text (not starting with `/`) goes to the `/use` selection if one is
active. Otherwise, in the desktop app, it goes to the `safe` route. The CLI
gateway has no default route, so plain text gets a hint there. The selection
is kept in memory only and ends after the idle timeout (default 15
minutes, **Settings → Conversation timing → Change…**). Time while a request for
that conversation runs, waits in the queue or waits for approval is not
idle; its final result (answer, error, stop or lost tracking) starts a
full idle period. Other conversations, `/status`, menus and refused sends
do not count. Once a selection ended it stays ended: the next plain
message is not sent and you get a notice. Only if Codex shows that the
conversation was already running at the idle deadline (a turn started
before it and still running, or finished less than one idle period ago),
and the grant still checks out, the selection is offered back and you send
again. Activity that starts later never revives a selection; a conversation
opened in another Codex window often reports no state to wx2gpt at all. Selecting a granted
project replies with a reminder that it runs with its original permissions.
A switch requires a positive send acknowledgement. Invalid commands,
failed switches, clock rollback and a restart clear the selection. For
a single message addressed to a project, use `/ask ALIAS TEXT`.

Requests are followed by activity, not by a fixed deadline. A queued
request counts as alive while its own turn runs or its submission is listed
in the conversation's queue; another busy turn is not evidence. Following
stops with "result unknown" after 30 minutes without such evidence, after
repeated failed status reads, when the Codex connection closes, on `/stop`
or when wx2gpt stops. Nothing is resubmitted. An optional single
still-working notice can be enabled in the app.

`TEXT` must not start with `/`. One request per route may be pending; more
get a "busy" reply. `/status` reports only the bridge's view. For existing
routes it shows whether wx2gpt has a request pending. What the desktop
conversation is doing is reported as unknown. An acknowledgement ("queued", "turn started", "stop
requested") is not completion: completion is a separate message. Every reply
starts with the route alias, and goes only to the same binding and
conversation context that asked.

See [desktop grants](desktop.md) and [CLI route modes](cli.md) for permission details.

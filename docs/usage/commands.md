# WeChat commands

Only the bound owner's direct text messages are accepted. They must be
finalized, undeleted, unquoted, single-item, at most 4000 bytes, created at
most 120 s ago and not before the gateway started. Group messages are
ignored. Anything else that starts with `/` is answered "Unknown command".

Desktop app (default language Simplified Chinese, English in Settings):

```
菜单 | menu | /menu       numbered menu of chats and shared projects
1..999                    choose from the last delivered menu (5 minutes)
下一页 | 下页 | next       next page of a project list (8 per page)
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
WeChat confirmed as delivered, is at most 5 minutes old and was not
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
/use ALIAS                send later plain text to ALIAS for 15 minutes
/leave                    clear the /use selection
```

Plain text (not starting with `/`) goes to the `/use` selection if one is
active. Otherwise, in the desktop app, it goes to the `safe` route. The CLI
gateway has no default route, so plain text gets a hint there. The selection
is kept in memory only and expires after 15 minutes. Selecting a granted
project replies with a reminder that it runs with its original permissions.
A switch requires a positive send acknowledgement. Invalid commands,
failed switches, clock rollback and a restart clear the selection. For
a single message addressed to a project, use `/ask ALIAS TEXT`.

`TEXT` must not start with `/`. One request per route may be pending; more
get a "busy" reply. `/status` reports only the bridge's view. For existing
routes it shows whether wx2gpt has a request pending. What the desktop
conversation is doing is reported as unknown. An acknowledgement ("queued", "turn started", "stop
requested") is not completion: completion is a separate message. Every reply
starts with the route alias, and goes only to the same binding and
conversation context that asked.

See [desktop grants](desktop.md) and [CLI route modes](cli.md) for permission details.

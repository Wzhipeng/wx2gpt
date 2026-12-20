# WeChat commands

Only the bound owner's direct text messages are accepted. They must be
finalized, undeleted, unquoted, single-item, at most 4000 bytes, created at
most 120 s ago and not before the gateway started. Group messages are
ignored. Anything else that starts with `/` is answered "Unknown command".

```
/help
/routes            (or /projects)
/status [ALIAS]
/ask ALIAS TEXT
/steer ALIAS CODE TEXT    managed, in-flight turn with matching code only
/stop ALIAS CODE          managed, in-flight turn with matching code only
/dot TEXT                 only if dot_enabled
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

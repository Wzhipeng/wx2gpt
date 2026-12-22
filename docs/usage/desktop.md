# Desktop app (macOS)

Run `wx2gpt` with no arguments, or open the packaged `wx2gpt.app` (bundle id
`org.wx2gpt.desktop`). It is a regular app with a Dock icon, an app menu and
one compact menu bar item (a chat-bubble symbol). Only one instance can run at
a time.

- **Closing the window keeps wx2gpt running.** The red close button and ⌘W
  only hide the window. Click the Dock icon, open the app again, choose
  **Open wx2gpt** in the menu bar item or the **Window** menu to bring the same
  window back, also when it was minimized.
- **Quit** (⌘Q, the app menu, the Dock menu or the menu bar item) stops the
  gateway worker and the app.
- The window can be resized from any edge or corner and zoomed with the green
  button (minimum 660 × 510 pt), never full screen. It opens at 72 % of the
  screen's usable width and 76 % of its height (for example 1480 × 980 pt
  with a usable area of 2056 × 1290 pt), at most 1920 × 1200 pt, and at
  least 1120 × 780 pt where that stays under 92 % of the screen. When
  updating from 0.9.3 or earlier, a smaller saved window is enlarged once,
  on the display it was on, keeping any side that was already larger. A
  size saved by 0.9.4 or later, including a deliberately compact one, is
  restored as is. Windows are moved back on screen if a display was
  removed. The final size is saved when a resize ends, when the window
  closes and on quit. Lists show more rows and longer names when there is
  room.
- The interface starts in Simplified Chinese. Use the language button at the
  bottom of the sidebar (**English** / **简体中文**). This preference is saved in
  macOS user defaults and never changes your pairing or grants.

## First launch

Use the [source installer](../../README.md#install) or a trusted signed release. Before pairing, the **Conversations** page shows a two-step welcome: it checks the bundled Codex CLI and account without sending a model prompt, then offers **Pair WeChat…**. Sign in to Codex in ChatGPT and click **Check again** if needed. This check alone cannot verify model access.

The sidebar shows the connection status as an icon and text, a **Start** / **Stop** button and four pages:

- **Conversations** shows the default chat with its level and a **Copy Return Command** button, then one list of shared chats and projects. A search field (⌘F, Esc clears) and **All / Chats / Projects** (with counts of real grants) filter it without contacting Codex or changing access. A chat inside a shared project is also found by that project's name. Each row shows its reply mode, a temporary end date first when there is one, its folder or project and any nickname. The command button shows what to send on the phone, in the phone's language (`切到 支付` or `switch to 支付`); click it to copy. It never switches anything on the Mac. The nickname is the name you say on the phone; the alias is only for typed `/use` shortcuts. The quiet ⊖ button at the end of a row revokes that grant after a review; it acts only if the exact grant it showed (kind, alias and ID) still exists. The review says whether WeChat loses the chat or may still reach it through a shared project with the same folder (a folder match is not proof that Codex lists the chat in that project), counts what stays usable without counting grants that wait for review, and lists it behind **Show what stays**. If removing a status-only grant would let a project's text replies through, the sheet says so in red, shows the reply now and after removal, advises stopping the project share first, and the action reads **Remove and Allow Text**; this applies to a status-only grant waiting for review too, because it still keeps replies at status only. Stopping a project share says how many individually granted chats in its folder are not affected. While searching, each group heading reads "Found N of M". If the connection is offline or stopped after an error, **Reconnect** starts it again with the saved settings. **Add chat** and **Share project** open the picker described under [Routes](#routes).
- **Dot** is the opt-in setup for Dot through MCP Events. See [Dot](dot.md).
- **Settings** is grouped into titled panels. **Startup and connection**: open at login, connect automatically and keep the Mac awake, all off by default; enable both login and automatic connection to reconnect after signing in to your Mac. **WeChat**: Mac name on the phone, reply language and conversation timing. **Notifications**: [local notifications](notifications.md) (off by default) and their limits. **Pairing**: **Forget Pairing…**, kept apart at the end. If macOS refuses the login item or the power helper does not respond, the switch shows the real state again and the reason appears at the top of Settings with the System Settings path. **WeChat replies in English** switches phone menus and replies from Simplified Chinese. **Name on the phone** is edited in one step: up to 16 plain characters, empty for none, with problems shown under the field; a running connection reconnects to show it. **Conversation timing → Edit** opens a form with short labels (**Idle timeout**, **Menu expires**, **Chats per page**, **Progress interval**), a unit after each field and **Allowed values**; a value out of range is named under its own field, and **Reset to Defaults** changes the form only, until **Save Settings**. It sets the idle timeout (default 15 min, 1–240), the menu and input timeout (5, 1–15; rename confirmations at most 5), conversations per page (8, 3–12) and periodic progress updates (every 2 minutes on new installs, 2–120 min or 0 for off). It is saved in `desktop.json` under `timing`; missing or out-of-range values use the defaults. Saving never changes access and never restarts the worker: a running gateway receives the values and applies them to new menus, new selections and the next finished request. See [commands](commands.md) for how idle time is counted.
- **Guide** starts with what to type in WeChat: `菜单` (or `/menu` in English), a number to choose, `/ask safe Reply OK`, `/status` and `/leave`. Below that it repeats the Codex check for this Mac. Wait for the final answer.

## Confirmations

Every confirmation, form and notice in the app is a sheet: a title and a
subtitle that name the target, a colored callout with the key consequence,
labeled facts (paths and commands in a monospaced font, never cut), optional
details behind a disclosure and the actions at the bottom right. Long
content scrolls; the actions stay visible. **Esc always takes the safe way
out** (Cancel or Back to Edit) in both languages. Return confirms only
harmless actions such as Save; it never grants, widens, removes or unpairs,
and those sheets start with the focus on the safe button. Removals use a red
button. A running connection is reconnected only after you confirm, and the
sheet says so first. Wording is short: each fact appears once. When Codex
cannot be read or the connection cannot start, the sheet says nothing changed
and offers **Try Again**. Sheets and pickers stay visible while wx2gpt is in
the background and never take focus from another app; the Dock icon bounces
once instead. The only system alert left appears when wx2gpt cannot open at
all.

## Pairing

Choose **Pair WeChat…** in the window to show a QR code. Scan it
with WeChat on your phone and confirm there. If WeChat asks for a
verification code, enter it in the secure field; a wrong format is
explained under the field, and the code is cleared when the sheet closes.
Before anything is saved, wx2gpt asks for a final local confirmation with
the [default chat](#routes) level (This Mac is selected first) and what
each level allows. **Confirm Pairing** saves; **Discard**, Esc
and Return save nothing. After saving, the same window shows the next step:
**Done** or **Add a Chat…**.

- The QR code is drawn in memory. It is never written to disk, logged or
  opened in a browser. Only an HTTPS `liteapp.weixin.qq.com` QR is accepted.
  Codes expire after 5 minutes. Timeouts, 408, 429 and 5xx retry with
  backoff (1 s doubling to 10 s) and the window says the network is
  unstable. **Retry Connection** or **New QR code** is available while a code is live
  and after any stop, and ends the old attempt. Scan only the latest code.
  HTTP redirects are refused. When WeChat moves the scan to its regional
  server, polling follows only a trusted bare host
  (`ilinkai.weixin.qq.com`, `ilinkai.wechat.com` or `idc-N.weixin.qq.com`),
  at most 3 times and never back to one already used; that server is saved
  with the pairing and checked again on every start and before every
  request. A code WeChat asks for is sent once and never replayed; a
  rejected code is asked for again. An account already bound elsewhere is
  reported and nothing is changed. Each stop shows its reason and a safe
  stage code (such as QR-NET or QR-HOST), never the QR, code, host or
  token. Without Codex, pairing does not start; the welcome page says what
  to install or sign in to.
- The bot token is stored only in the macOS Keychain (service
  `org.wx2gpt.desktop.ilink`). There is no plaintext fallback.
- A new pairing never replaces an existing one silently. Use **Forget
  Pairing…** first. Its sheet lists what goes and confirms with a red
  **Unpair**. Unpairing deletes the Keychain item, all grants, the Dot
  subscription and the message state. A newly paired account starts clean and
  never inherits grants or state from a previous one.
- WeChat is polled only while the gateway is started. Nothing polls while
  the app is unpaired, except the QR status during pairing.

If a local OpenClaw account index exists, **Use Existing Bot…** offers a one-time
import. Stop other consumers first. After local confirmation (**Import
Pairing**) the app validates
the single account, locks the binding and saves the token to Keychain. It leaves
the original files alone. It never imports a project grant or CLI checkpoint.
Forgetting a pairing does not remove those original files.

## Routes

- **Default chat** (always present): plain text you send from WeChat goes
  here, and the filtered answer is sent back. Its level is chosen on the Mac
  when pairing or importing, and under **Settings → Default chat**:
  - **This Mac** (new pairings): `danger-full-access`, no approvals. It runs
    commands and reads and changes any file this macOS user can, within
    macOS permissions.
  - **Follow Codex**: no sandbox or approval policy is sent, so the local
    Codex settings apply (possibly full access). The reply must name a known
    sandbox and approval policy. Approval requests are declined and the chat
    says so once per turn, unless **Settings → Approve on the phone** is on.
    Then a command approval of the running task comes to WeChat with a
    one-time code and can be answered once (see
    [approvals on the phone](commands.md#approvals-on-the-phone)). Turning it
    on needs a confirmation. Leaving Follow Codex, a new pairing or
    forgetting the pairing turns it off, and coming back needs a new opt-in.
  - **Workspace**: `workspace-write`, no approvals, in the private folder
    `~/.wx2gpt/desktop/default-chat`. It writes there and in the temporary
    folders Codex allows, and can read files elsewhere. Extra writable roots
    and network from local Codex settings are turned off for this thread
    only, and the reply must show neither.
  - **Read only**: the text-only chat below.

  Each tools session is ephemeral, started in its folder, and checked
  against what was asked before any turn. The level is saved per pairing
  with the time it was chosen. A message written at or before that time is
  refused, whatever it names. A running worker stops when the level or
  pairing changes, and unpairing clears it. Pairings from before 0.9.3 stay
  read only until a level is enabled in the one-time question at launch;
  nothing connects until it is answered. **Enable** saves the level shown,
  **Keep Read Only** or Esc saves read only (not asked again), and Return
  does nothing. The default chat has no typeable
  alias: `/steer` and `/stop` reach its task as `默认` / `Default`. Return
  to it with `退出`, `返回默认聊天`, `退出项目`, `普通聊天` or `/leave`.
- **safe** (always present): a temporary, read-only Codex session with no
  tools. Read its messages in WeChat. It runs in the empty private folder `~/.wx2gpt/desktop/chat`. `/ask safe`
  and `/use safe` always reach this one, at every level.
- **Projects** (opt-in): **Add chat** lets you search your
  local, non-archived Codex conversations for the current account. Sub-agent,
  attached, temporary, remote and input-closed chats are not offered. Each
  result shows its title, folder name and the end of its ID. Typing filters
  the list case-insensitively (phrase first, then separate words) without
  contacting Codex again; only the visible rows exist as views. The choice
  is kept while it still matches, and a count line says how many match or
  how to clear the search. Click a result or use ↑/↓; **Review…** is enabled
  only for a result chosen under the current search. Fill in an optional
  nickname, keep the automatic alias or type one, and choose **Access lasts**
  (**Never expires** by default; 1, 7 or 30 days) and **WeChat replies**
  (**Status + answer** by default; **Status only** returns just the state
  and still runs tasks). **Review…** opens a review over the picker:
  the title and subtitle name the chat or project with its folder and the
  end of its ID, the full folder path is shown uncut, and the permissions,
  WeChat command, reply mode and duration are listed. **Back to Edit** (or
  Esc) returns to the picker with the search, the chosen row, the scroll
  position and every option as they were; nothing is granted until you
  choose **Grant Access** or **Share Project**. Return never grants. In the
  picker, Esc clears the search first, then cancels; while searching, the
  count reads "Found N of M". **A granted
  conversation keeps its ORIGINAL Codex
  permissions, including tool use and file writes.** Answers are filtered
  for likely secrets before they reach WeChat. The app lists up to
  2,000 indexed conversations and allows 16 grants at a time. Listing waits
  at most 20 seconds in total; if Codex is slower, the picker says the list
  is incomplete. Confirming a
  change stops and restarts an active worker,
  clears the phone selection and may interrupt pending replies. A stopped
  gateway stays stopped. Cancelling a review leaves the connection untouched.
  Grants belong to the paired account, so they
  stop applying if a different account pairs. Since 0.9.1 a grant is also
  tied to the Codex account and workspace that was signed in when you added
  it. Before each use wx2gpt checks that the same account is still signed
  in and that the chat is still a single local chat (not a sub-agent,
  attached, temporary, remote or input-closed one), in the same folder and
  listed in the index.
- **Grants from 0.9.0 need one review.** They were saved without the Codex
  account, so after the update they are kept as they were (alias, nickname,
  reply mode and end date) but show **Needs review** and cannot be used from
  the phone yet. Click **Review…** on the row: wx2gpt checks the chat in
  Codex again and shows its name, folder, alias, reply mode, end date and
  nickname. Confirming ties the grant to the Codex account signed in now and
  changes nothing else; it is accepted only if the grant is still exactly
  what you reviewed. Until then, a status-only grant waiting for review still
  keeps that chat's titles and answers hidden under a shared project that
  allows text. You can also revoke it, or choose the same chat in **Add
  chat**, which opens the same review.
- **Shared projects** (opt-in): **Share project** has the same picker and
  lists Codex projects
  for the current Codex account that have exactly one local folder, which
  still exists and does not overlap another project. Conversation counts are
  best effort: all projects share 20 seconds, and a count not known in time
  shows `?`. The review shows the
  name, the exact folder, the current conversation count and that **future
  conversations in this project are included**. It also lists individual
  grants inside that folder, which keep their own reply mode. A project grant
  pins the project id, the folder and a hash of the Codex account and
  workspace. Before each use, wx2gpt checks again that the project still has
  that single folder, the account still matches, and the conversation still
  belongs to the project and folder, and that no other project's folder
  equals, contains or sits inside it (otherwise nothing is listed or
  written, and the phone says the folders overlap). Archived, sub-agent,
  remote and other project conversations are never listed. Up to 8
  projects can be shared. The phone lists a project's conversations about
  200 at a time, up to 2000, and can find older ones by name (see
  [WeChat commands](commands.md)).
  From the phone you can open, continue, start (`new`) and rename (`rename`,
  then `confirm`) conversations in a shared project. New conversations use a
  read-only sandbox with no approvals. Nothing can be deleted remotely, and
  approvals in shared conversations are not answered from WeChat. Revoking a project lists any access that remains. Projects with
  the same name also show their folder name and an ID suffix, in the list and
  in the review.

- **WeChat replies** (per chat or project): click the reply chip on a row
  (**Status only**, **Status + answer** or **Answer + files**; an icon in a
  narrow window) to change the level in place. Identity, nickname, expiry,
  binding and scope stay as they are. A wider level asks you to confirm and
  a grant that needs review must be reviewed first. The change is checked
  again on save and refused if the access changed meanwhile; it reconnects a
  running worker. **Answer + files** is the opt-in for changes and files: it
  is never on by default, a narrower grant for the same conversation that
  has it off wins, and choosing **Status only** turns files off too; they
  are never turned back on automatically. The phone then gets `变更` / `diff` and
  `验收` / `deliver` (see [WeChat commands](commands.md#changes-and-delivered-files)).
  Only text is checked for likely secrets. Images and PDFs can expose
  private data, so turn it on only for trusted projects.

## When access changes while connected

The worker remembers the binding, every grant (with its end date and reply
mode) and the Dot consent it started with. If any of those is changed on
disk while it runs, it stops sending at once, including menus and status,
and the status shows **Settings changed elsewhere**. Choose **Start** to
reconnect with the saved settings. Changes made in this app reconnect for
you, after a sheet that says so. Timing and notification limits apply
without reconnecting; a new Mac name reconnects a running connection. A grant that simply reaches its end date is removed from
phone lists and blocks further sends without a reconnect. If it ends while
a list is loading or between pages, the list is dropped and no further
titles are shown; tasks of an ended grant are listed without their title.

A pause sent from the phone (`暂停`) is saved before the phone is told, and
the menu shows it. If wx2gpt could not save it, the worker stops with
**Paused from WeChat, not saved** and is not restarted automatically; the
app then tries once to save the pause for that pairing. If that also
fails, a warning says not to start until the settings can be saved.
**Resume forwarding** saves the resume first and only then tells a running
worker.

## Updating

Use **Check for updates** to look for a public release on GitHub. For a source install, quit with ⌘Q, then run `git pull --ff-only && ./install.sh`. Signed distribution builds with Sparkle can check automatically with your permission and ask before installing.

Your pairing, settings and grants survive upgrades. The desktop worker restores [recent task references and saved shortcuts](commands.md#how-long-things-are-kept). No pending approvals, selections, favorites or unfinished requests are replayed.

## Menus

The menu bar item has a short menu. Its tooltip and VoiceOver label read
"wx2gpt" plus the status.

| Item | What it does |
| --- | --- |
| Status line | Not paired, Stopped, Starting, Online, Offline (retrying), binding revoked, or stopped after an error. |
| Open wx2gpt | Shows the window, also when it is hidden or minimized. |
| Start / Stop, or Pair WeChat… | Runs or stops the gateway worker, or starts pairing. |
| Settings… | Opens the Settings page. |
| Quit wx2gpt | Stops the gateway and quits. |

The app menu has **Open wx2gpt**, **Settings…** (⌘,), **Hide** (⌘H) and
**Quit** (⌘Q). **Edit** keeps cut, copy, paste and select all for search fields
and dialogs, and **Find Conversations…** (⌘F). **Window** has **Close** (⌘W, hides), **Minimize** (⌘M), **Zoom**
and **Open wx2gpt**. All menus follow the interface language.

Settings in detail:

| Setting | What it does |
| --- | --- |
| Open wx2gpt at login | Opt-in. Registers the app with `SMAppService` (main app). Requires the packaged app. |
| Connect automatically when wx2gpt opens | Opt-in. Starts the gateway when the app launches, if paired. |
| Keep Mac awake on power adapter | Opt-in. While the gateway runs, `/usr/bin/caffeinate -s -w PID` prevents idle system sleep on AC power only. Display sleep and screen lock still work. |
| WeChat replies in English | Phone menus and replies in English instead of Simplified Chinese. A running gateway reconnects after confirmation. |
| Conversation timing | Idle, menu, page size and notice preferences. Applies without a restart. |
| Before you leave | Check connection, Codex account, access, folders and power. **Copy diagnostics** copies version and status fields without names, paths or chat content. Lock the Mac with the lid open and send `Reply OK` to confirm a real reply. |
| Daily tasks | Off by default. Allows confirmed schedules in shared conversations. |
| Local notifications | Opt-in, off by default and after every new pairing. See [notifications](notifications.md). Takes effect immediately without a restart. |
| Approve on the phone | Opt-in, only for the default chat in Follow Codex while paired. Commands that need approval come to WeChat with a one-time code; anything else is declined as before. Off after leaving Follow Codex, a new pairing or Forget Pairing. Reconnects a running worker. |
| Name on the phone | Optional short name for this Mac, shown at the top of the phone's `检查` (`check`) reply, useful with more than one Mac. |
| Notification limits | Quiet hours and the hourly limit for local notifications. See [notifications](notifications.md). |
| Forwarding paused | Shown after `暂停` (`pause`) from the phone. **Resume forwarding** is the only way to turn forwarding back on. The pause is saved and survives restarts. |
| Forget Pairing… | After confirmation, removes the token, grants, the Dot subscription and state. |

The gateway runs as a child process (`wx2gpt desktop-worker`, internal). It
reads its fixed configuration from `~/.wx2gpt/desktop` and the token from the
Keychain. Nothing sensitive passes through its arguments or environment. It
exits when the app quits or crashes, because its stdin closes. If polling
fails, the gateway retries with backoff capped at 60 s. A revoked binding
stops it, and the menu shows the reason. The app restarts a worker
that crashes once. It stops on a second crash within one minute, explicit
stop, revoked binding or configuration error. Quitting the app ends
supervision. The worker reads its settings once, reads the token, then
checks the settings again and refuses to start if access changed meanwhile. Neither messages nor partially completed tasks are replayed.

## Files

`~/.wx2gpt/desktop/` is 0700. Symlinks and hard links are refused. It holds:

- `desktop.json`: bot id, owner id, flags and grants. It never holds a token.
- `dot-events.json` (only with Dot on): subscription id, owner tag and
  refresh time. The callback URL and signing secret are in the Keychain
  (service `org.wx2gpt.desktop.dot`). `dot-events.sock` is the owner-only
  socket used by `wx2gpt dot-events`.
- `notify.sock` (only while the worker runs): the owner-only socket used by
  `wx2gpt notify`. It refuses requests while notifications are off.
- `state.json`: cursor and message-claim hashes.
- `chat/`: the safe route's empty working directory.
- `app.lock` and `gateway.lock` prevent duplicate apps and workers.

When the app detects missing settings or changed access, it stops
the old worker. Review the pairing and grants before restarting. Changes
to login, auto-start or power settings do not revoke access. See the
[checkpoint upgrade notes](../security.md#gateway-delivery-semantics-at-most-once).

See [WeChat commands](commands.md) for route selection and [security](../security.md) for permission boundaries.

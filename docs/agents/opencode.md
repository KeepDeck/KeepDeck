# OpenCode

KeepDeck ships OpenCode 1.x and 2.x adapters. Plugin loading was verified
live on 1.19.3 and 2.1.2 on 2026-10-21. Both use a session reporter and a
mail courier. The [2.x adapter](#what-opencode-2x-changes) also follows the
foreground tab through the TUI plugin and handles the separate server
process.

## Per-spawn injection (1.x)

OpenCode has no command hooks. KeepDeck injects **one JS plugin** instead,
through `OPENCODE_CONFIG_CONTENT`: the directory `resources/keepdeck-plugin`,
by absolute path, under the `plugin` key. That array is additive, so
nothing is installed on the user's side.

- `index.js` is the entry. Its default export is `{ id, server, setup }`.
  OpenCode 1.x calls `server`, which starts both components below and
  merges their hooks. OpenCode 2.x calls `setup` (`opencode-v2.js`).
  A component that fails to start, or a handler that throws, takes nothing
  else down.
- The two components are one entry, not two plugins, because they share
  `pane-session.js` and one wire (`keepdeck-bridge.js`). OpenCode 2.x gives
  each plugin entry its own copy of a sibling module.
- `session-reporter.js` reports identity, usage and turn lifecycle to the
  deck.
- `mail-courier.js` asks the deck for mail and puts it into the session
  through the plugin's own server client (`promptAsync`). Standing context
  goes in with `noReply`, so it does not open a turn. Both calls repeat the
  agent, model and variant the session itself holds (`session.get`,
  `prompt-selection.js`): the TUI creates a session with the composer's
  choice and the server rewrites it with every prompt. Without them
  opencode switches to the default agent and runs the turn without the
  variant (unless the agent configures one of its own), writes "default"
  into the session, and the TUI then copies that into its per-model choice
  for every later pane (task-777). Not the
  session's messages: a brief delivered as the session is created comes
  before the user's first message, and a pane fed mostly by mail buries the
  user's last one hundreds of rows back. Limit: it is the choice the user
  last SENT (a model picked in the composer and not yet used is invisible).
- `pane-session.js` is shared by both. It owns which session is the pane's
  root, and the ancestry used to tell a subagent's session from the main
  one.
- Local managed clients use [the terminal's library connections](shared-services.md#library-mcp-connections).
- Skills come through `OPENCODE_CONFIG_DIR` as an env default on 1.x. The
  plugin builds that directory itself in its own workspace directory
  (`src/layout.ts`: `config/skills/`, a copy of the host's staged skills
  view made with `fsWrite.copyDir`, and a `/name` palette command per skill
  under `config/command/`, each subtree published whole and left as it is
  while it already holds what it would be made to hold — plugin API 76,
  task-574), and `src/warm.ts`
  makes sure its dependencies are installed. The copy carries every file
  beside each `SKILL.md`; between plugin API 73 and 74 the skills were
  written from their text alone, and 1.x lost their references and scripts
  (task-545). `skills.paths` would point 1.x at the view with no copy, but
  1.0–1.2 do not know the key. The config
  home builds before plugin API 73 made under the host's skills directory is
  deleted once, at startup (`src-tauri/src/plantings_migration.rs`): opencode's
  login and sessions live in `~/.local/share/opencode` and stay; what its own
  plugins kept there is lost (a re-login for one that needs it), and the
  install tree is rebuilt by the first warm-up. On 2.x they
  come as `skills: [<the host's bare skills dir>]` in
  `OPENCODE_CONFIG_CONTENT` instead, with no config dir and no warming.
- `KEEPDECK_OPENCODE_SKIPS_APPROVALS` is set for permission-skipping panes;
  their reporter drops approval prompts. On 2.x it keeps the asks a managed
  policy marks `required` — the TUI does not answer those — from every tab,
  and tells the deck only when the conversation on screen (or its
  subagents) starts or stops standing on one: on an ask, its reply, a turn
  that ends without one, or another tab opened.
- Remote panes use `opencode attach <endpoint>` on 1.x, never with the YOLO
  switch (1.x `attach` refuses it, so such a pane starts without YOLO), and
  `opencode --server <endpoint>` on 2.x, never with `--standalone`.

`stageLaunch` in `src/launch.ts` is what every launch carries, through the
shared `launchPlans`. A launch is one interface, `OpencodeLaunch`, with a
whole launch per case composed from parts:
- shared parts: KeepDeck's plugin and the permission mode, the latter last,
  as the plan's word on YOLO;
- 1.x: the MCP servers, the plugin-built config dir (skills, warm-up) and
  its flags;
- a local 1.x launch starts on its own, whatever the shared server setting;
- local 2.x launches use `--server`. The client receives the KeepDeck
  socket, the library server names and the skills directory. The host
  retains each library entry's connection settings.
- remote: the MCP servers, `attach <endpoint>` (1.x) or `--server
  <endpoint>` (2.x) and nothing local.

`launchFor` is the only place that reads the version and the target. An
unknown version runs as 1.x. The draft a launch fills holds only what every
launch carries.

## Which session is on screen (1.x)

`/new` and `/sessions` move only the TUI's own route; the server, and so
KeepDeck's server plugin, hears nothing. Mail used to go into the session
the user had left, and the agent worked there unseen (task-435).

- `route-observer.js` is a TUI plugin, loaded through `tui-v1.json` beside it.
  A local 1.x launch points `OPENCODE_TUI_CONFIG` at that file, as an env
  DEFAULT, apart from the skills' config dir. It polls `api.route.current`
  every 250 ms and hands it to `observeRoute` in `foreground.js`, which
  writes `foreground.json` into the pane's bridge directory: a route that
  held for two polls, plus a heartbeat every second.
- `foreground.js` reads it: `unknown` (no observer for the TUI this process
  serves, or silent for 30 s, so behave as before), `stale` (silent for 3 s),
  `home`, `other`, or `session`. A record is trusted only from the TUI's pid,
  which the follower is started with (`follower().start(dir, tui)`); the
  courier reads the screen through `follower().screen()`.
- `follower.js`: when another session is on screen, the pane moves to it
  (to its root for a subagent's view; not at all if it cannot be
  classified). The move is one job in the reporter's queue: `session.bound`
  with source `resume`, then the session's spend. After the wire has drained,
  the courier collects for it.
- Leaving a conversation stops it (user decision; `leaving.js`, which the
  1.x reporter hands its abort as `interrupt`): another root on screen,
  or the home screen after a session this process showed. The reporter
  aborts the left session's turn, outside its own queue. A move to another
  session needs nothing more. For the home screen, the abort's error and
  idle reach the deck as the pane's. Then `pane-session.js` `detach()` keeps
  the left session (`left`) so neither it nor its subagents can rebind the
  pane, and `session.unbound` makes the deck forget the session. A restore
  starts fresh (`src/app/paneUnbinding.ts`). With no ending within 3 s it
  lets go anyway, unless the pane already moved on. opencode STARTING on
  home (before `-s` opens) is not a leaving.
- Mail goes only where the user is looking. Every channel asks the same
  rule, in `courier-policy.js` (the 1.x courier supplies how to create,
  show and deliver into a session): `unknown` behaves as before; the pane's root or its subagent's view
  is delivered to; anything else is held, the end-of-turn ask and
  `mail.ask.tool` alike. The courier never moves the pane.
- On the home screen after a leaving, only a doorbell ring (mail waiting)
  makes a session: create, check it is still home, `tui.session.select`,
  wait until the screen shows it and the pane is bound (≤3 s), drain, and
  only then ask. Brief and mail arrive together, with the selection of the
  conversation left. No ack means no ask and no retry until the screen
  changes. A root session the courier did not make is the user's own, and
  the path stops.

## Mail (1.x)

The courier asks at five moments: `session.created` (the brief),
`chat.message` (the user is sending anyway), `tool.execute.after` (a tool
call returned mid-turn), `session.idle` (turn end), and a wake from the
deck. Verified from the 1.19.3 source, 2026-10-22.

- Two channels: `mail.ask` runs at a turn's edges and counts as turn end;
  `mail.ask.tool` runs after each tool call. The deck holds mail for a
  working pane rather than wake it, and `mail.ask.tool` is the boundary it
  waits for. The mail is appended to the tool's result, so the model reads
  it in the same turn. This is opencode's counterpart of claude's
  `PostToolBatch` and codex's `PostToolUse`.
- Until 2026-10-22 there was no tool-boundary channel, so mail for a
  working pane waited for the turn to end.
- Mail riding along with `chat.message` is added as complete parts, with
  `id`, `sessionID` and `messageID`. Since 1.16.0, a bare part fails the
  user's whole prompt.
- `integration/midTurnMail.test.ts` pins, per agent, how a working pane
  is reached.

When ancestry cannot be determined, a session is classified "unknown", and
the courier adopts it as the root, so the pane is never unreachable. Each
ask reports its delivery target (`root`, `child` or `unknown`), fixed before
the ask. The deck hands mail only to `root`, so an unclassified root waits.

## The role

OpenCode builds the system prompt anew for every request, and a plugin can
add to it. So the role is no message: KeepDeck's plugin puts it into each
request of the pane's main conversations (`role-prompt.js`), `/new` and the
request after a compaction included. Measured on isolated copies against a
mock API on 2026-12-26 (1.19.6 and 2.6.4): one copy in each request, none in
the history.

- **1.x:** `experimental.chat.system.transform`. The launch hands the role
  over in `OPENCODE_KEEPDECK_ROLE`, on local panes from 1.1.20 on. That is the
  first release that names the conversation to the hook. Without it a subagent
  would get the role too.
- **2.x and Native:** the hooks `context`, `compaction` and `generate`
  (`system-text.js`); a title has a hook of its own and gets no role. One
  server holds several panes' conversations, so the launch gives the role to
  the pane's terminal, and the terminal passes it to the server over their
  private channel. The server adds it to the conversation that terminal shows.
  A conversation the user left keeps its role, as its turn may still run. The
  shared config and the server's environment never carry a role.
- Only a conversation OpenCode confirms to have no parent gets it. If the
  lookup fails, that one request goes without the role, and the next one asks
  again.
- **What goes into the conversation** comes with the mail. An ask names its
  conversation (`session`), and the deck may answer with the role's core
  (`role`), which goes before the brief and starts no turn. It is a synthetic
  part on 1.x, text after the user's own words on 2.x, or the end of a tool's
  result on both. Unlike the system prompt it stays in the history. If 1.x
  refuses the write, the mail goes to the input box as before, without the
  role. Another conversation may be on screen there. The host can confirm
  that the courier took its reply. A later write failure in OpenCode cannot
  undo that acknowledgement, so a missed reminder waits for the next trigger.
- **On a shared server only the server's asks name the conversation** (a
  prompt, a tool's result). It knows whether one terminal shows it, before the
  ask and after the answer. A terminal's own asks (a turn's end, a ring, a new
  screen) bring mail and never a role, so a due repeat waits for the next
  prompt or tool.
- **After a compaction** (`session.compacted` on 1.x, `session.compaction.ended`
  on 2.x) the conversation's next ask that names it says when (`compacted`),
  and the deck answers with the core and a fresh brief together. It is said
  again until the deck takes the ask. A terminal hears it for conversations it
  does not show too, and tells it when the user comes back. Limit: the first
  2.x request after a compaction may go out before that ask, with the system
  role alone.
- **No system hook:** OpenCode runs the system hook before `chat.params` (1.x)
  and `model.request` (2.x) of the same request. A conversation that reached
  the second and never the first has no system role. The next ask says so
  (`roleMissing`), and the deck puts the whole role into the conversation.
  Not reported, as the hook did run: one request that went without the role
  because the lookup failed (the next one has it), and a role left out on
  purpose. If OpenCode did not load KeepDeck's plugin at all, there are no
  asks either: the pane has no role and no mail, and nothing reports it.
- Limit: a 1.x request for a conversation's title carries the role too. The
  hook does not say which request it is.

## Status (1.x)

Bus events from the reporter: `session.status` (busy or idle),
`session.idle` and `session.error`, plus permission and question dialogs. A
dialog raised by a child session blocks the pane too.

## Sessions, resume and fork (both generations)

Sessions are in OpenCode's SQLite database, read-only (`src/store.ts`). One
database holds the 1.x tables, the 2.x tables or both, and each opencode
reads only its own. History shows both, so before a resume or a fork the
plugin asks where the session lives (`src/whereabouts.ts`) and refuses, in
words, a session the pane's opencode would open as something else
(task-378, task-460):
- 2.x given a session only 1.x has makes an EMPTY session under its id
  (`-s` creates a missing one). While 2.x's background copy of 1.x
  sessions is still running, the copy later deletes the turns typed into
  it (measured live).
- 1.x given a session 2.x went on with opens the half from before the copy;
  1.x given a 2.x-only session exits, and a restore would start fresh.
- A session in neither set is left to opencode when it says so itself (1.x
  exits, a fork's export fails); only a 2.x resume is refused for it.
- A store the plugin cannot read leaves the answer to opencode. The path is
  the release builds' `opencode.db`; a pane under `OPENCODE_DB` or another
  channel reads another store, which the plugin cannot see.

A fork into a directory is `export → rekey → import`, run from the target,
on both generations (`src/fork.ts`; the per-generation commands and readers
are `src/forkRecipe.ts`):
- 1.x: `opencode export <id>`, `opencode import <file>`. `import` records
  the directory from its cwd. Its `Imported session: <id>` is only a
  claim: it says so for an empty clone, and for a re-import of the source's
  own id, which moves the SOURCE (measured). So the clone is exported back
  and checked: its id, its directory, every finished message and the turn
  each answer names.
- 2.x: `opencode session export <id> --standalone`, `opencode session
  import <file> --directory <target> --standalone`. Only the exact
  `Imported session: <id>` is a success; a collision exits 0 with `Session
  already exists`.
- Every id is minted again — the session, each message (and each part on
  1.x), and the links between them (`src/rekey.ts`). A tool call's id and a
  shell's id are not message ids and stay.
- A fork lands in the target or does not happen (the user's decision):
  every failure is the host's "Could not fork the session" alert. There is
  no fallback to opencode's own `--fork`, which keeps the copy in the
  source's directory (and 2.x has none).
- Before the import the minted id is checked to be free (an export of it
  must say not found): an import over an existing id rewrites that session.
  So what the import leaves under the id is the fork's own, and a fork
  refused after its import ran deletes it (`opencode session delete <id>`,
  `--standalone` on 2.x). A 2.x collision (`Session already exists`) deletes
  nothing: that session is somebody else's (measured: deleting it there
  deleted the session that had the id).
- A clone carries the root conversation only: no subagent sessions, and no
  snapshots, so diff/undo of turns from before the fork may fail in it.

## A chosen model and effort (2.x and Native)

Checked on opencode 2.6.4 and opencode-native 0.1.0-preview.6, with a `HOME`
of its own, a made-up provider and no network.

Neither client takes a model or a variant on its command line. So KeepDeck
makes the session first and the terminal opens it with `-s <id>`, as it opens
a resumed one (`src/models.ts`). Both ask the shared server through
`opencode api`, on the same recipe as a pane's (`serverRecipe` in
`src/service.ts`): the host keeps one server per plugin and refuses a second
recipe.

- **The list** is `GET /api/model` for the pane's folder, and
  `GET /api/model/default`. A server just started answers with the models
  registered so far: the account's answer and add-on plugins change the rows
  seconds later, and an early list offers models that then fail. So
  `GET /api/plugin` for the folder is asked first, until it lists something:
  it stays empty until the folder's load has ended. Seen on 2.6.4; no
  documented contract. Where the request fails or cannot be read twice, or
  stays empty for 35 s, the list is read all the same. An empty list is asked
  for again. Limit: the load does not wait for an add-on plugin still being
  installed (the first load after one is added, updated or the cache is
  cleared), so the list may lack its rows.
  Each command is a client of its own, and the server stops with its last
  client. The commands of one read therefore share a `handoff`: the host keeps
  the server from one to the next, and for 5 s after the last. Without it each
  command started a server of its own, and the list stayed empty.
- **The rows hold API keys** (`settings.apiKey`). Only the id, the name and
  the variants are taken, and no log or error repeats what a command printed.
- **The start** is `POST /api/session` with the folder and the model, sent
  once. OpenCode takes a model or a variant it does not have and repeats it
  back, so the choice is looked up in the list first.
- The terminal shows the pair, and still does after it was closed without a
  message and the server was started again. A session whose terminal never
  opened stays in OpenCode's store.
- **OpenCode's default moves.** Where the user's config names no `model`, its
  default is the model chosen last, in every folder, and a session made this
  way counts as a choice, as switching the model by hand does. With a `model`
  in the config the default stays.
- 1.x runs on no shared server: its list is empty, and a start on a chosen
  model is refused.

### What a session runs on now (2.x and Native)

The session says it, and the plugin's `model` part reads it
(`src/reportedModel.ts`). The reporter (`session-reporter-v2.js`) asks
`session.get` for its `model` once as the pane is bound, inside OpenCode's own
process, and `session.model.selected` names each new one. A read answered
after a selection, a move or the reporter's end is dropped, and a failed one is
not repeated. Checked on 2.6.4 and Native 0.1.0-preview.6 with no network, in
terminals of a shared server too.

- **A pick in the TUI is a draft.** OpenCode learns of the model or the variant
  with the next prompt, so KeepDeck hears it from then.
- A session made with no model of its own runs on the default and has none to
  tell. Only `session.step.started` names it, so it is known from the first
  step.
- A model with no variant chosen comes with the variant `default` or with none.
  Neither is an effort.
- The terminal of a shared server passes on only the events that
  `shared-panel.js` lists.
- OpenCode 1.x says nothing about its model.

### After `/new` (2.x, not Native)

`/new` and `/clear` go to the home screen, keep the model and drop the
variant: the next conversation runs on the one last picked for that model
anywhere. KeepDeck opens it on the pair of the conversation left instead
(`new-session.js`, checked on 2.6.4).

- A keymap layer of ours covers `session.new` and `session.clear` in the TUI.
  Our command notes the pair (`ui.model.current()`, a pick not yet sent
  included) and returns `false`. **`false` passes the call on to the client's
  own command, and `/new` in a KeepDeck pane now depends on that.** Check it
  on each new release: by slash, by key and from the palette.
- A covering command takes the place of the client's in the palette and the
  slash list, so its entry is copied whole from `keymap.commands()`. One
  difference stays: "New session" stands above "Switch session" under
  Suggested.
- Once the pane has left the conversation, the courier makes a session on
  that pair and `tui.js` shows it, the way it does for mail
  (`courier-policy.js`). It makes none when the home composer still has the
  pair. Text the user is already typing wins, and that conversation starts
  on OpenCode's own choice. A session nobody uses stays in the history.
- **Only in the pane's own folder.** From a session of another folder `/new`
  can lead to that folder (`session.new_location: "inherit"`), so KeepDeck
  makes nothing then and the variant is lost. The folders are compared as
  OpenCode spells them. A session keeps the spelling it was made with, and
  the client uses the resolved path: a session made through a symlink counts
  as elsewhere.
- The variant is not set through `ui.model.variant`: that writes the shared
  `model.json`, so one pane would change the variant of every other.
- **OpenCode Native has none of this and loses the variant.** On
  0.1.0-preview.6 a covered command never reaches the client's own from the
  slash list or the palette, with `false`, with a promise of it, or through
  `keymap.dispatch` once ours is disabled: the user stays where they were.
  Only the key goes on. So no layer is laid there, nor where the client is
  not known to be opencode. Worth trying again on a later release.

## What OpenCode 2.x changes

Read from the 2.0.32 and 2.1.2 source, and verified live on 2.1.2
(2026-10-21) where marked.

- **Plugins.** A plugin must export `{id, setup}` or `{id, effect}`.
  A plugin given as a FILE path is dropped; a directory is required
  (live). The legacy `plugin` key still works. KeepDeck's `setup` is
  `opencode-v2.js`, the 2.x twin of the 1.x components, sharing the pane
  session, the wire, the mail ask and the doorbell with them. Read from
  the v2.1.2 source, 2026-10-22:
  - binding from `session.created`, or from a resumed pane's first session
    event;
  - the reporter forwards turn data for `session.execution.*` and `form.*`.
    OpenCode defines [execution events](https://github.com/anomalyco/opencode/blob/v2.1.2/packages/schema/src/session-event.ts#L238-L255)
    with a [position in the session log](https://github.com/anomalyco/opencode/blob/v2.1.2/packages/schema/src/event.ts#L13-L31).
    For each session the reporter remembers the highest execution
    `durable.seq` across tab switches. A duplicate or earlier position
    cannot end a newer turn or clear its required approval. When two
    numbered starts follow each other in the same session, the second
    retires the first turn's pending approvals before it reaches the deck.
    Subagents have independent positions. Only nonnegative safe integers with
    `durable.aggregateID` equal to `data.sessionID` count. Other events
    keep arrival order and leave the recorded position unchanged.
    A late ending without a usable position can still end the next turn.
  - `agent.report` with usage from `session.step.started` (the step's model
    and time), then `session.step.ended` or a billed `session.step.failed`
    (its tokens), subagents included; the conversation's own ended step is
    the context in use, and `model.list` gives the window. The model's own
    report is [above](#what-a-session-runs-on-now-2x-and-native);
  - mail through `session.synthetic` (the brief, no turn), `session.prompt`,
    `session.hook("prompt")` (riding along) and `tool.hook("execute.after")`
    (mid-turn). A pane with no conversation yet waits for its first turn.
- **Which session is on screen (task-436).** The 1.x rules, on 2.x's two
  processes. Measured on 2.1.2, 2026-10-24: the TUI spawns `opencode serve`
  as its child, so the server plugin's `process.ppid` is the TUI; `/new` is
  a new HOME TAB, and the session tab left behind runs its turn to the end.
  - `tui.js` is the 2.x TUI plugin (`{id, setup}`). 2.x loads a plugin
    directory's `tui` entry by itself, so the launch is unchanged; 1.x never
    loads it. It polls `ui.router.current()` (no change subscription) into
    the same `foreground.json`, and its `setup` returns the cleanup 2.x
    calls on reload.
  - `opencode-v2.js` starts the follower with the parent's pid, and returns
    a cleanup that stops the bus, the doorbell, the screen watch and any
    call the deck tools still have open.
  - Leaving stops nothing on 2.x (user decision): `leaving.js` gets no
    `interrupt`, so on the home screen the pane lets go at once
    (`session.unbound`) and the tab runs on. Another session on screen moves
    the pane there (`session.bound`, source `resume`).
  - While the screen is known it alone decides: an unbound pane neither
    binds to nor forwards the events of a background tab.
  - Mail follows `courier-policy.js`, as on 1.x: only into the session on
    screen, and after `/new` a ring makes a session in the left one's agent
    and model (without a ring too, see "After `/new`"). The 2.x server plugin cannot navigate, so the courier writes
    `show.json` (`show-request.js`) and `tui.js` shows it, only while the
    home screen is up.
- **Approval (OpenCode Native).** The Rust client asks before it runs the
  TUI part of a plugin the user's configuration does not name, and
  `OPENCODE_CONFIG_CONTENT` does not count as the user's (read and measured
  at `cli-rs-v0.1.0-preview.6`). The answer holds for one build of the
  plugin's files, so each KeepDeck update would ask again. A local Native
  pane therefore also names the plugin in `OPENCODE_CLI_CONFIG_CONTENT`,
  laid over `cli.json` (`src/screenPlugin.ts`), and nothing is asked. That
  list REPLACES the file's own, so it carries the user's plugins as they
  stand at launch. Limits: `plugin add` or `plugin remove` run inside the
  pane can write KeepDeck's entry into the user's `cli.json` (measured); it
  does nothing outside a pane. OpenCode asks after all when the user sets
  that variable themselves or `cli.json` cannot be read. The TypeScript
  client never asks (2.6.4), so it is given no such list.
- **Who reports (OpenCode Native).** The Rust TUI runs our TUI plugin in a
  child, the JS host. When the host sends nothing for 1000 ms while an event
  waits, the TUI starts a new one and goes on (seen live on
  `0.1.0-preview.6`, 2026-12-22). KeepDeck pins a pane to its first
  reporting process, so the plugin names the TUI, its parent
  (`terminalPid` in `foreground.js`). Naming the host's own pid made
  KeepDeck refuse every report after a replacement: the pane read Working
  for good and its mail stayed queued. Limit: a turn that ends while no host
  runs is not heard, and the pane reads Working until its next turn ends.
- **Config dir.** `OPENCODE_CONFIG_DIR` REPLACES the user's global config
  on 2.x instead of adding to it (live), so KeepDeck does not set it there.
  Skills go through the `skills` config key, and 2.x lists them under its
  own `/skills`, so the per-skill palette commands 1.x needs are not made.
- **Database.** 2.x adds `session_v2` tables to the same `opencode.db`
  and imports 1.x sessions ONCE. A session made on 1.x afterwards is
  never imported (live), so history reads both (`src/history.ts`, rules
  in `src/historyMerge.ts`):
  - the shape (1.x, 2.x, both) is read from `sqlite_master` on every
    reading. `session_message` alone is not 2.x, 1.19.3 makes it empty;
  - an id 2.x has is read from 2.x, title, directory and archive
    included. A 1.x-only id is listed only if it was created after the
    import's `kv` marker `migration.v1-v2`: 2.x deletes leave the 1.x rows
    behind. While the import runs, every 1.x session stays and the listing
    is partial, so nothing is pruned;
  - the fingerprint is the newer clock of the two, plus the 1.x newest part
    time and the 2.x `event_sequence.seq`. The part time is read only for
    sessions 1.x touched after the import: reading it for all costs seven
    seconds on a real 10 GB store, the 2.x side about a millisecond;
  - a transcript is the 2.x messages, then the 1.x messages 2.x lacks. A
    1.x compaction summary is dropped when 2.x holds its compaction: the
    import folds it into that row;
  - limit: a 1.x rename or archive of an imported session does not show.
    1.x does not timestamp either.
- **Server.** KeepDeck owns one local `opencode serve` per plugin ID.
  The service runs outside the terminal. The plugin registers the tools
  in the service, then routes requests by session to the connected TUI.
  Only the terminal calls KeepDeck's MCP socket.
- **Remote.** `attach` is gone; it is now `--server <url>` with
  `OPENCODE_PASSWORD`.
- **Fork.** `--fork` is gone; KeepDeck forks by `session export`/`import`
  (see "Sessions, resume and fork").
- **Status.** Events are new (`session.execution.*`, `permission.*`,
  `form.*`).
- **Skills.** There is a `skills` config key, which can replace
  `OPENCODE_CONFIG_DIR`.
- **Session id.** `-s <id>` creates the session if it is missing, but
  only at the first prompt: the only check is the `ses` prefix (task-382,
  measured). A resumed 2.x pane gets its id twice. `-s` is for the TUI.
  `KEEPDECK_OPENCODE_SESSION` is for the plugin, which runs in the child
  `opencode serve` and never sees `-s`. The plugin binds the pane to it
  before anything starts (`opencode-v2.js`), so mail reaches a resumed pane
  at once instead of waiting for its first event. A fresh pane is not given
  an id yet: an early brief needs the plugin to create the session, and a
  later `/new` and prompt reuses a minted id (measured, task-436).
- **Mail.** A session inbox over HTTP with `steer` and `queue` modes would
  let mail land mid-turn without touching the input box.

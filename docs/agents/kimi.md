# Kimi Code

Checked 2026-10-19 against Kimi Code 2.2.0, both the native binary and the
source of the `MoonshotAI/kimi-code` repository. Updated 2026-11-23 against
2.7.2 for the plugin API, launch, steering, sessions, fork and usage.
The terminal and goal checks used native 2.10.0 and 2.10.1 on 2026-12-15.

## No per-spawn hook door

Claude Code takes hooks from `--settings` and Codex takes them from `-c`.
Kimi has no flag or env that adds hooks for one process. KeepDeck instead
installs two **companion plugins** into the user's Kimi home. They are inert
outside a KeepDeck pane: the scripts do nothing without KeepDeck's env.

- `keepdeck-session-reporter` runs the shared reporter scripts on these
  events:

  | Event | Script | Asks for mail |
  |---|---|---|
  | `SessionStart` | session hook, then status hook | the status hook |
  | `UserPromptSubmit` | status hook | yes |
  | `Stop` | status hook | no |
  | `StopFailure` | status hook | no |
  | `Interrupt` | status hook | no |
  | `PermissionRequest` | status hook | no |
  | `PermissionResult` | status hook | no |

- `keepdeck` carries the pane's MCP servers (see below).

`keepdeck-teams`, a skill that told every starting session to read its mail,
is retired: `SessionStart` brings that mail itself. The setup takes it out.

Installation goes through a short-lived `kimi web` server and its public
plugin API: `GET /api/v1/plugins`, `POST /api/v1/plugins {source}`, and
`POST /api/v1/plugins/<id>:enable` and `:remove`. The API needs the bearer
token from the server's banner and exists since Kimi 0.36.1. It replaced the
`--debug-endpoints` RPC. Since 2.7.0 the list entries and the install answer
name three fields in snake_case (`display_name`, `has_errors`,
`original_source`) where older versions used camelCase; the installer reads
both, in the one function that reads a plugin's shape (`pluginSummaryOf`).
Since 2.10.1 the server answers a page of another scheme than http(s) only
when `KIMI_CODE_CORS_ORIGINS` names its origin, and the packaged app's page is
`tauri://localhost`; the installer starts the server with the page's own
origin there. A dev build, served over http from loopback, does not need it.
The code is in `manager.ts`, `serverManager.ts` and `serverWrapper.ts`.

## Launch

`stageLaunch` in `index.tsx` is what every launch carries, through the
shared `launchPlans`. Resume adds `--session <id>`; fork clones the session
and adds `--session <new id>`. The launch carries:

- `--skills-dir <dir>`, once per folder, when KeepDeck has staged skills
  (`src/skills.ts`). The flag **replaces** Kimi's own skill discovery rather
  than adding to it, so the launch names the folders Kimi would have found
  too: the project's `.kimi-code/skills` and `.agents/skills`, the staged
  library, then `$KIMI_CODE_HOME/skills` and `~/.agents/skills`. Of two skills
  with one name the folder named first wins: the project's, then the
  library's, then the user's. Kimi reads a relative folder at the project's
  root, also from a subfolder, and passes over a missing one. With nothing
  staged there is no flag. What the flag still costs: Kimi lists the project's
  skills as the user's, and (by its code) does not read skills of additional
  workspace folders. `.agents/skills` also holds the links KeepDeck plants for
  Codex: in one workspace they are the same skills, listed once; where two
  workspaces share a folder, the other one's show up too, and win a name.

  Since 2.6.0 Kimi watches the folders: when KeepDeck restages the library
  under a running pane, the new listing reaches the model at its next turn.
  That watcher is the only way a long running conversation learns of a new
  skill, so KeepDeck leaves `KIMI_CODE_WATCH` unset. The same watcher,
  firing while Kimi restores a long session (5–15 MB of wire was measured),
  makes Kimi write a record of its own, read it back as another client's,
  and exit with "Session was updated by another client" — an upstream race
  (`MoonshotAI/kimi-code#4505`). KeepDeck resumes such a pane once more,
  quietly; the second start passes.
- `--auto` for permission-skipping panes: Kimi's never-ask mode, what YOLO
  means for every agent. Kimi's own `--yolo` is "ask when needed" — it still
  asks before dangerous commands, sensitive paths and the user's ask rules,
  and the model may put questions; deny rules bind both, and since 2.4 a
  plan still asks for review (task-577). The pane's YOLO badge follows the
  main agent's `permission.set_mode` in `wire.jsonl`, mapped by meaning:
  `auto`→yolo, `yolo`→auto, `manual`→ask.
- `--session <id>` to resume or to open a fork.
- `KIMI_CODE_TRUST_WORKSPACE=1` as an env **default**, so a value the user
  set wins. Since 2.2, Kimi stops every directory it has not seen on a
  blocking "Trust this folder?" prompt. Trusting the directory also lets
  Kimi start that project's own MCP servers (`.kimi-code/mcp.json`,
  `.mcp.json`), eagerly, before any session exists. That was accepted as a
  product decision.

Kimi has no flag for injecting MCP servers. They all come from the companion
`keepdeck` (`src/mcp.ts`): a plugin's `mcpServers` load beside the project's
`.kimi-code/mcp.json`, which is the user's own and which KeepDeck does not
touch (probed on 2.10.2). The companion is one per Kimi home and its list is
fixed, so it has two servers, and what each runs in a pane is named in the
pane's environment. In a Kimi that KeepDeck did not start the variables are
absent, and `mcp.sh` is a server with no tools.

- `keepdeck` (`KEEPDECK_KIMI_MCP`) is KeepDeck's own server. Its tools are
  `mcp__plugin-keepdeck_keepdeck__<tool>`.
- `library` (`KEEPDECK_KIMI_LIBRARY`) is every library server of the pane's
  workspace as one. The manifest asks the host for that: `integration.mcp`
  with `library: "joined"`. KeepDeck runs the servers and names a tool
  `<server>.<tool>`; Kimi makes that
  `mcp__plugin-keepdeck_library__<server>_<tool>`.

They are two so that a slow library never holds up KeepDeck's tools. Kimi cuts
a name past 64 characters and ends it in a hash, which leaves 33 for a tool of
KeepDeck's and 34 for `<server>_<tool>`; a cut name still works.

Kimi holds a session's first request for its MCP servers and freezes the
session's tool list then. Its own wait is 2 s, once when the session is made and
once before the turn (measured on 2.10.2), so a pane with a library gets
`KIMI_MCP_STARTUP_WAIT_MS=6000` as an env **default**, unless `config.toml` sets
`startup_wait_ms` under `[mcp]` (Kimi lays its env over that file). It is an
upper bound, and Kimi goes on as soon as every server has answered. KeepDeck
answers for the library after 5 s at the latest, with the servers that are
ready. A server that failed is left out, and KeepDeck's log says so; a late one
goes on starting, and if it is up within KeepDeck's 15 s it is there for the
next session in that pane. A session older than a tool's name, resumed, is told
of the new one, and a model with `dynamically_loaded_tools` loads it (probed on
2.10.2). A model without it (`kimi-for-coding-highspeed`) cannot call it until a
new session.

What it costs:

- Without the companion a pane gets no MCP servers from KeepDeck. The setup in
  the plugin's settings installs it; a newer version refreshes itself.
- KeepDeck's MCP client has no browser login. A library server that needs one
  does not work here; add it in Kimi itself.
- KeepDeck's MCP client gives a server 15 s to start and a call 90 s. A server
  that always starts slower never appears here.
- Two servers whose names and tools read the same once Kimi has turned the dot
  into `_` (`a` with `b_c`, `a_b` with `c`) give one tool: Kimi keeps the first.
- A stdio server runs as KeepDeck's child, with KeepDeck's basic environment
  and its own variables, not with the pane's.

Builds up to 0.41 planted the library's servers as `.kimi-code/mcp.json` in the
pane's directory. KeepDeck takes those files back at its start, only where it
can prove the file is still the one it wrote.

Kimi starts every child detached on macOS and Linux (`detached ??
!isWindows` in its host process service), MCP servers included, so its
keepdeck shim runs in a session of its own with kimi as its parent. That is
why a pane's MCP client counts when its PARENT runs in the pane's terminal
(see [README](README.md), report origin). Verified live on 2.2.0
(2026-10-20, task-424).

## A chosen model and effort

Checked on 2.11.0 with a `HOME` of its own, a made-up provider and no network.

Kimi has no flag for the effort of a new session. So KeepDeck makes the
session first and the terminal opens it with `--session <id>`
(`src/prepare.ts`). It asks `kimi acp`, one child the host keeps for all
panes (`exec.servers` in the manifest):

1. `session/new` with the pane's folder by its **real path**. Kimi's terminal
   refuses a session made under another spelling; started through a symlink it
   opens one made under the real path.
2. `session/set_config_option`, `model`, then `thinking` for the effort. The
   levels depend on the model, so the model goes first. Each answer lists the
   options as they stand, and the start goes on only if the value asked for is
   there. An unknown model is error -32603, an unknown effort -32602.
3. `session/close`, also after a failure: two processes must not hold one
   session.

- The first request of a child took about 2 s, a session 0.1 to 0.6 s.
- The footer shows the pair, and still does when the terminal is closed
  without a message and the session is opened again.
- `config.toml` is not written. A model added to it while the child runs is
  taken.
- Without an effort Kimi chooses one itself.
- A session whose terminal never opened stays in Kimi's store.
- The child gets none of KeepDeck's variables, so the companion's hooks are
  silent in it.

The list (`src/modelList.ts`) is `kimi provider list --json`. Its `providers`
hold API keys, so only `models` is read and nothing of the output is logged.
A row's `overrides` beat its own fields, as they do in Kimi: an effort they
leave out is refused. "off", and the "on" of a model that thinks without
levels, are not offered.

### What a session runs on now

The main agent's wire says it, and the plugin's `model` part reads it
(`src/reportedModel.ts`). `profile.bind` opens a session with `modelAlias` and
`thinkingEffort`, at its first prompt when it is a new one. A switch writes
`config.update` at once, with no turn: `/effort` the effort alone, `/model` the
model with the effort of before and then the effort it changes to. KeepDeck
hears it at its next read of the wire. Checked on 2.11.0 with no network.

- The model and the effort are held apart, and a record with either one
  replaces the effort. A model with no effort leaves none. An effort with no
  model before it in the file says nothing.
- Records written before KeepDeck reads the wire tell of the past and only
  fill what is held. A `usage.record` with `usageScope: "turn"` on the same
  model then confirms the pair. A compaction's (`session`), a prediction's
  (`prediction`, written since 2.7) and one of another model do not.
- The effort can be `off`, which `agent.models` does not list.

## `/new` binds the pane to the new session

`/new` and `/clear` fire SessionStart at once with `source: startup` from
the pane's own process (2.3.0). The deck used to refuse that as a second
session (`second-startup`), and the pane stayed on the old one.
`src/binding.ts` says such a startup is the user's new conversation: in the
pane's process only the user's own new sessions report `startup` (`/new`,
`/clear`, the model switch's "new", the session picker's fallback).
Subagents report `SubagentStart`, and `/fork` reports its root as `resume`.
A nested `kimi -p` or `kimi acp` from the agent's Bash tool or the user's
`!` stays refused: kimi spawns that shell detached (`buildSpawnOptions`,
`detached` on everything but Windows), so it is another process group, and
the MCP servers are detached as well (measured on 2.3.0). The residual risk:
a root session made by a child kimi starts in its own group, or a future
same-process root creator, would be accepted too (task-450).

`/fork` (since 2.3.0, still so on 2.7.2) creates a root session and fires
SessionStart with `source: resume` from the pane's own process while the TUI
stays on the original. The deck reads `resume` as a swap, so the pane moves
to the fork the user is not in (task-454). A real switch into the fork
through `/sessions` reports the very same, so nothing in the report tells
the two apart.

## Hook output: what Kimi reads, what it drops

This is a design choice of Kimi's, not a bug, and the reason several things
that work on other CLIs do not work here.

- `SessionStart` takes `hookSpecificOutput.additionalContext` since 2.9.0
  (MoonshotAI/kimi-code#5509). The model sees it from the session's first
  request and the person does not. Plain text is ignored.
  Kimi runs the hooks of one event together, so one hook does both halves:
  it binds the session and only then asks (`--then`). As two hooks, the ask
  overtook the binding that queues the brief again on `/new` and `/clear`.
- `PostToolUse` can replace the tool's result (`updatedToolOutput`, 2.9.0) but
  add nothing beside it, so it carries no mail.
- Apart from these, output is consumed only from `UserPromptSubmit`, `Stop` and
  `PreToolUse`. Every other event is fire-and-forget: anything the hook prints
  is ignored.
- `UserPromptSubmit` takes `{"message": "<text>"}`, which is appended to the
  turn. It runs only for prompts of origin `user`, never for a subagent's.
- `Stop` takes only a block: `hookSpecificOutput.permissionDecision: "deny"`
  with the text in `permissionDecisionReason`. For `Stop`, "deny" means
  "do not stop", and Kimi continues the turn with that text.
- `PreToolUse` can veto the tool or rewrite its input. The reason of a veto becomes the tool's denial
  message, so it cannot carry mail without cancelling the tool.
- A root `additionalContext` and Claude-style `decision`/`reason` are
  silently ignored.
- Newer hook events (`TurnStarted`, `UserPromptQueued`, `TaskStarted`,
  `SessionHeartbeat`) are fire-and-forget. `TurnStarted` has no agent
  identity, and a subagent's turn differs only by
  `origin_name: "subagent"`. Verified live.

The renderer is `renderKimiMail` in `status.ts`.

## The role

A Kimi pane gets its role from hooks alone (`kimiRoleContext` in
`status.ts`): at `SessionStart`, on a launch, a resume, `/new` and `/clear`,
or else at the next `UserPromptSubmit`. Before 2.9.0 Kimi drops what
`SessionStart` answers, so there the role and the team brief wait for the
prompt. In both
places it is a `user` message, not a system instruction. The findings below
are from isolated copies against a mock API on 2026-12-26.

- **No launch flag.** The 2.11.0 TUI ignores `--agent-file` without a word;
  only `-p` loads the profile. In 2.12.0-canary.20261224 the TUI loads it, but
  `/new` goes back to the default agent, so the hooks would still be needed.
- **No hook in the middle of a turn.** In 2.11.0 the `additionalContext` of
  `PostToolUse` never reached a request. `PostToolBatch` exists only in the
  canary, and naming it in the manifest makes 2.11.0 drop every hook in it
  (`Ignored invalid config section hooks`).
- **No plugin `systemPrompt`.** It is one text for the whole Kimi home, so
  it would reach every other pane and Kimi runs outside KeepDeck.

A compaction removes what `SessionStart` added. The text of the original
`UserPromptSubmit` stayed in the runs checked. No `SessionStart` follows, and
Kimi reads no output of `PostCompact`. The one sign is the main wire's
`context.apply_compaction` record (`agentId: "main"`, `time`), written before
the next request. The plugin reads it from the journal, and the next
`UserPromptSubmit` brings the whole role again, with the team brief. KeepDeck
starts no turn for it. So:

- A turn that goes on after an automatic compaction finishes without the
  role if the role came at `SessionStart`: there is no hook to carry it.
- The journal is read every two seconds. A prompt sent sooner after the
  compaction goes without the role, and the one after it brings it.
- The role can stand twice, where the text of a `UserPromptSubmit` survived.

## Subagents and the anonymous Stop

`Stop` can fire at the end of a subagent's turn as well as the main agent's.
In 2.10.1 its payload includes a numeric `turn_id` and `stop_hook_active`
but lacks `agent_id`. Mail handed out at `Stop` could reach a
subagent, so `Stop` does not ask. Kimi's mail channels are
`SessionStart`, for standing context, and `UserPromptSubmit`, and a working Kimi pane is woken once its turn ends (see
[mail-delivery.md](mail-delivery.md)). The channels are read from the
companion manifest, so the manifest is the one list.

## Status

The [Kimi plugin](../../plugins/kimi/src/status.ts) reads the [OSC 7501](program-status.md)
root with `app=kimi-code`. It can show work, questions, approvals, cancellation,
failure and completion even without the companion. This root describes the
foreground turn. Kimi can report `done` while a detached command is running
or just before another goal turn starts. With OSC alone a pane can briefly
show completion, then return to working when the next report arrives.

The [main journal](../../plugins/kimi/src/tail.ts) supplies additional context
and works alongside hooks when OSC is unavailable.

- `UserPromptSubmit` starts a user turn. A main `turn.prompt` also covers
  automatic turns. `turn.ended` reports completion, cancellation, a blocked
  prompt or failure. A completed turn with `continuation=turn` keeps work open.
- `goal.create`, `goal.update` and `goal.clear` track the active goal.
  Counter updates leave its status unchanged. Even `continuation=none` can
  precede another [goal turn](https://github.com/MoonshotAI/kimi-code/blob/a0315bcad0ffa29985da02296cf2f2f53a1a45b4/packages/agent-core-v2/src/features/goal/goalService.ts#L649-L682).
  An active goal holds successful endings. A goal that stops between turns
  releases the held result. A goal completed inside a turn waits for the
  remaining answer. Cancellation and failure take effect immediately.
- `task.started` and `task.terminated` bracket detached work. If the terminal
  finishes first, the journal can restore working while the task is still open.
- `PermissionRequest` and `PermissionResult` identify the main agent through
  `agent_id`. The journal matches foreground questions to their tool results.
- Several approvals can be open at once (parallel tool calls, subagents). Kimi
  shows them one by one, but the root says `blocked` once and does not repeat
  it (read from the 2.11 source). So while the root is blocked, neither a
  `PermissionResult` nor a key ends the wait; the next root record does.

An external `Stop` hook can start a new turn after a completed one. The
next `working` or `turn.prompt` restores activity even if a completion
notification already went out.

## Steering

Plain Enter during a running turn queues the input for the next turn.
Ctrl+S steers it into the running turn. Kimi also steers automatically in
its tower and WaitFor modes. `UserPromptSubmit` has an `is_steer` field;
2.2.0 set it only to `false`, and since 2.5.3 it is live. 2.7.0 added a
"Follow-up behavior" setting and a server-side
`POST /api/v1/sessions/{id}/prompts::steer`. KeepDeck uses none of them: its
mail reaches a kimi pane only through `UserPromptSubmit`.

## Sessions

The store is `~/.kimi-code/sessions/<bucket>/session_<id>/`, with
`state.json`, `agents/<name>/wire.jsonl` per agent, blobs and logs. A TUI
directory's bucket is `wd_<slug>_<sha256(path)[:12]>`, derived by Kimi's
`encodeWorkDirKey` (`_base/utils/workdir-slug.ts`, unchanged since 2.2.0):
the path normalized (backslashes made slashes, trailing slashes dropped), a
run of odd characters made one dash, dashes trimmed before and after the cut
to forty, and "workspace" for an empty slug. Kimi keys a directory by its
real path. Since 2.5.0 a workspace made in Kimi's web or desktop app files
its sessions under `wm_<uuid>`, laid out the same way.
`--session <id>` resolves ids through `~/.kimi-code/session_index.jsonl`.
Since 2.2 a plain TUI creates its session lazily, on the first prompt, while
`--session` and `--continue` create theirs at once.

`state.json` names the directory as `workDir` in older sessions and `cwd`
since 0.38. Version-2 metadata also carries its own `id`, which Kimi trusts
over the folder name.

## Fork into another directory

Kimi's own `kimi fork` stays in the same directory, so KeepDeck clones the
session itself (`fork.ts`, with the rules in `forkRebase.ts`). On 2.2 three
things remember the old place, and all three are rewritten in the clone:

1. `state.json`: the directory, the `id`, and every agent's `homedir`.
2. Every agent's wire: `runtime.set_binding.workspaceId`. Kimi before 2.5.0
   asserts it against the session's workspace on restore and refuses to
   start otherwise. Since 2.5.0 the record is no longer written and nothing
   reads it; `environment.set_binding` took its place, and it carries a path
   only for a non-local environment. The clone still rewrites the old record
   for sessions an older Kimi made.
3. The main agent's wire: the rendered system prompt (working directory,
   directory listing, AGENTS.md), saved as `profile.bind` and, by older
   versions, as `config.update` with a `systemPrompt`. It is replayed on
   every resume. The clone replaces `profile.bind` line for line with an
   empty `config.update`, a no-op, and strips the profile fields from
   `config.update`. With no saved prompt, Kimi renders a fresh one for the
   new directory, and the profile resets to the default.

Without a saved profile Kimi also binds the model and the thinking anew, from
the defaults of `config.toml`, whatever the records left in the wire say. So
the clone is put on the source's pair (`restorePair` in `src/prepare.ts`,
measured on 2.11.0):

1. The pair is read out of the source's main wire as Kimi folds it: the last
   `modelAlias` and `thinkingEffort` of `profile.bind` and `config.update`.
2. `kimi acp` opens the clone with `session/resume`. `session/load` would do
   too, but it replays the whole history, and the host stops a child that
   writes a line over 1 MB.
3. Model, then `thinking`, then `session/close`. Both are always set. The
   answer to `session/resume` already names them as the current ones, yet a
   terminal that opens the clone without them set anew is on the defaults,
   and with the model alone it is on that model's default effort.

A pair Kimi no longer takes, or a clone `kimi acp` cannot open, does not cost
the person the fork: it opens on Kimi's defaults, and the log has a warning.
If `session/close` fails, the fork fails and the clone is removed, since two
processes must not hold one session. The clone's prompt is rendered by
`kimi acp`, in the new directory; the staged skills reach the model as with a
session made on a chosen model.

Wires are rewritten line for line: Kimi addresses records by line number and
stops reading at the first line that does not parse. Subagent prompts are
kept, because Kimi does not re-render them. The original session is never
modified. Verified live on 2.2.0.

## Usage

- Tokens and context come from the wire's `usage.record`, which names the
  alias of the model it ran on. The window the context is measured against
  is that model's, from the `[models."<alias>"]` tables of Kimi's
  `config.toml`, taken as Kimi takes them: the `overrides` block over the
  row's own fields, `max_input_size` as the window when set, cut to
  `max_context_size`. The plugin's `src/models.ts` keeps that table,
  refreshed with each limits read. A call on one of Kimi's own models
  (`kimi-code/<id>`) is booked under that bare id. Kimi before 2.6.0 also
  wrote `llm.request`, naming the bare model id a request went to; a call
  under a name from the user's own config is booked under the last one's
  model, or under the name itself when there is none. Its `maxTokens` was the
  request's output cap, never the window. Records with
  `usageScope: "session"` are compaction: they count toward cost but are not
  the context size.
- Rate limits are polled from `<base>/usages` with the token Kimi keeps under
  `credentials/`. The base URL and token file come from Kimi's `config.toml`,
  under `providers."managed:kimi-code"` (`base_url`, `oauth.key`). The values
  differ by login: a mainland-China login uses `api.kimi.com` and
  `kimi-code.json`, a global login uses `api.kimi.ai` and
  `kimi-code-env-<hash>.json`. The code is in the plugin's `src/limits.ts`.
  The plugin parses `config.toml` itself and asks for the usages through
  `services.http`: the host reads the token, confined to the credentials
  directory the manifest declares, and the plugin never sees it.
- `KIMI_CODE_HOME` and `KIMI_CODE_BASE_URL` apply as they do for Kimi. The
  manifest declares both (`env`); the credentials directory and the extra
  origin are resolved from them once, at startup. History lists the store
  under `KIMI_CODE_HOME` too. A fork of such a session is refused when it
  writes, because writes stay limited to `~/.kimi-code`.

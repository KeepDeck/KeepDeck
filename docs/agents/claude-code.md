# Claude Code

Initial checks used Claude Code 2.1.302 and 2.1.303 in October 2026.
The terminal and goal checks used the native 2.1.347 CLI on 2026-12-15.

## Per-spawn injection

Claude takes everything KeepDeck needs on the command line of one process.
Nothing is written to `~/.claude`.

- `--settings <inline JSON>` arms the reporters. Hooks in it **merge per
  event** with the user's own settings (verified on 2.1.198). Each hook is
  in exec form, `{command: "/bin/sh", args: [script, "claude", …]}`, so no
  shell parses the script's path. `args` exists since 2.1.139; 2.1.138
  ignores it and runs the bare `/bin/sh` on the hook's JSON (measured), so
  KeepDeck needs claude 2.1.139 or newer. The reporter's identity is
  unchanged: the script's parent is claude itself (verified on 2.1.303).
  The `statusLine` key does not merge, so KeepDeck takes it, and its
  reporter runs the user's own statusLine at runtime and passes its output
  through. `statusLine` takes no `args`, so it stays a shell string.
- `--plugin-dir <dir>` loads the shared skills as a local plugin. The plugin
  builds that directory itself in its own workspace directory
  (`src/skillsPlugin.ts`: `.claude-plugin/plugin.json` and `skills/`, a copy
  of the host's staged skills view made with `fsWrite.copyDir`, published
  whole). A pane starting with unchanged skills copies nothing: the view's
  fingerprint file comes along in the copy, and a directory whose stamp and
  copied fingerprint match is left as it is (plugin API 76, task-574).
  The copy carries every file beside each `SKILL.md`; between plugin
  API 73 and 74 the directory was built from each `SKILL.md`'s text, and
  claude lost a skill's references and scripts (task-545). A symlink to the
  view would not do: claude 2.1.312's own check of a plugin folder does not
  count a skill reached through one (read in the binary, not probed). It is
  additive next to the user's installed plugins, and the skills appear as
  `keepdeck-skills:<name>`.
- A second `--plugin-dir` loads KeepDeck's Mod (`resources/keepdeck-mod`,
  plugin `keepdeck-reporter`), and the inline settings keep it on with
  `enabledPlugins: {"keepdeck-reporter@inline": true}` even where the user
  switched it off. The bare name does not override a user's `false`.
  Verified live. The user's `disableAllHooks` and simple and safe modes are
  left alone, and a managed policy wins.
- `--mcp-config '<json>'` injects KeepDeck's MCP servers.
- `--dangerously-skip-permissions` for permission-skipping panes; the plan
  says it starts in YOLO (`yoloSwitch`, plugin API 77).
- `CLAUDE_CODE_DISABLE_ARTIFACT`, from a plugin setting, passed in env.
- `--model <id>` and `--effort <level>` for a new conversation with a chosen
  model. With an effort the inline settings also carry
  `env: {"CLAUDE_CODE_EFFORT_LEVEL": ""}`: that variable in the user's own
  settings outranks `--effort`, and emptied it does not (verified on
  2.1.358). It is never set to the level, which would lock `/effort` for
  the session. A resumed or forked conversation gets the effort alone, see
  [below](#the-effort-of-a-resumed-conversation).

The pane's YOLO badge follows the mode claude itself reports: every
main-agent hook but `SessionStart` carries `permission_mode`, the EFFECTIVE
mode. A flag that settings disabled (`disableBypassPermissionsMode`) arrives
as `auto` or `default`, and a shift+tab switch shows at the next hook
(probe-verified on 2.1.316, task-577). Until the first prompt the pane shows
the launch.

`stageLaunch` in `src/index.ts` is what every launch carries, through the
shared `launchPlans`.

## The effort of a resumed conversation

Claude brings a conversation back on the model of its last turn and forgets
the effort: it goes on at the user's saved default. This is so for `--resume`
with and without `--fork-session`. The status line says both values, also
after a `/model` or `/effort` with no turn after it, within about a second. So
KeepDeck keeps what it last said with the conversation in the session journal
and passes the effort back as `--effort`. Checked on 2.1.358 with no network
and a stub API:

- `effort.level` is `low`, `medium`, `high`, `xhigh` or `max`, and `--effort`
  takes each. On a model without levels it is absent. `ultracode` shows as the
  level under it and is not brought back.
- No level stops a start. An unknown one is ignored. One that the model does
  not have becomes the nearest it has, or nothing on a model without levels.
- `model.id` keeps its context suffix, as in `claude-opus-4-6[1m]`.
- **`--model` is not passed.** The status line names the model of the moment.
  Under `opusplan` that is Opus in plan mode and Sonnet otherwise, with nothing
  to tell `opusplan` by. Given back, it would hold the conversation on one of
  them.

Two cases stay as Claude leaves them:

- `/model` with no turn after it: the conversation resumes on the model of its
  last turn.
- A conversation started on Sonnet by choice, while the user's own setting is
  `opusplan`: resumed in plan mode it runs on Opus.

## Models

`src/models.ts` reads the list that Claude's own `/model` shows, from a
short print-mode run in the pane's folder. Checked on 2.1.358 with a fresh
`HOME`, a made-up API key and no network, where it took 18 s:

```
claude -p --input-format stream-json --output-format stream-json --verbose
  --settings '{"disableAllHooks":true}' --strict-mcp-config --no-session-persistence
```

- Stdin is two `control_request` lines, `initialize` and `list_models`. Both
  answers carry `models`; `list_models` counts, and `initialize` stands in
  where that one fails. No turn is made and no login is needed.
- `disableAllHooks` keeps the user's hooks from running.
- `--strict-mcp-config` keeps the MCP servers of the user, the project and
  the installed plugins from starting. Without these two switches a user's
  `SessionStart` hook, a user's server and a plugin's server all started;
  with them none did.
- `ENABLE_CLAUDEAI_MCP_SERVERS=false`, in env, is for the connectors of the
  user's claude.ai account (not checked: that needs a login).
- `--no-session-persistence` keeps the run out of the session store.
- A row has no field for its version: it is read from the description
  ("Opus 5.6 · For complex work…"), and left out when that has another form.
  The rest of the description is what the model is for; one that does not
  open with the model's name, as the `default` row's, is kept whole.

While it runs, `claude agents --json` lists it as an `interactive` session
with an id of its own.

## Team roles

On local Claude Code 2.1.358 or newer a team launch adds
`--append-system-prompt-file` and `--system-prompt-snapshot off`. The plugin
writes the role to a private file in the workspace plugin directory. Its
content hash keeps simultaneous plans separate. Only the path appears in
the arguments. The second flag lets a resumed or forked session take the
instructions for this launch. The role also survives compaction and
`/clear`. Editing the catalog leaves a running process alone.

SessionStart, UserPromptSubmit and PostToolBatch can carry a pending
reminder. Stop cannot start another turn for it. When the CLI version is
older, unknown or the file write fails, the same hooks supply the full
role on entry and after compaction. When the combined role and mail would
exceed Claude's limit of 10,000 UTF-16 units per `additionalContext`
string, KeepDeck retries with the role alone and queues the mail for the
next eligible hook.

When the role or reminder itself exceeds the limit, the plugin sends it
intact. [Claude saves the hook output](https://code.claude.com/docs/en/hooks#json-output)
and shows a preview with a path. The preview asks the agent to read the
whole file before acting, or to pause and tell the user if it cannot.
A separate warning tells the user that Claude may need read permission.
Once the local bridge accepts the response, KeepDeck stops retrying that
role on every tool batch. The bridge accepts it before writing the HTTP
reply, so KeepDeck cannot confirm that the CLI received the response or
that the model read the file.

## Hooks

The reporter scripts are the shared ones from `resources/reporters/`.

| Event | Used for | Asks for mail |
|---|---|---|
| `SessionStart` | session identity (session hook), and the team brief | yes |
| `UserPromptSubmit` | turn start | yes |
| `PostToolBatch` | mid-turn mail; fires once per batch of tool calls | yes |
| `Stop` | collect mail and record a possible end of the main turn | yes |
| `StopFailure` | turn failed | no |
| `Interrupt` | cancellation of the current main prompt | no |
| `Notification` | fallback waits: only `permission_prompt` and `agent_needs_input` | no |
| `PostToolUse`, `PostToolUseFailure` | an approval was resolved | no |
| `SubagentStart`, `SubagentStop` | brackets for agents running beside the main thread | no |

Notes:

- **Interrupts.** The plugin checks `prompt_id` when available so an
  asynchronous `Interrupt` for an earlier prompt cannot end a newer one.
  The Mod also reports Esc. Without it the plugin can recover an interrupt
  from the transcript.
- **Subagent hooks carry `agent_id`.** With hooks alone, a subagent's
  `PostToolUse` can clear a wait because `Notification` carries no agent id.
  An active terminal dialog keeps its wait across tool completions.
  Subagent events never collect mail.
- **Mail continues the turn.** A `Stop` reply can provide more work.
  KeepDeck can deliver mail while waiting for the actual turn result.

## Terminal status

The [Claude plugin](../../plugins/claude/src/status.ts) listens for the
[OSC 7501](program-status.md) root with `app=claude-code`. This works even
without the Mod and settings hooks. The terminal stays `working` while
Claude checks a goal, retries an unmet goal or waits for a background
command that will wake the session. A foreground answer can finish first.
The plugin keeps that confirmation in case the terminal withdraws its report.
A root `clear` alone supplies no verdict.

Until Claude sends a root, its `permission_prompt` and `agent_needs_input`
notifications can report a wait. Once a root arrives, it owns the dialog
and its dismissal. A delayed permission reminder can therefore neither
replace a question nor reopen it after the person answers. A root `clear`
or loss of the terminal screen returns reporting to the hooks.

A new main prompt can start after the previous root settled, or after the
previous prompt's answer was confirmed while its root stayed active.
If the new prompt receives a reminder with its own `prompt_id` before any
root for that turn, the hooks take over. A working or blocked root arriving
before the submit hook already covers the turn. A startup idle can arrive
after submission and leaves that prompt eligible for its own reminder.
Claude sends no heartbeat during work. Without a withdrawal or a new turn,
silence on OSC cannot distinguish a lost report from continued work.

At launch, a root `blocked` with explicit `kind=permission` can be the
folder trust dialog. KeepDeck shows Needs approval until the same terminal
reports `idle` or its main agent reports `SessionStart(source=startup)` for
the current conversation. Either confirmation shows Ready without starting
a turn, including after a root `clear`. On `source=resume`, the terminal's
`idle` confirms dismissal. The first idle prompt, evidence of work, or a
change of conversation ends this special handling.

`blocked` distinguishes questions from permission requests. Returning to
`idle` during work signals interruption. An `idle` after a result preserves
that result. Named reports, including background task cleanup, leave the
main status alone. If the CLI never probes for support, check
[`CLAUDE_CODE_DISABLE_TERMINAL_TITLE` and tmux](https://code.claude.com/docs/en/terminal-config#see-session-status-in-your-terminal).

## Confirming completion during `/goal`

Claude can fire `Stop` several times in one turn while it checks a goal.
Each stop remains a mail opportunity. The terminal can confirm completion
independently. The fallback pairs a main-agent `Stop` with a later
confirmation and checks for background agents that can wake the main thread.

- **With the Mod**, a main `turn.start` and matching `turn.complete` with
  `reason: "answer"` produce `KeepDeckTurnComplete`. An aborted turn
  produces `KeepDeckInterrupt`. Subagent results cannot confirm the main turn.
- **Without the Mod**, [the transcript reader](../../plugins/claude/src/tail.ts)
  uses `system.turn_duration` to confirm the ending. A `goal_status` record
  alone cannot settle it. If Esc interrupts goal evaluation before a
  verdict, the reader checks the linked `stop_hook_summary` against the
  pending goal and stop.

## Mod

A Mod is a JS module claude loads per spawn from a `--plugin-dir` plugin
(`hooks/hooks.json` lists `./register.js`). KeepDeck's Mod does only what
the hooks cannot; everything the hooks report stays with them, mail
included.

- **Hello.** Once per process, a `companion.hello` envelope over the shared
  wire (`resources/reporters/keepdeck-wire.js`), naming the process group
  the way the hook reporters do (`ps -o pgid= -p $PPID` from a child). The
  host counts it only for the process the pane is pinned to.
- **Esc:** `turn.complete` with `reason: "aborted"` and no `agentId`, sent
  as `KeepDeckInterrupt`. One per Esc, mid-stream or mid-tool; none for a
  stopped subagent. None either for a turn cut by a prompt sent while it
  ran: with the Mod's `session.append` hook, claude settles a turn's own
  prompt before its `turn.start`, so a
  prompt accepted while a turn is open is the next turn's, and that turn's
  `turn.complete` (same `turnId`) can arrive after it from claude's serial
  turn-event queue — stating it would end the new turn (2.1.311).
- **Accepted prompt:** `session.append`, observed after claude wrote it,
  `door: "prompt"`, origin `composer`, no `agentId`, a non-meta user row.
  Sent as `KeepDeckPromptAccepted`: one per prompt taken in, idle or
  queued; none for queue staging, plugin-origin prompts or `/compact` rows.
- **One source per process.** A process whose Mod said hello gets no
  transcript status tail; the tail reads usage records only. A process
  without the Mod keeps the tail. The plugin declares this as
  `companion: { covers: ["status-records"] }`.
- **Wake** (`wake: "companion"`). With the Mod present the deck rings the
  pane's doorbell (`mail.wake`) instead of typing. The Mod starts watching
  only once the deck accepted its hello, and polls it every
  100 ms (a Mod cannot watch a file), removes it, and submits the
  terminal's own wake line with `$.prompt.submit`. The mail still rides
  `UserPromptSubmit`'s hook and leaves the queue only then. Right after
  Esc claude refuses a plugin prompt until the user types; nothing is
  lost, the mail stays queued. A ring mid-turn queues one prompt for the
  next turn.
- **Mod limits** (2.1.303): event names and `$` calls are static literals;
  no imports outside the plugin; no `process`, `require` or global `fetch`
  (`$.env`, `$.http.fetch`, `$.fs`, `$.clock`, `$.process` instead). A Mod
  stuck in a CPU loop for 5 s is unloaded for good; a throw or a hang of a
  handler is only skipped.
- **Where Mods do not reach.** `--bare`, `--safe-mode` and
  `disableAllHooks` turn off Mods and hooks alike. On managed or
  Team/Enterprise seats claude's own guard routes classic hook events and
  prompt-context sites past user Mods; the native events the Mod uses are
  not among them (read from the binary). A managed policy can forbid user
  Mods outright; then no hello comes and the pane runs on the tail and the
  terminal.
- **Background workers.** `/bg` and `←` move a conversation into a daemon
  worker under a new id (hook `SessionStart` source `fork`, naming only the
  new id). Verified live on 2.1.303 (task-422):
  - The daemon is started from whichever pane first needs it and detaches
    (`setsid`); every worker is its own session leader under it. Each
    inherits the Mod, the hooks and the bridge of THAT pane, whichever pane
    sent the conversation to the background.
  - `/bg` ends the pane's claude (exit 0). `←` keeps it as a raw client of
    the daemon, which can switch between workers; claude reports none of
    that switching.
  - Nothing a hook or the Mod sees names the conversation a worker
    continues. Only the daemon's private `roster.json` and the copied
    transcript rows do; KeepDeck reads neither.
  - Prewarmed workers report `source=startup` before anyone uses them.

  So a worker never speaks for a pane: the bridge refuses every report from
  outside the pane's terminal (see [README](README.md), report origin), a
  refused Mod watches no doorbell, and the worker's keepdeck MCP calls are
  refused: with them it would read the pane's mail and act in its role.
  Inheriting the pane's secret does not help it, as the secret counts only
  from the pane's terminal. After `/bg` the pane shows its claude as exited,
  and Restart resumes the conversation as it stood at `/bg`; the worker goes
  on in the background and `claude attach <id>` reaches it.

Verified live on 2.1.303 against the shipped files (task-405).

## Steering

Input typed during a running turn is folded into it at the next tool batch
(`queued_command` attachments, "absorbed mid-turn"), not held to the end of
the turn. Read from the binary, not verified live. KeepDeck does not need
this for mail, because `PostToolBatch` already collects mail mid-turn.

## Sessions and fork

Transcripts live at `~/.claude/projects/<slug(cwd)>/<id>.jsonl`. When an id
collides, Claude moves the other file aside as `<id>.orphaned-…`. History
skips those files.

A project folder is named after its directory: every non-alphanumeric
character becomes `-`, and past 200 characters the name is cut there and
`-<base36 hash of the whole path>` is appended (read from the binary,
checked against folders Claude made for 321-character paths).

Fork (`src/fork.ts`), into any directory including the source's own:

- `--resume <id>` looks only in the current directory's project folder, so
  the source transcript is copied there under a throwaway id T, and Claude
  forks it itself: `--session-id F --fork-session --resume T`. F is chosen
  by KeepDeck; Claude accepts `--session-id` with `--resume` only beside
  `--fork-session`, and its own background jobs launch this way. Verified
  live.
- Claude writes F's transcript and moves the file-history snapshots to F
  itself. It does not carry the rest of the session folder: a subagent is
  looked up when it is messaged, under the CURRENT session's folder, and
  the task list (`tasks/<id>/`) is per session. So KeepDeck copies the
  folder's `subagents/`, `tool-results/`, `workflows/` and
  `custom-title.json`, and the task list, to F before the start. Verified
  live: the fork messages an old subagent and reads a spilled output after
  the source is gone.
- Histories name those files by absolute path, so every copied transcript
  has the source folder's path replaced by F's, JSON-escaped.
- T is removed once the fork reports F; while it exists Claude's history
  lists the conversation twice. Removing it at the fork's `SessionStart`
  is safe for later turns, resume, the `/resume` picker and rewind.
  Verified live. If the fork never starts, T, F's folder and F's task list
  are removed, and with them a project folder that held nothing else.
- The store must sit under `~/.claude`: the manifest's write prefixes are
  `~/.claude/projects` and `~/.claude/tasks`, so a fork of a store moved
  elsewhere with `CLAUDE_CONFIG_DIR` is refused by the host.
- Not carried: remote agents, async MCP tasks, remote-sync, auto-mode and
  recording files. They belong to jobs the source still owns. The plan
  file is keyed by its name, not the session, so the fork shares it, as
  Claude's own fork does.
- Not affected: `uploads/` is never written by local input (clipboard
  images, dropped paths, `@` mentions, read PDFs; checked live). Images
  live inside the transcript.

Claude also accepts an absolute transcript path in `--resume`. KeepDeck
does not use it.

`claude agents --json` lists live sessions (`src/liveSessions.ts`).

## Usage

- The statusLine reporter delivers rate limits, cost, model, context window
  and last-turn tokens, both on events and on a timer. It is sent once, as
  `agent.report`: `src/usage.ts` reads the numbers and
  `src/reportedModel.ts` the model and effort.
- Session token totals come from the transcript (assistant records,
  de-duplicated by message id), including subagent transcripts in
  `<transcript>/subagents/`. They are kept per model (`message.model`),
  with a count of messages: one assistant message is one call, a
  subagent's included. Messages claude writes itself (model `<synthetic>`:
  an API error, an interruption) are no call and are left out.
- Usage is booked under the model's id: the transcript's, and the
  statusline's `model.id` without its context suffix (`[1m]`), so a
  session's price and the tokens that cost it fall under one model. Before
  plugin API 80 the ledger booked under the statusline's display name
  ("Opus 5.5 (1M context)"), so older history is listed under those names,
  and its calls were counted per report rather than per message.
- Claude reports cost itself, so KeepDeck shows it. The cost is the
  session's running total and names no model; each rise is booked under
  the model the statusline names at the time, a subagent's share included.
  Cost per model is therefore approximate; tokens per model are exact.

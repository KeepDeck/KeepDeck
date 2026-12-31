# Codex

Terminal status and automatic turns checked 2026-12-15 against the
[0.177.4 release](https://github.com/openai/codex/releases/tag/rust-v0.177.4)
and the installed CLI in an isolated PTY with a local model fixture.
Earlier hook observations below were made on 0.163.0 unless noted.

## Terminal status and goals

The [Codex plugin](../../plugins/codex/src/status.ts) subscribes to
[OSC 7501](program-status.md) for `app=codex`. It reads only the root record.
Named startup dialogs have their own lifetime and cannot end the chat.

An automatic turn starts with an
[internal input](https://github.com/openai/codex/blob/rust-v0.177.4/codex-rs/ext/goal/src/steering.rs#L59-L69).
Codex [skips UserPromptSubmit](https://github.com/openai/codex/blob/rust-v0.177.4/codex-rs/core/src/hook_runtime.rs#L780-L822)
for that input. Two turns can each send `Stop` with `stop_hook_active=false`
while the [TUI keeps the goal working](https://github.com/openai/codex/blob/rust-v0.177.4/codex-rs/tui/src/chatwidget/status_surfaces.rs#L334-L348).

| Root report | What the plugin does |
|---|---|
| `working` | Start work once or resume a blocked chat. Keep `Stop` available for mail throughout the goal. |
| `blocked` | Show a question for `kind=question` and an approval wait for permission or authentication. |
| `done` / `error` | Report completion or failure unless the main chat is still running behind a side chat. The terminal supplies no error details. |
| `idle` | Mark a fresh prompt ready. An empty side chat can appear idle during a turn. In a bare terminal a direct return to idle indicates interruption. Acknowledging a previous result preserves it. |
| `clear` | An editor handoff or suspension releases the terminal. The next `working` resolves a closed terminal prompt and preserves open Plan and asynchronous questions. |

The terminal can report `working` before the first `SessionStart` after
`/new`. The host reapplies the active root after the conversation changes.
The status also works in a bare PTY without KeepDeck hook scripts.

Without an active terminal record, `UserPromptSubmit` or a main-thread
`PreModelRequest` for `sampling` opens work. Retries, tool follow-ups and
compaction requests do not start a second clock. When neither the terminal
nor the server reports work, `Stop` ends the turn unless the delivered
reply continues it. Hooks alone can report completion between
automatic turns because `Stop` carries no goal verdict.

## Approvals and `/side`

The root OSC 7501 record controls the visible approval prompt. Codex
[runs `PermissionRequest`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/tools/approvals.rs#L624-L651)
before it [chooses who decides](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/tools/approvals.rs#L711-L729).
The automatic reviewer can approve or deny the action while the terminal
stays `working`. A prompt for the user gives `blocked`, and the terminal
reports `working` again when the last prompt closes. A parallel tool's
`PostToolUse` leaves that prompt open.

The record follows the focused chat. An empty `/side` reports `idle` even
if the main turn is running. Returning can go straight from `done` or
`idle` to `blocked`. The plugin opens the turn and reports the wait together
so the tracker can distinguish it from a late hook for a finished turn.

On the [shared server](shared-services.md#conversation-status) the
[control connection](../../plugins/codex/native/subscription.rs) also reads
`thread/status/changed` for the bound conversation. This has two effects.

- **Activity.** While the main turn runs, an empty or finished side chat
  cannot interrupt it or drop an open question. The main chat's hooks and
  rollout help distinguish success, interruption and failure. With
  `/side <prompt>` there may be no intervening `idle`. If the side chat
  answers and the server then reports `systemError`, the plugin waits for
  the main chat's own result. Codex also sends this signal for recoverable
  errors. Until the server reports activity again, a later side chat result
  can look like the end of the main turn. The plugin also tracks `thread/goal/updated` and `thread/goal/cleared` because the
  server can report `idle` between turns of a goal.
- **Notifications.** `waitingOnApproval` announces a request even while
  `/side` has focus. It leaves the visible chat's activity alone. Returning
  to the prompt produces one notification across both sources. A form can
  be a question in the terminal and an approval on the server. OSC supplies
  no thread or request ID, so simultaneous prompts in different chats can
  share one notification. An asynchronous question reported by a hook
  remains independent.

Checked on [Codex 0.180.0](https://github.com/openai/codex/releases/tag/rust-v0.180.0)
in isolated PTYs with a local Responses fixture. The server reported the
hidden approval and cleared it after the answer. Automatic approval and
denial both left the flag unset. An accepted asynchronous question stayed
open over `working → idle → working` when switching to an empty side chat
and back. The [integration tests](../../integration/codexServiceStatus.test.ts)
replay the server and terminal reports through the notification producer.

Without a managed connection, KeepDeck can announce the approval only
when the terminal reports it. Codex [skips these reports](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/terminal_capabilities.rs#L590-L601)
when stdout is not a terminal or the terminal reports VTE older than 0.54.
The latter was reproduced with `VTE_VERSION=5204`.

## Questions the turn runs on beside

`request_user_input_async` returns `{"accepted":true}` at once and the turn
goes on. The terminal keeps reporting `working`, and `blocked` with
`kind=question` only once nothing runs. The pane needs its user all the same,
so the plugin reads the question from the hooks
([asyncQuestions.ts](../../plugins/codex/src/asyncQuestions.ts)). The table below follows
the 0.179.0 hook implementation.

| What happens | How it shows |
|---|---|
| Codex accepts the questions | `PostToolUse` with the tool's name, `tool_use_id` and `tool_input.questions`. A rejected call fires none. |
| The user answers | `UserPromptSubmit` whose whole prompt is a `<send_user_message_question_reply>` envelope. `questionItemId` is `["request_user_input_async","<tool_use_id>",<index>]`. |
| The user writes anything else | Codex drops every open question. |
| The turn ends, however it does | Codex drops them too. In a goal the next turn's `turn_id` is the only sign. |

- **A typed line is an answer.** With the panel open it goes into the answer;
  with it collapsed it is an ordinary message and drops the questions. The
  deck types no mail nudge while a question is open.
- **A skipped question** (Ctrl+]) reaches no hook. The pane says "Needs your
  input" until the next message or the turn's end.
- **An approval over a question** stands until it is given. The question then
  shows again, and is announced again.
- **An answer given during a long tool call** reaches `UserPromptSubmit` only
  after that call, so the pane says so until then.

## Per-spawn injection

- **Hooks:** `-c hooks.<Event>=[…]` plus a single `-c hooks.state={…}` that
  carries a `trusted_hash` for each hook. Codex refuses untrusted hooks.
  KeepDeck computes the hash exactly as Codex does (`src/trust.ts`).
  - The hash covers the hook's normalised identity, including its timeout.
    The default timeout is 600 s, except `Interrupt` and `SessionEnd`, which
    default to 1 s and are clamped to 1–3 s. A hash computed with the wrong
    timeout makes Codex skip the hook silently. Verified live.
  - The trust key is per handler: `<layer>:<event>:<group>:<handler>`.
    Two hooks on one event must be two handlers of one group, because a
    second `-c hooks.<Event>=` replaces the first. Each handler is hashed
    as if it were alone in the event. Verified live.
  - A repeated `-c hooks.state=` replaces the earlier one, so all trust goes
    in one table.
  - Hooks are **additive across config layers**. The user's own
    `config.toml` hooks run alongside KeepDeck's.
- **MCP:** one `-c mcp_servers.<name>={…}` TOML inline table per server.
  KeepDeck's own server also gets `default_tools_approval_mode="approve"`,
  here and in the shared server's thread config (`native/config.rs`).
  Without it Codex asks for approval of every tool that carries no
  annotations, so each KeepDeck call costs a reviewer request or a question
  to the user. Library servers and the servers of the user's `config.toml`
  do not get it. Role restrictions are still enforced by KeepDeck. Codex still
  asks under its strict auto review, or when the user's config sets
  `approval_mode` for a single tool (read in the
  [0.180.0 source](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/mcp_tool_call.rs)).
  The rest is verified live on 0.177.0 and 0.180.0.
- **`-c disable_paste_burst=true`.** It stops Codex collapsing fast typed
  input, such as voice dictation, into a non-editable paste placeholder.
- **`--dangerously-bypass-approvals-and-sandbox`** for permission-skipping
  panes. The pane's YOLO badge then follows the mode Codex really runs
  in: the rollout's `turn_context` records the approval policy and the
  sandbox AFTER managed requirements had their say, so a policy that
  forbids the bypass shows as not YOLO from the first turn (`src/mode.ts`,
  plugin API 77, task-577). YOLO is both halves: never asking, and no
  sandbox. The hooks' `permission_mode` is not used — codex builds it from
  the approval alone.
  A change made between turns, such as `/permissions`, is read from the
  rollout's `thread_settings_applied`, written as the change is accepted. It
  counts only when its `thread_id` is the pane's own conversation. It states
  the settings of the turns to come, so a change made during a turn shows
  before that turn ends. Read in the
  [0.180.0 source](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/session/thread_settings.rs#L189-L199),
  not verified live. Releases that do not write it still show each turn's mode.
- **`--remote <endpoint>`** for panes targeting a native server.
- **`--no-daemon`** on every local spawn, resume and fork when the binary
  reports 0.156 or later (`src/process.ts`). From 0.157 a plain `codex`
  attaches to the user's shared background daemon, which runs the pane's
  hooks and MCP children outside the pane's session, where the host cannot
  vouch for them. Any `-c` outside a short allowlist (boolean `features.*`
  toggles and two other keys) also keeps a launch off the daemon. That side
  effect is what held panes off it before; the flag states it. It is never sent with `--remote`, which Codex refuses, nor to
  an older or unknown release, where an unknown flag aborts the launch.
  The same rule is the plugin's `bare.plan` floor, so a pane whose plan
  failed still launches with it.
- **Skills:** Codex has no flag or env for them. It reads `.agents/skills`
  from its starting directory — a folder projects keep and commit their own
  skills in — so the plugin's `arm.plan` declares one symlink per skill in
  there, `.agents/skills/<name>`, to that skill in the host's bare skills
  directory. The host's cwd arming engine plants them before the spawn,
  beside the project's own skills: a same-name skill of the project's, or a
  link KeepDeck cannot show it made, stays and is reported instead; git is
  kept blind to exactly our links; and they are taken back with the
  worktree. Two workspaces sharing one directory plant there side by side,
  so codex in it sees both workspaces' skills — a set of a pane's own needs
  the app-server door (`skills/extraRoots/set`), not the directory.

`-c`, `--no-daemon` and the other flags are global and must come before the `resume` or `fork`
subcommand.

## Team instructions

A direct terminal receives the role as hook context. In a 0.180.0
loopback check, a process-wide `-c developer_instructions=…` also put
the role in title requests. The hook path kept those requests clean.

For a new shared conversation on 0.180.0 or later, the native adapter
asks the same server for the effective configuration in the pane's
directory. It preserves the user's developer text byte for byte and
adds two newlines and the framed role. A null or empty setting takes
the role alone. If the read fails, the setting is missing or malformed,
or a disabled project layer could become active during launch, the
adapter leaves the choice of instructions to Codex and uses the hooks.

A successful start establishes system coverage for that thread and
terminal. The shared process, permission probe and temporary title
threads get no pane role from the adapter. Codex may copy developer
instructions into its own internal workers. This inheritance grants
no separate KeepDeck identity. KeepDeck drops their role hook requests.

For older servers, resume and fork, the full role goes into conversation
history. A continued thread can still contain the prior developer message.
SessionStart, UserPromptSubmit and PostToolUse carry outstanding context,
even with an empty inbox. SessionStart with source `compact` restores the
full role on the history path and requests just the core when the system
text survived. Stop cannot extend a turn to deliver a role.

See [shared services](shared-services.md) for the TUI's `/new` handshake.

## The model of a new conversation

A pane started on a chosen model gets it through the native adapter, not
through flags: the adapter opens the conversation before the terminal starts.
It sends `model` and, when one was chosen, `model_reasoning_effort` with
`thread/start`, and hands the host the pair that Codex names in its reply. The
terminal opens only when that is the chosen one. An effort nobody chose comes
from the user's `config.toml` and is not compared.

Codex forgets the pair of a conversation without a message when its server
stops, and resumes it on `config.toml`. So the adapter repeats the pair in
`thread/settings/update`. **It must follow `thread/name/set`**, which creates
the conversation's file. Sent before it, the request succeeds and saves
nothing, and `thread/read` shows no difference until the server restarts.
Checked on Codex 0.180.0; the request is in the source of every supported
release. The pair saved this way includes the effort `config.toml` had at the
start.

A resume keeps the conversation's own pair. A fork is opened on the pair of
its source. `model/list` gives the models to choose from (`src/models.ts`).

### What a conversation runs on now

The server says it. The reply to `thread/start`, `thread/resume` and
`thread/fork` carries `model` and `reasoningEffort`. After that
`thread/settings/updated` carries the new pair at once, with no turn needed,
also when only the effort changed. In plan mode the effort is the plan's own.
Checked on 0.180.0 with no network; the fields are in the source from 0.177.0.

The adapter passes both on as one `agent.report` with the thread's id, the
model and the effort (`native/subscription.rs`), and `src/reportedModel.ts`
reads it. What comes before the terminal is live waits for it, apart from the
status.

- The effort is null when a conversation is resumed that nobody chose a pair
  for: Codex does not save the effort it took from `config.toml`.
- Only the subscribers of a thread hear `thread/settings/updated`. That is the
  adapter's own connection, and after `/new` the relay's. A change is taken
  only from the connection that holds the thread.

Two gaps after `/new` come from how the pane is bound to the new conversation:

- Without a relay (a pane with no role, or Codex below 0.180) the pane is not
  bound to it, so the pair of the conversation left stays shown.
- With a relay the new pair shows from the first prompt, when the pane is
  bound.

## Hooks

| Event | Used for | Asks for mail |
|---|---|---|
| `SessionStart` | session identity (handler 0); the brief again after a compaction (handler 1) | handler 1 |
| `UserPromptSubmit` | turn start, and the answer to such a question | yes |
| `PreModelRequest` | detect automatic sampling when no start was reported | no |
| `PostToolUse` | mid-turn mail and a question the turn runs on beside | yes |
| `Stop` | check mail on each turn and settle hook-only turns | yes |
| `Interrupt` | the user's Esc, at once | no |
| `PostCompact` | the context was rebuilt, which clears a recorded failure | no |

Notes:

- **Output schema changed in 0.147.0.** Codex adopted Claude's hook-output
  schema. The mail renderer chooses the schema from the CLI's `--version`.
- **Subagents** carry `agent_id` and `agent_type` in their hook payloads,
  while the main agent's carry neither. `session_id` is shared, so it does
  not tell them apart. A subagent ends with `SubagentStop`, not `Stop`, but
  its `UserPromptSubmit` and `PostToolUse` reach KeepDeck (verified live).
  They move nothing and take no mail.
- **`Interrupt`** exists since 0.150 and fires on the user's Esc on the main
  thread. Hashed with its 1 s timeout, it reports the interruption at once.
  The rollout's `turn_aborted` stays the fallback for older Codex and for
  other abort reasons.
- **SessionStart `source`** can be `startup`, `resume`, `clear`, `compact` or
  `fork`, and the deck's binding understands all of them. SessionStart runs
  at the first turn, not at process start.
- **`/new`** (0.163) makes a new thread with no hook. Its first prompt fires
  SessionStart with `source: startup` from the pane's own process, which
  the deck used to refuse as a second session (`second-startup`). The pane
  then stayed on the old one. The session reporter now passes the rollout's
  opening `session_meta` as facts. `src/binding.ts` reads a thread from the
  pane's own TUI (`originator: codex-tui`, `source: cli`,
  `thread_source: user`) as the user's new conversation. A nested
  `codex exec` stays refused. Between `/new` and the first turn the terminal
  can announce idle, but there is no new session id to bind. Restoring
  the pane during that interval reopens the previous conversation.
- **After a compaction** Codex runs SessionStart with `source: compact`
  before the next model request. For an automatic compaction that is inside
  the running turn, and the hook's `additionalContext` reaches the request
  that continues it. KeepDeck reads that report as the context rebuilt,
  which queues the team brief again, and answers the same hook's ask with
  it. A manual `/compact` defers SessionStart to the next turn. A
  subagent's compaction fires `PreCompact` and `PostCompact` with its
  `agent_id`, but no SessionStart. Verified live.
- **Long `additionalContext`** is cut to a head-and-tail preview with the
  full text in a file. KeepDeck arms its mail hooks with
  `additionalContextLimit=0`, which keeps the context whole on
  `UserPromptSubmit` and `PostToolUse`. `Stop` ignores the limit and still
  spills a long message. Codex drops the field there before hashing, so
  `trust.ts` declares it only where Codex keeps it. Verified live.
- **Store records.** The plugin still reads `turn_aborted` and a
  `task_complete` with a structured error. It ignores routine successful
  completions and `task_started` for status. A failed model request
  attempt can be retried.
- **A manual compaction** after a failed turn runs no prompt or stop hook.
  `PostCompact` is the only edge that reports it. Verified live.
- **Background work.** A shell
  command can outlive `done`. The main agent can also finish while a subagent keeps working, and the
  subagent survives the main agent's Esc, but the pane shows "done". Hooks
  cannot bracket a subagent's work: a repeated message to it fires no new
  `SubagentStart`, closing it fires no hook, and a blocked `SubagentStop`
  keeps it running in the same turn. Verified live.

## Steering

Steering is always on: input typed during a running turn becomes pending
input of that turn, and `UserPromptSubmit` runs on it. The payload has no
steer flag, but its `turn_id` is the running turn's id. Read from source.

## Sessions and fork

Rollouts live at `~/.codex/sessions/YYYY/MM/DD/rollout-<stamp>-<uuid>.jsonl`.
The first UUID is the session id. A second UUID after an underscore identifies
a segment. The [store reader](../../plugins/codex/src/store.ts) recognises
plain and compressed (`.jsonl.zst`) files and prefers the plain copy when
both exist. [History](../../plugins/codex/src/history.ts) lists one entry
per session and follows the segment chain when reading it.

Fork uses Codex's own `codex fork <id>`.

## Usage

- Tokens, context and rate limits come from the rollout's `token_count`
  events.
- Account limits are also read from `codex app-server`
  (`account/rateLimits/read`). The plugin declares the server in its
  manifest (`exec.servers`: the command, the `initialize`/`initialized`
  handshake, and that one method); the host keeps the child for the plugin
  and stops it when the plugin is disabled.
- There is no dollar cost for ChatGPT-plan accounts. Per-thread cost
  (`account/usage/read {threadId}`) is returned only for enterprise
  workspaces; it was null on a regular plan, verified live.

# Agent integrations

KeepDeck runs four coding-agent CLIs in its panes: Claude Code, Codex,
Kimi Code and OpenCode. Each one is a built-in plugin under `plugins/<cli>`.
This directory explains how those integrations work and why. It is written
for people and agents who change that code without the history behind it.

The guides distinguish checks on a running CLI from observations in source
or a binary. Version and date notes refer to those checks. Check how a CLI
behaves in its source or binary, not only in its documentation. For the current
host contract see [the plugin API](../../packages/plugin-api/src/manifest/version.ts).

See [Shared agent servers](shared-services.md) for process ownership, terminal routing and role checks.

## Choosing a team directory over MCP

Scripts that omitted `directory` or sent `"root"` to `team.create` must now
send an absolute path, even for a project with one folder. MCP `team.create`
accepts only an existing project folder or linked worktree. KeepDeck exposes
no MCP tool for creating a worktree.

To create a team in a new worktree in KeepDeck, click **+ Team**. Under
**Working directory**, click **Create worktree…**. Choose the source project
folder under **Repository**, review the branch and path, then click
**Create worktree & team**.

Call `workspace_list` with `{}` to find the project and its `folders`. Each
folder has an `id` and a `path`. A project can have zero folders and has no
`cwd`. Choose the intended folder by its id or path, regardless of its position.
For an existing team, read `teams[].cwd` for the target of new launches. A pane
can report a different launch directory in `panes[].cwd`.

For example, to start in the existing `k0-debug` worktree, call
`workspace_list` with `{"worktrees":"ws-1"}`. Only the requested project
gets a `worktrees` array. The argument accepts a project id or an unambiguous
name. Omitting it skips Git. If that array includes `/projects/k0-debug`,
call `team_create` with the following arguments, using an installed agent type.

```json
{
  "workspace": "ws-1",
  "directory": "/projects/k0-debug",
  "agentType": "codex",
  "model": "cli-default",
  "role": "lead"
}
```

Only verified worktrees with one matching source are listed. When several
project folders could supply the same worktree, choose the source explicitly
in the team dialog. Starting a team still checks the caller’s permissions,
the checkout and its users. Review any sharing request before retrying with
`shared: true` and the returned `shareConfirmation`.

## How an integration is shaped

Every mechanism has the same two layers:

- **A shared core** in `packages/plugin-api` and the host (`src/`), which
  owns the behaviour: the pane status machine, the mail queue, question
  correlation, history paging, tail reading.
- **An adapter per CLI** in `plugins/<cli>`, which owns only that CLI's
  dialect: its flags and env, its hook payload shapes, where it stores
  sessions, how it forks.

Shared cores in `packages/plugin-api` so far:

- `agentEvents`: whose report an event is, what it may move, and who gets
  mail (see [mail-delivery.md](mail-delivery.md)).
- `sessionHistory` reports incomplete store reads through `listing()` and
  omissions from each page through `transcriptPage()`. A plugin supplies a
  `SessionStore` to enumerate, describe and read its own sessions.
- `keepdeck-wire.js` (`resources/reporters/`): the bridge wire for
  reporters that run inside an agent (opencode's plugins, claude's Mod) —
  envelope, ask, ordered publishing — with the environment and the POST
  supplied by each adapter. Copied beside each adapter by
  `scripts/sync-reporters.mjs`; a test fails while a copy is stale.
- `agent.report` is the one raw report of what an agent says of itself, from
  a reporter or from the host's reader of session files. The plugin's `usage`
  and `model` each read it and may find nothing. The host keeps the last
  model of each conversation while the pane's terminal lives
  (`src/app/paneModels.ts`), which `workspace.list` shows as each running
  agent's `lastReported`, and gives a report to the session journal
  once, as it comes. Of the reports that came before the pane was bound to
  their conversation the journal gets the last one, at the binding. A
  reporter writes none of the host's own keys: `session`, `catchUp`,
  `subagent`, `sourceAt`, `sourceMtimeMs`, `sourceRef`.
- Report origin: a pane has one secret, in `KEEPDECK_BRIDGE`. Every process
  under the pane inherits it and keeps it after it detaches; it stands in no
  argv and no config file. (Codex filters what its MCP servers inherit, so
  the injected server names the variable in `env_vars`.) The secret alone
  proves nothing, and both doors — the MCP socket and the bridge's, unix
  sockets each — take the sender's process from the kernel and judge it by
  one rule (`judge_caller` in
  `crates/pty/impl/src/domain/sessions.rs`): where it stands to a live pane's
  terminal (`standing`, beside it in the crate's infrastructure), and
  whether it names the secret of that terminal's session.
  - In the terminal's session, or started directly by a process that is
    (`ChildOfTerminal`): both doors. The parent clause admits agents that
    start their own helpers detached: kimi's MCP servers, and opencode
    2.x's `serve`, whose parent is the TUI. The strictest standing wins.
  - One session further out (`SessionFromTerminal`), where claude, codex
    and kimi run their hooks: the bridge only. A process the envelope names
    as its reporter must still stand strictly in that same terminal.

  Being admitted through a parent does not extend to one's own children,
  so a daemon's workers stand in no pane, and one that names itself is
  refused (task-376, verified live 2026-10-22). For the same reason the MCP
  servers opencode 2.x's `serve` starts are nobody's: on 2.x KeepDeck's
  tools are the plugin's own (`deck-tools.js`), which calls the socket from
  `serve` itself, and opencode is handed no KeepDeck server. A refused
  sender gets 403 at the bridge, and its call refused at the MCP socket
  (`CALLER_REFUSED`) before it reaches the page; the page checks no
  secret, and takes a report only while the pane holds
  a plan that reports. This keeps a daemon an agent started from one pane
  from acting as a pane forever (claude's background workers did, task-422
  and task-424).
- Companions: a reporter inside the agent announces itself once
  (`companion.hello`); `AgentContribution.companion` declares what that
  takes over for the announcing process, and `wake: "companion"` rings it
  instead of typing. One source per process, never two.
- Binding words: the CLI's `source` for a session is read through one
  shared list (`src/app/paneAttribution.ts`). A second fresh session from
  the pane's own, already bound process is refused as a teammate
  (`second-startup`), unless the agent's `AgentContribution.binding` says it
  is the user's new conversation. codex and kimi report `/new` as `startup`
  and have no in-process teammates; each says so through its binding. The
  reporter may add `facts` for that judgement. The process rules are never
  the agent's to waive.
- Unbinding: a reporter whose agent left its conversation for none at all
  (opencode's `/new` before the first prompt) sends `session.unbound`.
  It is verified like any pane report (`src/app/paneUnbinding.ts`). The
  deck then forgets the pane's session, so a restore starts fresh, and
  ends its telemetry (`PaneLifecycle.endSession`). Claude's `/clear`
  mints its next id at once and never needs it.
- `launchPlans`: the spawn, resume and fork hooks. A plugin supplies a
  `LaunchAdapter`: what every launch carries (`stage`, which may settle the
  launch whole, as a remote attach does), and how resume and fork name the
  session. A resume may also name it in the environment, for a CLI whose
  reporter cannot read the arguments (opencode 2.x). A fork may also return a `discard`: the scaffolding its surgery
  made that only the start needs. The host removes it as the plugin, held
  natively to the plugin's own write roots, once the forked session reports its id,
  and removes everything listed in `ifNeverStarted` when the pane goes
  first.
- The fork's source transcript path is the host's to give: from the
  binding report, else from the session index, which walks the agent's
  store again on a miss. A plugin never derives it.

The rule is that the high level works the same for all four CLIs. A new
mechanism gets one core and four adapters, never a helper for "the similar
three" with the odd one on its own path. Work on pulling the remaining
duplicated logic into that shape is tracked as the "Agent plugins: shared
core" epic.

## What a plugin provides

| Concern | What the adapter supplies |
|---|---|
| Launch | `spawn.plan`, `resume.plan`, `fork.plan`: args, env, env defaults; `bare.plan`: the args a launch keeps when its plan is not used (it threw, or an external plugin's command was clamped) |
| Status | a normaliser for hook events and store records, plus an optional [OSC 7501 decoder](program-status.md) for terminal reports |
| Mail | a renderer that turns waiting messages into the CLI's hook output, and the hook events that collect mail |
| History | listing and reading the CLI's own session store |
| Fork | moving a session into another working directory |
| Usage | token, context and rate-limit normalisers |
| Model | `model.normalize`: which conversation a report is of, and the model and effort it runs on |
| MCP | injecting KeepDeck's MCP servers per spawn |
| Skills | pointing the CLI at the staged skills, or building the layout it reads from them in the plugin's own workspace directory |
| Cwd | `arm.plan`: what the CLI needs planted in the pane's directory, for a CLI whose only door for something is a place there |

KeepDeck never changes an agent's global settings or the user's own files in
a project. It supplies per-launch flags and environment variables. A companion
plugin can also live in the CLI's own plugin store, as described for
[Kimi Code](kimi.md). It stays inert outside a KeepDeck pane. Project-local
files come from the agent's `arm.plan` and one shared engine (`src-tauri/src/cwd_arm/`),
which writes over, moves and removes nothing it cannot prove is its own,
keeps git blind to exactly what it plants and takes it back with the pane's
directory. The host names no CLI: since plugin API 73
the only CLI names in the core are migrations of what older builds wrote.

## Documents

- [Program status over OSC 7501](program-status.md) covers the common terminal
  transport, plugin registration, session scope and testing.
- [mail-delivery.md](mail-delivery.md): how a teammate's message reaches an
  agent, and when.
- [claude-code.md](claude-code.md): Claude Code.
- [codex.md](codex.md): Codex.
- [kimi.md](kimi.md): Kimi Code.
- [opencode.md](opencode.md) covers the OpenCode 1.x and 2.x adapters.

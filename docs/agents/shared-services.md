# Shared agent servers

OpenCode and OpenCode Native each use one conversation server per plugin ID across all local panes. Codex runs its embedded server in each local CLI. Only overlapping Codex account reads share a short-lived service. The clients keep their own working directories, credentials, transcripts and roles.

```mermaid
flowchart TB
    P["Plugin hook · service.connect"] -->|server recipe and client plan| H["Host · buildPlan"]
    H -->|OpenCode plugin ID and recipe| L["Rust · Pool::acquire"]
    B["Codex account RPC"] -->|short lease| L
    F["OpenCode session commands"] -->|lease and handoff| L
    H -->|PTY and pane credentials| C["OpenCode client launch"]
    L -->|lease and endpoint| C
    subgraph A["Conversation servers"]
        OC["keepdeck.opencode · opencode serve"]
        NA["keepdeck.opencode-native · opencode serve"]
    end
    B <-->|private WebSocket| CX["keepdeck.codex · account RPC only"]
    F -->|OpenCode plugin ID| OC
    F -->|Native plugin ID| NA
    L -->|supervise| CX
    L -->|supervise| OC
    L -->|supervise| NA
    D["Codex plugin · launchPlans"] --> H
    H -->|direct PTY| R["Codex CLI · embedded server per pane"]
    C --> T["OpenCode TUI plugin per pane"]
    C --> N["Native TUI plugin per pane"]
    T <-->|loopback and local channel| OC
    N <-->|loopback and local channel| NA
    R -->|stdio shim and hooks| M["Existing KeepDeck MCP and bridge"]
    T --> M
    N --> M
    M --> J["Resolve pane and apply command policy"]
    M -->|authenticated library selector| K["Rust · connections owned by live terminals"]
    K -->|stdio or Streamable HTTP| E["Library MCP servers"]
```

## Boundary and lifetime

1. [buildPlan](../../src/app/spawnSpecs/plan.ts) prepares spawn, resume or fork, including the pane's MCP client and status bridge. For a built-in that declares `service.connect`, API 91 requires a local service. The host calls `service.validate` and checks the bridge before a fork can write to the session store. The plugin supplies a [SharedClientPlan](../../packages/plugin-api/src/context/agents.ts). The host checks both commands against the plugin's execution grants and stamps the plugin ID.
2. [Pool::acquire](../../crates/pty/impl/src/infrastructure/service_pool.rs) serializes concurrent requests for that ID. A different project, team or pane reuses the process. A conflicting server recipe fails while the old one is active. The server starts in a private directory with an explicit environment. Its readiness probe and endpoint format come from the plugin.
3. [The session owner](../../crates/pty/impl/src/infrastructure/sessions.rs) holds a lease for each connected service client. The last release stops the process. A failed generation retires its clients. A delayed cancellation cannot stop the replacement generation.
4. [Codex account requests](../../plugins/codex/src/usage.ts) use the [account service](../../plugins/codex/src/service.ts). The capability gate checks the declared method. The native [RPC adapter](../../src-tauri/src/rpc_child.rs) acquires a lease even for a cold read, initializes a private WebSocket, and releases it after the response. The process exits when the last concurrent read finishes. Other plugins can still declare independent stdio RPC servers.
5. [OpenCode forks](../../plugins/opencode-common/src/fork.ts) run export, collision check and import through the plugin's server. The host injects the endpoint and password. A per-operation handoff ID keeps the generation alive between clients. Each helper releases when its successor acquires a lease, or after five seconds if the chain is abandoned. If the import reply is lost, the adapter checks the clone once. It never repeats the import or deletes an ambiguous result.

## Tool calls

- [OpenCode and Native](../../plugins/opencode-common/src/service.ts) share adapter code. Each plugin gets a separate serve process. The server plugin routes a call to a terminal over a location-specific socket. The terminal checks the active conversation, message, running call, tool and arguments before invoking KeepDeck. Local Native panes [include KeepDeck alongside the user's TUI plugins](../../plugins/opencode-common/src/screenPlugin.ts). Native can still ask for approval if the shell supplies its own inline configuration or the plugin list cannot be read.
- [Codex](../../plugins/codex/src/index.ts) launches the CLI directly. The [process flags](../../plugins/codex/src/process.ts) select `--no-daemon` on supported local versions and preserve explicit remote targets. Each local CLI starts its own [MCP shim](../../src-tauri/src/mcp/shim.rs) and hooks in the terminal session.
- The terminal presents its own credentials to the existing host. The host resolves the calling pane and evaluates its role on each command. A conversation ID supplies routing information only. No shared agent server receives the pane's bridge or MCP credentials.

## Compatibility boundaries

OpenCode keeps a skill registry per canonical project path. Staged skills travel from the terminal to the matching location. The plugin compares content fingerprints so equal skills staged under different directories can share that location. Conflicting sets block the new client before its first turn. Use a separate directory or worktree for different skills.

Sharing conversation servers for Codex remains open. On Codex 0.179.0, hooks installed on a shared server run under that server. They report the conversation ID, but the host also needs a verified association with the originating terminal. Local panes use their usual MCP configuration, including injected library servers.

Codex 0.179.0 retains saved dynamic tool definitions when resuming or forking a conversation created by the former relay. In these conversations the model can see both `keepdeck` and `mcp__keepdeck`. Use `mcp__keepdeck` for tool calls. The old `keepdeck` namespace returns an error. Fresh conversations expose only the MCP namespace. KeepDeck leaves the stored history intact.

| Local plugin | Prerequisite | Permission overrides |
| --- | --- | --- |
| Codex | Codex CLI, direct launch | The plugin passes the CLI permission flag before the subcommand. KeepDeck still checks the caller’s role. |
| OpenCode | OpenCode 2.x from 2.6.4 | The TUI answers prompts for its own session with `--dangerously-skip-permissions`. |
| OpenCode Native | Native and a separate supported OpenCode CLI on PATH. If prompted, approve KeepDeck in `/plugins`. | The TUI uses `--auto`. Both clients retain the server's explicit deny rules. |

For both OpenCode plugins, a stored `sharedServer=false`, missing KeepDeck connection, unsupported client, or unprepared MCP definition prevents a local launch. The pane reports the reason. No local failure starts another server. Explicit external targets retain their existing connection.

## Library MCP connections

The [library](../../src/app/mcpLibrary.ts) resolves Global and Workspace definitions by name when a pane starts. A workspace replacement has its own identity, including when its settings match the global entry. **Share connection** is off by default. Change it on the library entry and relaunch the affected panes to apply it.

- A local CLI using its own MCP client keeps its native transport for private entries. For shared entries it starts the existing KeepDeck shim with a library selector. Each pane has its own shim, but compatible shims use one upstream connection.
- OpenCode and Native reach both private and shared entries from their TUI plugin. The location-wide registry exposes `keepdeck_library_list` and `keepdeck_library_call`. The TUI resolves schemas and executes calls for its own pane after checking the active conversation and running tool part. The shared server never receives library credentials. KeepDeck commands retain their existing names and role checks.
- [The Rust host](../../src-tauri/src/mcp/connections/mod.rs) keeps the resolved definitions for the terminal's lifetime. Each socket request must pass the existing terminal and secret checks. A library selector can only select an entry in that terminal's set. The host opens connections on demand and shares only matching names, scopes and complete transport configurations. Stdio additionally requires the same working directory. Closing a pane cancels its pending requests. The last lease releases the client.

The managed path supports MCP tool discovery and calls over stdio and Streamable HTTP. It does not expose prompts, resources or interactive OAuth. A shared connection has shared server-side state. Keep sharing disabled on servers that identify the user or conversation by connection.

## Codex shared conversation experiment

Only the test host runs the [Rust fixture](../../plugins/codex/tests/shared.rs). It borrows the idea of a separate MCP credential per conversation from [T3 Code](https://github.com/pingdotgg/t3code/blob/b7f15cc54440cc5314ce184dc3586d6ae0ea9942/apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts#L1835-L1879). The shipped Codex plugin still uses direct terminals.

1. The fixture acquires the normal service lease and opens a control WebSocket on its private Unix socket. It prepares each conversation with `thread/start`, including separate MCP and hook credentials, the working directory and the approval policy. On Codex 0.179.0, `thread/name/set` makes the empty conversation resumable. This creates a named entry in the disposable history.
2. The host opens the PTY and associates the grant with its live session. A [one-shot launch step](../../plugins/codex/tests/launch.rs) in that PTY waits for activation, then replaces itself with the original client via Unix `exec`. The stock TUI connects directly with `--remote … resume <id>`. Discovery can run during preparation. Calls and mail require an active session.
3. The [subscription](../../plugins/codex/tests/subscription.rs) reads the server's own events. A call from a shim started by that server must match one outstanding MCP item by thread, turn, call ID, server, tool and arguments. The host consumes the match once. KeepDeck determines the current role through its normal command registry. Hooks have their own credential and must name the same conversation. Closing the terminal or losing the subscription revokes the grant.

### Restoring a conversation

The [isolated host test](../../integration/codexPanes.host.test.ts) finishes a turn and closes the old pane before calling `thread/resume` with the same ID and fresh credentials. It moves the conversation from a member to a lead on the same server, then back to a member after restarting the server. The KeepDeck catalog stays available. The journal records the new pane and only the lead can assign a task. Each new briefing and mail delivery follows the current role. **Previous briefings and mail remain visible in the conversation history.** Moving a conversation across roles transfers that history.

The test checks the binding, `SessionStart`, `UserPromptSubmit` and `Stop` against the pane and conversation. A note queued while the model's final response is held reaches the next model request once through `Stop`. Before PTY registration the fixture allows discovery, rejects calls and drops hook reports without replay.

[T3 prepares the mapping and loads the MCP session](https://github.com/pingdotgg/t3code/blob/b7f15cc54440cc5314ce184dc3586d6ae0ea9942/apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts#L9076-L9090) before [issuing `turn/start`](https://github.com/pingdotgg/t3code/blob/b7f15cc54440cc5314ce184dc3586d6ae0ea9942/apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts#L9221-L9235). In KeepDeck the stock TUI owns the first turn. Letting it start six seconds before activation lost four reports, including the binding. The next prompt did not replay them.

The test host now releases the client only after activation and a live pane check. A private Unix socket in the disposable profile carries a single ready byte and closes before `exec`. The launch fails on disconnect or a 15-second timeout. Closing a pane cancels its pending launch. The integration test cancels one pending pane and delays another by six seconds, checking actual client starts, binding and mail. The subscription test covers losing the server while waiting. This step neither forwards protocol traffic nor keeps a process running alongside the TUI.

### Native Codex tools

These are separate from KeepDeck's MCP catalog. The loopback Responses fixture observes the following behavior with Codex 0.179.0.

| How the conversation starts | `codex_tui` tools |
| --- | --- |
| Direct TUI | 13 in the request |
| Remote TUI creates the thread | 6 available on demand |
| Earlier control without `dynamicTools` | 0, including after resume |
| Test host supplies the remote TUI's schemas at creation | 6 available on demand, including after a server restart |

The adapter selects a [versioned snapshot](../../plugins/codex/tests/remote-tools-0.179.0.json) using the server's `initialize` response. Unknown versions stop the trial before creating a thread. The adapter sends `dynamicTools` only at creation. Startup needs no helper conversation or access to saved history. The integration test independently compares the entire snapshot with a stock remote TUI's declaration in a disposable profile. It exercises `list_threads` and KeepDeck's `workspace_list` across warm and cold restore. After restart it also reads, polls, renames, archives, lists and restores the closed control thread.

The snapshot contains the declarations emitted by [OpenAI Codex 0.179.0](https://github.com/openai/codex/blob/def35dcf1e9d26e96d542cbe87d9db15d088cb6b/codex-rs/tui/src/dynamic_tools.rs#L158-L286), copyright 2025 OpenAI, under the [Apache License 2.0](../../LICENSE). To validate another version, capture only `session_meta.payload.dynamic_tools` from its clean remote control, review the differences and run the complete fixture before adding that version. The TUI itself executes these calls. Its [remote transport](https://github.com/openai/codex/blob/def35dcf1e9d26e96d542cbe87d9db15d088cb6b/codex-rs/tui/src/dynamic_tools_mcp.rs#L80-L98) does not offer the full direct-mode catalog.

The experiment assumes one TUI per conversation. A server event identifies a conversation, while the originating terminal remains unverified if another client attaches to that conversation. The fixture uses a temporary hook credential file and its own test profile. The Rust adapter depends on the event schema of the tested Codex version.

To run both Codex paths on macOS with a native Codex 0.179.0 executable, use

```sh
cargo build --locked -p keepdeck --features host-harness --bin kd-host
KEEPDECK_TEST_CODEX="$(command -v codex)" KEEPDECK_TEST_CODEX_TRIAL=1 \
  KEEPDECK_HOST_BINARY="$PWD/target/debug/kd-host" \
  pnpm test:host integration/codexPanes.host.test.ts
```

## Verification

[Host lifecycle tests](../../src/app/agentOrchestrator/sharedService.host.test.ts) exercise launch failure and process loss. The [six-terminal fixture](../../integration/sharedFleet.host.test.ts) exercises the pool with synthetic adapters and real CLIs across two workspaces. Its remote Codex clients exercise the transport independently of the built-in plugin. The [Codex pane test](../../integration/codexPanes.host.test.ts) checks direct launches, tool catalogs, CLI approvals and role enforcement. [OpenCode](../../integration/sharedOpenCode.host.test.ts), [Native](../../integration/sharedOpenCodeNative.host.test.ts), [fork](../../integration/sharedOpenCodeFork.host.test.ts) and [skills](../../integration/sharedSkills.host.test.ts) cover protocol behavior on synthetic data. On macOS, point `KEEPDECK_HOST_BINARY` at a host-harness build of `kd-host` and set `KEEPDECK_TEST_CODEX`, `KEEPDECK_TEST_OPENCODE` and `KEEPDECK_TEST_OPENCODE_NATIVE` to the corresponding executables. Run the integration fixtures with `vitest.host.config.ts`.

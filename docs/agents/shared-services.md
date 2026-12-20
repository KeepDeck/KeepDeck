# Shared agent servers

A KeepDeck host owns one active **conversation server per plugin ID**. For example, two Codex terminals, three OpenCode terminals and one Native terminal use three agent servers. The clients keep their own working directories, credentials, transcripts and roles.

```mermaid
flowchart TB
    P["Plugin hook · service.connect"] -->|server recipe and client plan| H["Host · buildPlan"]
    H -->|plugin ID and recipe| L["Rust · Pool::acquire"]
    B["Codex account RPC"] -->|short lease| L
    F["OpenCode session commands"] -->|lease and handoff| L
    H -->|PTY and pane credentials| C["Client launch"]
    L -->|lease and endpoint| C
    subgraph A["Conversation servers"]
        CX["keepdeck.codex · codex app-server"]
        OC["keepdeck.opencode · opencode serve"]
        NA["keepdeck.opencode-native · opencode serve"]
    end
    B <-->|private WebSocket| CX
    F -->|OpenCode plugin ID| OC
    F -->|Native plugin ID| NA
    L -->|supervise| CX
    L -->|supervise| OC
    L -->|supervise| NA
    C --> R["Codex TUI and Rust worker per pane"]
    C --> T["OpenCode TUI plugin per pane"]
    C --> N["Native TUI plugin per pane"]
    R <-->|WebSocket over Unix socket| CX
    T <-->|loopback and local channel| OC
    N <-->|loopback and local channel| NA
    R --> M["Existing KeepDeck MCP and bridge"]
    T --> M
    N --> M
    M --> J["Resolve pane and apply command policy"]
```

## Boundary and lifetime

1. [buildPlan](../../src/app/spawnSpecs/plan.ts) prepares spawn, resume or fork, including the pane's MCP client and status bridge. For a built-in that declares `service.connect`, API 91 requires a local service. The host calls `service.validate` and checks the bridge before a fork can write to the session store. The plugin supplies a [SharedClientPlan](../../packages/plugin-api/src/context/agents.ts). The host checks both commands against the plugin's execution grants and stamps the plugin ID.
2. [Pool::acquire](../../crates/pty/impl/src/infrastructure/service_pool.rs) serializes concurrent requests for that ID. A different project, team or pane reuses the process. A conflicting server recipe fails while the old one is active. The server starts in a private directory with an explicit environment. Its readiness probe and endpoint format come from the plugin.
3. [The session owner](../../crates/pty/impl/src/infrastructure/sessions.rs) holds a lease for each PTY. The last release stops the process. A failed generation retires its clients. A delayed cancellation cannot stop the replacement generation.
4. [Codex account requests](../../plugins/codex/src/usage.ts) use the same recipe. The capability gate checks the declared method. The native [RPC adapter](../../src-tauri/src/rpc_child.rs) acquires a lease even for a cold read, initializes a private WebSocket, and releases it after the response. A concurrent PTY keeps the process alive. Other plugins can still declare independent stdio RPC servers.
5. [OpenCode forks](../../plugins/opencode-common/src/fork.ts) run export, collision check and import through the plugin's server. The host injects the endpoint and password. A per-operation handoff ID keeps the generation alive between clients. Each helper releases when its successor acquires a lease, or after five seconds if the chain is abandoned. If the import reply is lost, the adapter checks the clone once. It never repeats the import or deletes an ambiguous result.

## Tool calls

- [OpenCode and Native](../../plugins/opencode-common/src/service.ts) share adapter code. Each plugin gets a separate serve process. The server plugin routes a call to a terminal over a location-specific socket. The terminal checks the active conversation, message, running call, tool and arguments before invoking KeepDeck. Local Native panes [include KeepDeck alongside the user's TUI plugins](../../plugins/opencode-common/src/screenPlugin.ts). Native can still ask for approval if the shell supplies its own inline configuration or the plugin list cannot be read.
- [Codex](../../plugins/codex/src/service.ts) starts a [Rust worker](../../plugins/native/relay.rs) in each PTY. It accepts a connection from its own TUI child, verifies the peer PID and forwards frames to the shared app-server. The [Codex adapter](../../plugins/codex/native/route.rs) correlates a user thread and turn with the initiating client message and an outstanding dynamic tool call. Other terminals ignore that request.
- The terminal presents its own credentials to the existing host. The host resolves the calling pane and evaluates its role on each command. A conversation ID supplies routing information only. No agent server receives the pane's bridge or MCP credentials.

## Compatibility boundaries

OpenCode keeps a skill registry per canonical project path. Staged skills travel from the terminal to the matching location. The plugin compares content fingerprints so equal skills staged under different directories can share that location. Conflicting sets block the new client before its first turn. Use a separate directory or worktree for different skills.

For Codex, a saved thread includes its dynamic tool definitions. Before leasing a server, the plugin compares the saved interface with the current MCP catalog. Changes to tool or argument descriptions are compatible. The worker checks the live catalog when attaching and refreshes it once on a mismatch. A persistent incompatibility stops attachment before starting the TUI.

| Local plugin | Prerequisite | Permission overrides |
| --- | --- | --- |
| Codex | Native Codex 0.179.0 | YOLO for fresh threads and forks. Remote resume rejects overrides. |
| OpenCode | OpenCode 2.x from 2.6.4 | The TUI answers prompts for its own session with `--dangerously-skip-permissions`. |
| OpenCode Native | Native and a separate supported OpenCode CLI on PATH. If prompted, approve KeepDeck in `/plugins`. | The TUI uses `--auto`. Both clients retain the server's explicit deny rules. |

A stored `sharedServer=false`, missing KeepDeck connection, unsupported client, or additional injected MCP servers prevent a local launch. The pane reports the reason. No local failure starts another server. Explicit external targets retain their existing connection. KeepDeck tools are provided by the terminal. The shared process cannot safely inherit extra MCP credentials from a particular pane.

## Verification

[Host lifecycle tests](../../src/app/agentOrchestrator/sharedService.host.test.ts) exercise launch failure and process loss. The [six-terminal fixture](../../integration/sharedFleet.host.test.ts) uses test adapters with real CLIs to count processes in two workspaces. [OpenCode](../../integration/sharedOpenCode.host.test.ts), [Native](../../integration/sharedOpenCodeNative.host.test.ts), [fork](../../integration/sharedOpenCodeFork.host.test.ts), [skills](../../integration/sharedSkills.host.test.ts) and [Codex](../../integration/sharedCodex.host.test.ts) cover protocol behavior on synthetic data. On macOS, point `KEEPDECK_HOST_BINARY` at a host-harness build of `kd-host` and set `KEEPDECK_TEST_CODEX`, `KEEPDECK_TEST_OPENCODE` and `KEEPDECK_TEST_OPENCODE_NATIVE` to the corresponding executables. Run the integration fixtures with `vitest.host.config.ts`.

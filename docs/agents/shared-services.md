# Shared agent servers

A KeepDeck host owns one active **conversation server per plugin ID**. For example, two Codex terminals, three OpenCode terminals and one Native terminal use three agent servers. The clients keep their own working directories, credentials, transcripts and roles.

```mermaid
flowchart TB
    P["Plugin hook · service.connect"] -->|server recipe and client plan| H["Host · buildPlan"]
    H -->|plugin ID and recipe| L["Rust · Pool::attach"]
    H -->|PTY and pane credentials| C["Client launch"]
    L -->|lease and endpoint| C
    subgraph A["Conversation servers"]
        CX["keepdeck.codex · codex app-server"]
        OC["keepdeck.opencode · opencode serve"]
        NA["keepdeck.opencode-native · opencode serve"]
    end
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

1. [buildPlan](../../src/app/spawnSpecs/plan.ts) prepares spawn, resume or fork, including the pane's MCP client and status bridge. A built-in plugin can supply a [SharedClientPlan](../../packages/plugin-api/src/context/agents.ts). The host checks both commands against the plugin's execution grants and stamps the plugin ID.
2. [Pool::attach](../../crates/pty/impl/src/infrastructure/service_pool.rs) serializes concurrent requests for that ID. A different project, team or pane reuses the process. A conflicting server recipe fails while the old one is active. The server starts in a private directory with an explicit environment. Its readiness probe and endpoint format come from the plugin.
3. [The session owner](../../crates/pty/impl/src/infrastructure/sessions.rs) holds a lease for each PTY. The last release stops the process. A failed generation retires its clients. A delayed cancellation cannot stop the replacement generation.

## Tool calls

- [OpenCode and Native](../../plugins/opencode-common/src/service.ts) share adapter code. Each plugin gets a separate serve process. The server plugin routes a call to a terminal over a location-specific socket. The terminal checks the active conversation, message, running call, tool and arguments before invoking KeepDeck. The Native TUI plugin must be approved in `/plugins`.
- [Codex](../../plugins/codex/src/service.ts) starts a [Rust worker](../../plugins/native/relay.rs) in each PTY. It accepts a connection from its own TUI child, verifies the peer PID and forwards frames to the shared app-server. The [Codex adapter](../../plugins/codex/native/route.rs) correlates a user thread and turn with the initiating client message and an outstanding dynamic tool call. Other terminals ignore that request.
- The terminal presents its own credentials to the existing host. The host resolves the calling pane and evaluates its role on each command. A conversation ID supplies routing information only. No agent server receives the pane's bridge or MCP credentials.

## Compatibility boundaries

OpenCode keeps a skill registry per canonical project path. Staged skills travel from the terminal to the matching location. When concurrent terminals on the same path request different skill directories, the adapter withholds the conflicting staged sets until the conflict clears.

For Codex, a saved thread includes its dynamic tool definitions. Before leasing a server, the plugin compares the saved interface with the current MCP catalog. Changes to tool or argument descriptions are compatible. Changed names, types or required arguments keep the prepared launch. The worker checks the live catalog again when attaching.

## Scope of verification

The shared launch applies to supported connected local clients. The plugin keeps the original launch for an explicit opt-out, unsupported versions, YOLO, extra injected MCP servers and incompatible legacy sessions. Remote targets retain their existing connection. Codex currently requires the native 0.179.0 executable. The separate account-limits RPC reader has its own process lifecycle.

Use [the host tests](../../src/app/agentOrchestrator/sharedService.host.test.ts) for lifetime and cancellation, and the [OpenCode](../../integration/sharedOpenCode.host.test.ts) and [Codex](../../integration/sharedCodex.host.test.ts) fixtures for real CLI traffic against local model responses. Those fixtures require macOS, the host harness and explicit CLI paths.

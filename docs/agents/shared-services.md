# Shared agent servers

For local panes KeepDeck runs at most one server per built-in plugin ID. Two workspaces with Codex, OpenCode and OpenCode Native open in each use three servers and six terminal clients. The two OpenCode plugins use the same adapter code and separate processes. Codex account reads borrow the Codex process. Explicit remote targets keep their supplied endpoint.

```mermaid
flowchart TB
    P["Plugin hook · service.connect"] -->|server recipe and client plan| H["Host · buildPlan"]
    H -->|plugin ID and recipe| L["Rust · Pool::acquire"]
    B["Codex account RPC"] -->|short lease| L
    F["OpenCode session commands"] -->|lease and handoff| L
    H -->|PTY and pane credentials| C["OpenCode client launch"]
    L -->|lease and endpoint| C
    subgraph A["Conversation servers"]
        OC["keepdeck.opencode · opencode serve"]
        NA["keepdeck.opencode-native · opencode serve"]
        CX["keepdeck.codex · codex app-server"]
    end
    B <-->|private WebSocket| CX
    F -->|OpenCode plugin ID| OC
    F -->|Native plugin ID| NA
    L -->|supervise| CX
    L -->|supervise| OC
    L -->|supervise| NA
    H -->|per-pane clientConfig| D["Rust · service_client"]
    L -->|lease and endpoint| D
    D -->|prepare and subscribe| S["Codex plugin · native"]
    S <-->|thread RPC and events| CX
    D -->|activate after PTY registration| R["Stock Codex TUI"]
    R <-->|remote resume| CX
    C --> T["OpenCode TUI plugin per pane"]
    C --> N["Native TUI plugin per pane"]
    T <-->|loopback and local channel| OC
    N <-->|loopback and local channel| NA
    CX -->|stdio shims and hook reports| S
    S -->|verified caller| M["KeepDeck MCP and bridge"]
    T --> M
    N --> M
    M --> J["Resolve pane and apply command policy"]
    M -->|authenticated library selector| K["Rust · connections owned by live terminals"]
    K -->|stdio or Streamable HTTP| E["Library MCP servers"]
```

## Boundary and lifetime

1. [buildPlan](../../src/app/spawnSpecs/plan.ts) prepares spawn, resume or fork, including the pane's MCP client and status bridge. For a built-in that declares `service.connect`, the host requires a local service. The host calls `service.validate` and checks the bridge before a fork can write to the session store. The plugin supplies a [SharedClientPlan](../../packages/plugin-api/src/context/agents.ts). The host checks both commands against the plugin's execution grants and stamps the plugin ID.
2. [Pool::acquire](../../crates/pty/impl/src/infrastructure/service_pool.rs) serializes concurrent requests for that ID. A different project, team or pane reuses the process. A conflicting server recipe fails while the old one is active. The server starts in a private directory with an explicit environment. Its readiness probe and endpoint format come from the plugin.
3. [The session owner](../../crates/pty/impl/src/infrastructure/sessions.rs) holds a lease for each connected service client. The last release stops the process. A failed generation retires its clients. A delayed cancellation cannot stop the replacement generation.
4. [Codex account requests](../../plugins/codex/src/usage.ts) use the [same server recipe as pane clients](../../plugins/codex/src/service.ts). The capability gate checks the declared method. The native [RPC adapter](../../src-tauri/src/rpc_child.rs) acquires a lease even for a cold read and initializes a private WebSocket. Closing the last pane leaves an outstanding request alive. A response, cancellation, timeout or plugin stop [releases the request's lease](../../src-tauri/src/rpc_child/managed_tests.rs). Other plugins can still declare independent stdio RPC servers.
5. [OpenCode forks](../../plugins/opencode-common/src/fork.ts) run export, collision check and import through the plugin's server. The [launch lifecycle](../../src/app/lifecycle/paneRunState.ts) holds a preparation lease from the first helper through binding or rollback. The five-second handoff applies only to older helper chains without a registered preparation. A lost import reply triggers one read-back when the writer has stopped. The plugin never repeats the import. On rollback it rechecks the copy and the unbound state before requesting deletion. An uncertain result leaves the copy in place. Verification and deletion are separate operations.

## Conversation status

A built-in native adapter can publish an internal `service.status` snapshot
on the existing agent status channel. The [service client](../../src-tauri/src/service_client/mod.rs)
supplies the pane and live terminal. The adapter supplies the verified
server PID, agent ID and conversation ID (`session`). An early snapshot
waits for PTY registration. The [page](../../src/app/agentStatusChannel.ts)
checks the reporter, terminal and accepted binding again. After `/new` the
first snapshot may precede the binding. Only the latest snapshot for that
pane can be delivered once the conversation matches.

The adapter sends `active` as a boolean, or `null` to release its claim
on disconnect or replacement. The optional `attention` value
`"permission"` requests a notification on the active conversation.
Other fields belong to the plugin. For example, [Codex](codex.md#approvals-and-side)
includes `goalActive` so its decoder can recognise work between turns.
Snapshots cannot bind a session, answer an approval, deliver mail or
authorise tool calls. The public plugin API is unchanged.

## Adding a built-in agent

The [sample plugin](../../integration/sharedPlugin.host.test.ts) targets the oldest supported API revision. Its [test CLI](../../src/testing/host/serviceAgent.mjs) accepts a loopback endpoint and can make calls from the terminal. This path needs no agent-specific core code.

1. Declare the agent and grant execution of both the service and client commands. Register the contribution with `ctx.agents.register`. Put CLI version checks and local prerequisites in `service.validate`.
2. Plan terminal arguments in the usual launch hooks. Return a `SharedClientPlan` from `service.connect`. Keep the server key, command, arguments, environment and readiness settings stable across compatible panes. Put the working directory, bridge and pane credentials on the client.
3. In the sample, the host starts `node serviceAgent.mjs serve`, supplies a generation password and reads the JSON line containing the URL. After the TCP probe it inserts `--connect <url>` at client argument index 1, just after the script path. The client authenticates to that server and uses its own terminal bridge for KeepDeck calls.
4. Omit `clientConfig` on this path. If calls originate outside the terminal and need native verification, the plugin must provide a [registered native adapter](../../plugins/native.rs). An unknown adapter fails before a client can start. Only Codex registers one here.

### Compatibility matrix

The [API revision history](../../packages/plugin-api/src/manifest/version.ts) and the [launch contract](../../packages/plugin-api/src/context/agents.ts) define the migration path. The minimum plugin API revision is 100.

| Case | Observed result | Evidence |
| --- | --- | --- |
| Manifest below the floor or above the host | One below the floor and one above the host's own fail before the loader runs. | [Sample host scenarios](../../integration/sharedPlugin.host.test.ts) |
| Direct launch | A plugin that returns `null` from `service.connect` starts the terminal directly on its own plan. OpenCode 1.x does. A rejection stops the launch and leaves no direct or bare plan. | [Sample](../../integration/sharedPlugin.host.test.ts), [planner](../../src/app/spawnSpecs/plan.service.test.ts) |
| Library MCP and native configuration | Library selection belongs to each pane. A sample with `clientConfig` and no adapter fails. Codex supplies its own adapter. | [OpenCode hooks](../../plugins/opencode-common/src/register.test.ts), [Codex hooks](../../plugins/codex/src/index.test.ts), [sample](../../integration/sharedPlugin.host.test.ts) |
| Fork preparation | Both OpenCode plugins support cancellation and rollback. The planner preserves a plugin's own handoff while releasing the host's preparation separately. | [Fork](../../integration/sharedOpenCodeFork.host.test.ts), [planner](../../src/app/spawnSpecs/plan.service.test.ts) |
| Explicit target | Both service hooks are bypassed. Codex passes `--remote`, OpenCode 2.x and Native pass `--server`, OpenCode 1.x uses `attach`. The tests inspect arguments without contacting that target. A remote server controls its own integrations. | [Sample](../../integration/sharedPlugin.host.test.ts), [Codex](../../plugins/codex/src/index.test.ts), [OpenCode](../../plugins/opencode-common/src/register.test.ts) |
| Other agents | Claude Code and Kimi Code keep their direct plans. External plugins cannot opt into the built-in service hooks. | [Claude](../../plugins/claude/src/index.test.ts), [Kimi](../../plugins/kimi/src/index.test.ts), [planner](../../src/app/spawnSpecs/plan.service.test.ts) |

The sample checks that the server refuses an anonymous request and accepts the authenticated client. It compares all `tools/list` names with a direct terminal while the task board is enabled. All six built-in roles see the same catalog and the same server PID across two teams. The server survives intermediate closes and exits after the final pane closes.

The lead can assign a task to the lead. Implementer, reviewer, tester and analyst can assign to themselves and are denied assignment to the lead. A peer can set a high priority for work assigned to its team on the project board after the other team's lead closes. These checks exercise representative commands through the real MCP socket. They do not execute every tool or cover custom roles.

Run the sample with `pnpm test:host integration/sharedPlugin.host.test.ts`. It uses temporary profiles, Node and the host harness. It needs no agent installation, account or model.

## Tool calls

- [OpenCode and Native](../../plugins/opencode-common/src/service.ts) share adapter code. Each plugin gets a separate serve process. The server plugin routes a call to a terminal over a location-specific socket. The terminal checks the active conversation, message, running call, tool and arguments before invoking KeepDeck. Local Native panes [include KeepDeck alongside the user's TUI plugins](../../plugins/opencode-common/src/screenPlugin.ts). Native can still ask for approval if the shell supplies its own inline configuration or the plugin list cannot be read.
- [Codex](../../plugins/codex/src/service.ts) supplies one server recipe and one private client plan per pane. The [native plugin](../../plugins/codex/native/mod.rs) keeps a control subscription inside the host. The TUI connects to the app-server directly or through its pane’s relay. The server runs the [MCP shims](../../src-tauri/src/mcp/shim.rs) and hooks.
- The terminal presents its own credentials to the existing host. The host resolves the calling pane and evaluates its role on each command. A conversation ID supplies routing information only. The shared process environment contains no pane credentials. Codex receives separate scoped credentials in each thread's configuration.

## Compatibility boundaries

OpenCode keeps a skill registry per canonical project path. Staged skills travel from the terminal to the matching location. The plugin compares content fingerprints so equal skills staged under different directories can share that location. Conflicting sets block the new client before its first turn. Use a separate directory or worktree for different skills.

Codex requires CLI 0.177.0 or later, the KeepDeck MCP socket and the hook bridge. The plugin checks the detected CLI version when available and verifies the server handshake before creating a conversation. A failed check stops the pane.

Codex 0.179.0 retains saved dynamic tool definitions when resuming or forking a conversation created by the former relay. In these conversations the model can see both `keepdeck` and `mcp__keepdeck`. Use `mcp__keepdeck` for tool calls. The old `keepdeck` namespace returns an error. Fresh conversations expose only the MCP namespace. KeepDeck leaves the stored history intact.

| Local plugin | Prerequisite | Permission overrides |
| --- | --- | --- |
| Codex | Codex CLI 0.177.0 or later | The plugin sets permissions per thread. KeepDeck checks the current role on every call. |
| OpenCode | OpenCode 2.x from 2.6.4. 1.x is a separate line without a client for the shared server, so its panes start directly. | The TUI answers prompts for its own session with `--dangerously-skip-permissions`. |
| OpenCode Native | Native and a separate supported OpenCode CLI on PATH. If prompted, approve KeepDeck in `/plugins`. | The TUI uses `--auto`. Both clients retain the server's explicit deny rules. |

For both OpenCode plugins, a stored `sharedServer=false`, missing KeepDeck connection, unsupported client, or unprepared MCP definition prevents a local launch. The pane reports the reason. No local failure starts another server. Explicit external targets retain their existing connection.

## Library MCP connections

The [library](../../src/app/mcpLibrary.ts) resolves Global and Workspace definitions by name when a pane starts. A workspace replacement has its own identity, including when its settings match the global entry. **Share connection** is on for a new server, whether a person or an agent (`mcp.create`) creates it; a file without the key stays private, as 0.38.0 wrote it. Change it on the library entry and relaunch the affected panes to apply it.

Agents can use `mcp.list` and `mcp.read` to see the name, transport, sharing setting and sign-in state. The commands omit launch arguments, URLs, headers, environment variables and credential references. A malformed entry has a name and a diagnostic.

To change sharing, pass just `{"shareConnection":true}` or `{"shareConnection":false}` as the JSON string in `mcp.update`'s `spec`. KeepDeck preserves the other fields and rejects an edit if the file changed during the operation. A full spec replaces the definition and keeps the existing sharing setting when omitted. `mcp.update` refuses entries that use browser sign-in when called by an agent.

- A local CLI using its own MCP client keeps its native transport for private entries unless they use browser sign-in. For shared entries it starts the existing KeepDeck shim with a library selector. Each pane has its own shim, but compatible shims use one upstream connection.
- Codex receives one stdio shim per selected entry for each conversation. Each shim names the library entry and uses the scoped client credential. The library retains the upstream credentials and decides whether to share a connection.
- A Codex connection can list tools while its terminal is still starting. That first list contains only common commands. After initialization, a change to the terminal's built-in tools triggers `notifications/tools/list_changed`. Clients that handle it can fetch the current list on the same connection. A client that ignores it keeps its earlier list until it asks again. Codex ignores it unless the experimental `mcp_tool_list_changed` feature is on ([0.177.0](https://github.com/openai/codex/blob/rust-v0.177.0/codex-rs/codex-mcp/src/connection_manager.rs#L293-L296) to [0.180.0](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/codex-mcp/src/connection_manager.rs#L308-L311)), so the adapter sets it for each conversation it opens. Codex then lists again before its next model request. This is read in the source and not yet checked against a running CLI. Every call still needs admission from the current thread.
- OpenCode and Native have one tool registry per project location. `keepdeck_builtin_list` returns the built-in schemas for the active conversation. `keepdeck_builtin_call` takes the exact tool name and its arguments. The terminal checks the running tool part, requests a fresh list and runs the call on its own connection. Two terminals displaying the same conversation cannot use this route until only one viewer remains.
- OpenCode and Native reach both private and shared entries from their TUI plugin. The location-wide registry exposes `keepdeck_library_list` and `keepdeck_library_call`. The TUI resolves schemas and executes calls for its own pane after checking the active conversation and running tool part. The shared server never receives library credentials. KeepDeck commands retain their existing names and role checks.
- [The MCP registry](../../crates/mcp/impl/src/domain/mod.rs) owns the bindings for each terminal. Its [transport layer](../../crates/mcp/impl/src/infrastructure/mod.rs) owns the live connections and cancels requests when a lease ends. Each socket request must pass the existing terminal and secret checks. A library selector can only select an entry in that terminal's set. The registry allows on-demand connections to be shared only for matching names, scopes and complete transport configurations. Stdio additionally requires the same working directory. Closing a pane cancels its pending requests. The last lease releases the client. A stdio server then has three seconds to end by itself once its stdin closes; after that it is stopped, with whatever it started. The app's exit stops the ones still running. The command has to stay running while it serves: one that exits and leaves a child to answer counts as ended. A server that ends by itself is started again by the next request; the call it ended under fails and is not repeated. The log keeps each start, exit status and the end of its stderr. Values of the server's environment, headers and address appear there by name; arguments do not, so keep secrets out of them. **Restart** in the library editor ends the server and starts it anew for every pane that uses it through KeepDeck, on the settings those panes were opened with.

`initialize` opens the server, or uses the connection a peer already opened, and passes on the `instructions` the server gives; the field is absent when it gives none. A server that does not open fails `initialize`, as it would without KeepDeck. Claude Code, Codex and OpenCode 1.x show the instructions to the model, Kimi Code (2.10.2) does not.

On OpenCode 2.x and Native the plugin does it, as OpenCode is not the client of these servers. The TUI asks each of its pane's servers once, when it connects, which also starts them. The [service half](../../plugins/opencode-common/resources/keepdeck-plugin/library-guide.js) adds their names and instructions, unchanged, to the system prompt of the conversation that TUI shows, in OpenCode's own `<mcp_instructions>` form. A pane's first prompt waits for them for up to two seconds. What comes later goes with the next request. A server that fails is only named. Nothing is stored with the conversation, and a subagent's session gets none, since library calls work only in the conversation on screen. `keepdeck_library_list` returns the instructions too.

The managed path supports MCP tool discovery and calls over stdio and Streamable HTTP. Agents cannot open a browser to sign in or request prompts and resources. A shared connection has shared server-side state. Keep sharing disabled on servers that identify the user or conversation by connection.

### Browser sign-in for a library server

In **MCP servers**, choose **New** under Global or a workspace. Select **Remote endpoint**, enter the URL and name, then choose **Browser sign-in**. Only the editor starts sign-in. **Advanced** shows HTTP headers and permissions. A resource challenge supplies required scopes. The protected resource's metadata supplies available scopes. When no minimum is given, the editor asks before requesting multiple scopes. When neither source lists scopes the provider chooses its defaults. The provider may require the [public client document](../dev/oauth/README.md).

After returning from the browser, choose **Create** or **Save** and relaunch existing agents. The account belongs to the entry, so every local pane with access to that entry uses it. Turning off **Share connection** gives each pane its own connection to the same account. A remote agent or a pane without a working local bridge receives no such entry. The CLI configuration and environment never receive the OAuth tokens. The host writes credentials in owner-only files under the scope's hidden `.oauth` directory. Processes running as the same operating system user with file access can still read them.

Changing the URL requires signing in for that endpoint. Renaming preserves the login. **Sign out** takes effect on **Save**. Removing or replacing a login closes its connections. After a refusal, open the entry to sign in again or review additional permissions. KeepDeck never automatically replays the operation that received the refusal. Retry it yourself only after checking whether it took effect.

## Codex client lifecycle

The host supplies `serviceOperation` on managed launches. A built-in plugin can return opaque, non-secret `clientConfig` for its [registered native adapter](../../plugins/native.rs). The [host](../../src-tauri/src/service_client/mod.rs) removes this field before pool acquisition, owns the lease and private directory, and drops the adapter connection on exit. The [PTY feature](../../crates/pty/impl/src/domain/client.rs) admits the first registered session, checks its current pane and permanently revokes access when the subscription ends. A plugin that handles calls inside its PTY can omit this field. The Codex adapter uses a separate MCP credential per conversation, as in [T3 Code](https://github.com/pingdotgg/t3code/blob/b7f15cc54440cc5314ce184dc3586d6ae0ea9942/apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts#L1835-L1879).

1. The host acquires the normal service lease and opens a control WebSocket on its private Unix socket. It prepares each conversation with `thread/start`, including separate MCP and hook credentials, the working directory and the approval policy. On Codex 0.179.0, `thread/name/set` makes the empty conversation resumable. This leaves a named entry even if the user closes the pane before typing. KeepDeck fork uses `thread/fork` and verifies that the new ID differs from the original.
2. The host opens the PTY and associates the grant with its live session. A [one-shot launch step](../../src-tauri/src/service_client/launch.rs) in that PTY waits for activation, then replaces itself with the original client via Unix `exec`. The stock TUI connects with `--remote … resume <id>`. Discovery can run during preparation.
   A pane whose TUI would misread its folder's trust connects through a [trust relay](../../plugins/codex/native/trust_relay.rs) instead, a workaround for [openai/codex#69696](https://github.com/openai/codex/issues/69696). The Codex remote TUI (0.179.0, 0.180.0) checks folder trust only under its exact folder and exits with an error when an untrusted folder above it is listed. The relay rewrites that one `config/read` reply so that the TUI does what it does with its own server:

   | The folder | The TUI |
   |---|---|
   | Its checkout or main checkout has a decision | Applies that decision, as the server does |
   | Outside git, no decision | Starts at once |
   | Inside git, no decision | Asks whether to trust the folder. Codex saves the answer, for that folder only |

   A new conversation that may write, as in YOLO, makes the server itself save trust for the main checkout, so its pane starts without the question. For a new conversation the relay is therefore decided after it is opened. For a resumed or forked one it is decided before: such a conversation may go on with a turn at once, and nothing may be asked of the server between opening it and the subscription. The server's rules are ported: the same checkout lookup and worktree registration checks, read from files without running git. The relay writes nothing to the user's configuration and gives the server no trust. Calls and mail require an active session.
3. The [subscription](../../plugins/codex/native/subscription.rs) reads the server's own events. A call from a shim started by that server must match one outstanding MCP item by thread, turn, call ID, server, tool and arguments. The host consumes the match once. KeepDeck determines the current role through its normal command registry. Hooks have their own credential and must name the same conversation. Closing the terminal or losing the subscription revokes the grant.

### Restoring a conversation

Codex can restore permissions from history, including a previous YOLO choice. For an ordinary resume or fork the adapter first resolves current project defaults on the same server with an ephemeral thread. It has no saved history, model turn or KeepDeck credentials. The adapter unsubscribes immediately, supplies the resolved permissions to the real conversation and rejects a mismatch. Only an explicit YOLO launch asks for full access.

Codex 0.179.0 and later isolate the temporary thread with `isolatedDynamicTools`. The 0.177 and 0.178 releases ignore that flag. For these versions the adapter reads the project’s MCP server names via `config/read` and disables each entry, apps and plugins for that temporary thread only. Codex merges an empty table with its existing settings, so clearing the table would still start configured servers. The cold restore test adds a required stdio server to the disposable profile and checks for exactly one launch by the restored conversation.

The [isolated host test](../../integration/codexPanes.host.test.ts) finishes a turn and closes the old pane before calling `thread/resume` with the same ID and fresh credentials. It moves the conversation from a member to a lead on the same server, then back to a member after restarting the server. The KeepDeck catalog stays available. The journal records the new pane and only the lead can assign a task. Each new briefing and mail delivery follows the current role. **Previous briefings and mail remain visible in the conversation history.** Moving a conversation across roles transfers that history.

The test checks the binding, `SessionStart`, `UserPromptSubmit` and `Stop` against the pane and conversation. A note queued while the model's final response is held reaches the next model request once through `Stop`. Before PTY registration the adapter allows discovery, rejects calls and drops hook reports without replay.

[T3 prepares the mapping and loads the MCP session](https://github.com/pingdotgg/t3code/blob/b7f15cc54440cc5314ce184dc3586d6ae0ea9942/apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts#L9076-L9090) before [issuing `turn/start`](https://github.com/pingdotgg/t3code/blob/b7f15cc54440cc5314ce184dc3586d6ae0ea9942/apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts#L9221-L9235). In KeepDeck the stock TUI owns the first turn. Letting it start six seconds before activation lost four reports, including the binding. The next prompt did not replay them.

The host releases the client only after activation and a live pane check. A private Unix socket in the disposable profile carries a single ready byte and closes before `exec`. The launch fails on disconnect or a 15-second timeout. Closing a pane cancels its pending launch. The integration test cancels one pending pane and delays another by six seconds, checking actual client starts, binding and mail. The subscription test covers losing the server while waiting. This step neither forwards protocol traffic nor keeps a process running alongside the TUI.

### Native Codex tools

These are separate from KeepDeck's MCP catalog. The loopback Responses fixture observes the following behavior with Codex 0.179.0.

| How the conversation starts | `codex_tui` tools |
| --- | --- |
| Direct TUI | 13 in the request |
| Remote TUI creates the thread | 6 available on demand |
| Earlier control without `dynamicTools` | 0, including after resume |
| KeepDeck supplies the remote TUI's schemas at creation | 6 available on demand, including after a server restart |

The adapter checks the minimum version in the server’s `initialize` response. All supported releases use the same [remote tool declarations](../../plugins/codex/native/remote-tools-0.179.0.json). A missing or malformed server version stops the launch. The adapter sends `dynamicTools` only at creation. The shared pane scenario passed on 0.177.0, 0.177.1, 0.177.3, 0.177.4, 0.178.0, 0.179.0 and 0.180.0-alpha.8. The integration test independently compares the entire snapshot with a stock remote TUI's declaration in a disposable profile. It exercises `list_threads` and KeepDeck's `workspace_list` across warm and cold restore. After restart it also reads, polls, renames, archives, lists and restores the closed control thread.

The snapshot contains the declarations emitted by [OpenAI Codex 0.179.0](https://github.com/openai/codex/blob/def35dcf1e9d26e96d542cbe87d9db15d088cb6b/codex-rs/tui/src/dynamic_tools.rs#L158-L286), copyright 2025 OpenAI, under the [Apache License 2.0](../../LICENSE). To validate another version, capture only `session_meta.payload.dynamic_tools` from its clean remote control, review the differences and run the complete fixture before changing the snapshot. The TUI itself executes these calls. Its [remote transport](https://github.com/openai/codex/blob/def35dcf1e9d26e96d542cbe87d9db15d088cb6b/codex-rs/tui/src/dynamic_tools_mcp.rs#L80-L98) does not offer the full direct-mode catalog.

KeepDeck reserves each resumed ID before sending the RPC and rejects overlapping resumes. Keep one TUI per conversation. Other clients attaching independently to the socket cannot be distinguished by thread ID. On 0.180.0 or later, a team client uses the relay even when the folder needs no trust adjustment. The [thread handler](../../plugins/codex/native/pane_threads.rs) checks the connecting process against the live terminal. It restores the pane’s hooks and MCP servers on a non-ephemeral user `thread/start` for the same folder. It reads effective developer instructions again for this start. An explicit client text takes precedence. A failed read leaves role delivery to hooks.

The response must match a pending request on this connection, identify the same folder and return a free thread ID. Only then does the adapter move the grant and clear outstanding tool calls. The new connection supplies the server events for that thread. The original control socket unsubscribes from the previous thread and continues to guard the lease. The old ID stays reserved until the subscription ends. On 0.180.0 or later a new client checks that the server has unloaded a thread before resuming it. A loaded thread would ignore the new client’s hooks and MCP configuration. If another client still holds it, KeepDeck refuses the resume. A lost relay connection drops outstanding calls. Use KeepDeck to fork a managed conversation. The relay does not follow arbitrary TUI switches to existing threads.

To run both Codex paths on macOS with a native Codex executable (0.177.0 or later), use

```sh
cargo build --locked -p keepdeck --features host-harness --bin kd-host
KEEPDECK_TEST_CODEX="$(command -v codex)" \
  KEEPDECK_HOST_BINARY="$PWD/target/debug/kd-host" \
  pnpm test:host integration/codexPanes.host.test.ts
```

## Verification

[Host lifecycle tests](../../src/app/agentOrchestrator/sharedService.host.test.ts) exercise launch failure and process loss. The [six-terminal fixture](../../integration/sharedFleet.host.test.ts) exercises the pool with synthetic adapters and real CLIs across two workspaces. The launchers substitute isolated profiles. The Codex clients use the built-in native adapter. The [Codex pane test](../../integration/codexPanes.host.test.ts) checks direct launches, tool catalogs, CLI approvals and role enforcement. [OpenCode](../../integration/sharedOpenCode.host.test.ts), [Native](../../integration/sharedOpenCodeNative.host.test.ts), [fork](../../integration/sharedOpenCodeFork.host.test.ts) and [skills](../../integration/sharedSkills.host.test.ts) cover protocol behavior on synthetic data. On macOS, point `KEEPDECK_HOST_BINARY` at a host-harness build of `kd-host` and set `KEEPDECK_TEST_CODEX`, `KEEPDECK_TEST_OPENCODE` and `KEEPDECK_TEST_OPENCODE_NATIVE` to the corresponding executables. Run the integration fixtures with `vitest.host.config.ts`.

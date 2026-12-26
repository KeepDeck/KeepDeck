# Terminal program status (OSC 7501)

KeepDeck reads [OSC 7501](https://soloterm.com/docs/terminal/program-status)
from pane PTYs, including hidden ones. Support starts in the terminal.
Each built-in agent plugin opts in separately. The three integrations below
follow the root record. A named task can finish while the pane is still busy.

| Plugin | OSC `app` | What a root result covers |
|---|---|---|
| [Claude Code](claude-code.md#terminal-status) | `claude-code` | The session, including goal evaluation and work that wakes the agent |
| [Codex](codex.md#terminal-status-and-goals) | `codex` | The displayed chat, including automatic turns under `/goal` |
| [Kimi Code](kimi.md#status) | `kimi-code` | The foreground turn. The main journal adds goal and detached task state |

With no terminal reports the plugins still process their hooks and store
records. With no reporters the terminal can still show activity in a live pane.
Kimi can briefly report completion between automatic turns before the journal
is available.

## What reaches a plugin

1. [keepdeck-vt](../../crates/keepdeck-vt/src/facts/program_status.rs)
   reads a record across arbitrary PTY chunks. A BEL or ST terminates it.
   The terminal answers a `?` support probe using the same terminator.
2. The terminal feeder sends each valid record in order as
   `TerminalFact::ProgramStatus` with the PTY session id. No view has to
   be mounted. The terminal never passes along notification text.
3. [The status channel](../../src/app/agentStatusChannel.ts) looks up
   the live pane by PTY session and checks the plugin's `app` selector.
   A program record can only enter the status decoder. It cannot bind a
   conversation, request mail, provide a hook reply or approve an action.
   Any program in a PTY can print an escape sequence, so `app` is a routing
   label only.
4. The plugin maps observations to existing `AgentStatusEvent` values.
   The shared tracker applies those events and the usual notification rules.

The [plugin API](../../packages/plugin-api/src/context/status.ts) delivers
these fields. An absent optional field arrives as `null`.

| Field | Meaning |
|---|---|
| `state` | `idle`, `working`, `blocked`, `done`, `error` or `clear` |
| `app` | Program name, at most 32 bytes. A plugin can opt into unnamed reports with `app: null`. An unnamed `clear` also reaches named subscribers. |
| `id` | Record id. The root has no id. Named records can describe separate dialogs or jobs. |
| `reason` | The protocol's `kind` on a blocked record, one of `permission`, `question` or `auth` |
| `progress` | Integer 0–100 on working or blocked records |

The parser rejects records over 4 KiB, malformed lifecycle fields and
duplicate lifecycle keys. It ignores unknown extensions. A clear with an id
applies to the named subtree. A root clear withdraws the program's report.
Neither constitutes proof of success.

## Connecting another CLI

Declare `"minApiVersion": 98` in the [plugin manifest](../../packages/plugin-api/src/manifest/version.ts) and add `program` to the agent's
existing `status` contribution. No terminal or activity reducer change is
needed. This minimal example assumes the CLI emits a single root record
and uses OSC as its only source of starts and successful completions.

```ts
import type { AgentStatus } from "@keepdeck/plugin-api";

const program: NonNullable<AgentStatus["program"]> = {
  app: "example",
  normalize(record, at) {
    if (record.id !== null) return null;
    switch (record.state) {
      case "working": return { kind: "turn-observed", at };
      case "done": return { kind: "turn-end", at };
      case "error": return { kind: "turn-failed", at, error: "unknown" };
      default: return null;
    }
  },
};
```

For a CLI with several sources, use the third argument of `program.normalize`.
It is the same per-pane checkpoint seen as `context.state` by the hook and
store normalizer. Return a `StatusReduction` to update it. Keep both
normalizers pure. A hook can be previewed and then decoded again when the
reply is delivered. Avoid restarting the activity clock on repeated
`working` reports or progress updates.

The terminal can report work before spawn resolves or before the CLI binds
a new conversation in the same process. The host can reapply the current
working or blocked root to that PTY. It never restores an old result to a
new conversation. Named records stay independent of the root.

A key pressed at an approval normally ends its wait, because some CLIs never
report the answer. While the root says `blocked` it does not: the program
reports the end of the wait itself.

## Checking an integration

Use the CLI's actual `app` value. These sample bytes illustrate a complete
cycle for the example plugin.

```sh
printf '\033]7501;state=working:app=example\007'
printf '\033]7501;state=done:app=example\033\\'
```

The [VT tests](../../crates/keepdeck-vt/tests/facts.rs) cover input and
queries. The [native PTY test](../../src-tauri/src/terminal_core/tests.rs)
checks hidden terminals. The [integration tests](../../integration/statusReplyIntegration.test.ts)
exercise routing, new conversations, mail, waits, interruption and completion.

# Design

Where code goes in KeepDeck and why. The same rules hold for Rust and TypeScript.

## Crates

A crate under `crates/` is a feature's or a utility, never a layer.

- **`crates/<feature>/impl`** holds the whole feature. Its layers are modules:
  - `domain`: the machines, the rules, and the ports for what the feature needs from the world. Pure: no IO, clock, randomness, threads, tokio or Tauri, and nothing from `infrastructure`. A test reads its source and holds it to that.
  - `infrastructure`: the ports' implementations and the machines' handlers. It does IO, reports typed results and decides no product rule.
- **`crates/<feature>/api`** holds what other features use, and nothing else. It appears once another feature needs it, and is pure. A feature never depends on another's `impl`. What no feature offers, it declares as a port of its own.
- **`crates/keepdeck-*`** are tools that know no feature. A tool that grows a rule or a machine is a feature.
- **`keepdeck-fsm`** is what `domain` writes machines against; **`keepdeck-fsm-runtime`** is what `infrastructure` runs them on.
- **`src-tauri`** builds the features, links them, holds the Tauri commands and is the only code that speaks Tauri. A command decodes, calls the feature and encodes the answer.

A port is a narrow trait with what its user needs. It is the one interface that may have a single implementation: it is a boundary, not speculation. Otherwise add no wrapper, option or abstraction before a real consumer needs it.

A dependency is added once, in one version: in `packages/ui-kit` when the host and plugins need it, in a tool crate when two crates do.

## Where a piece of code belongs

| It is | It lives in |
|---|---|
| A business rule: when something may start, what an operation still owes, what a failure means | A machine in the feature's `domain`. A calculation with no state over time may be a plain function beside it |
| What a feature needs from storage, a process, another feature or the app | A port in `domain`, implemented in `infrastructure`, or in `src-tauri` when it reaches another feature or Tauri |
| A tool several crates share | `crates/keepdeck-*` |
| One machine's output becoming another's input | A link in `infrastructure`, or in `src-tauri` across features |
| A data owner on the page, carrying out what a machine commands | `src/app`. The page knows a machine only through its wire, never its rules |
| What to show, in what order, with what words, what is open | `src/presentation`, as a pure function or object |
| Markup and emitted intent | `src/components` |
| Subscriptions and effects on the page | A hook or feed beside the component, or the app's controller. Its decisions come from presentation or a machine |
| The wire between Rust and the page | Rust types exported into `src/ipc/generated`. Never written by hand |
| A component, helper or dependency the host and plugins share | `packages/ui-kit`. It is bundled per consumer, so it holds no module state |
| A contract between the host and plugins | `packages/plugin-api`, versioned. Support for older plugins lives at its gate |
| A plugin's own policy | The plugin. The host offers mechanisms, not one plugin's policy |

Being pure, testable or written in Rust does not make something domain. Ask what would make it change: a rule about git is domain, a rule about what a tab shows is presentation, a rule about layout is CSS.

A rule found anywhere else is legacy, the page's `src/domain` included. When a change touches it, move it; add nothing new beside it.

## Machines

A machine is one consistency boundary: the state that must be decided in one step, and the rules that decide it. A feature may have several.

- **Split** when parts of the state never change together, or when their rules speak unrelated vocabularies.
- **Keep together** when two concerns must agree in the same step, or one cannot decide without reading the other.

Machines meet only through events, wired outside both. No machine's state, `update` or `work` holds another machine or calls its rules.

- **A fact becomes an event.** A link watches the first machine's `state()` and sends the second an event of its own. The stream keeps only the latest state, so watch for a fact that stays true, not for each change.
- **An effect becomes an event.** The first machine's handler carries out the effect by sending the second an event.

Each machine declares its own events and effects, and the wiring translates. They may hold another feature's `api` types, never its internal ones.

### Writing one

- **`update` or `work`:** if the machine were started in this state, must this be done? If yes, `work` lists it. If no, `update` asks for it as the event's effect. Never both: it would be done twice.
- **Work is known by its value.** The value names its owner and attempt, and holds exactly what makes it different. Work equal to work already owed is not started again.
- **Work survives being done twice,** because a restart does it again.
- **A result names its owner and attempt,** and `update` checks both. Work is never stopped, so a result can arrive after the state that needed it is gone. An owner's id is never reused.
- **The framework recovers nothing.** Work that fails sends nothing unless its handler sends an event about it.
- **A table of rules** fits one entity, when each event names that entity and changes only it. The table names every event, never a bare `_`.
- **Never hold a borrow of the state across an await.**
- **A check that guards a write** holds only when nothing writes between them, so the writes it guards go one at a time.

## The lifecycle machine

`crates/lifecycle/impl` owns every start, stop, suspend, resume, fork, close and archive of agents, teams and workspaces, and every worktree made or removed.

- The page asks with an intent, or a lease before a launch. It carries out what the machine commands and answers with an outcome. A refusal is an outcome with a code, not a throw.
- The native doors refuse an unsafe act by themselves: a launch needs the machine's permit, and a folder an operation holds is not deleted.
- What an operation still owes is journaled, and finished after a crash or a quit.
- Helper processes are outside it today: MCP servers, plugin RPC servers, voice, `exec_run_once`.

## Codes and formats

- What a caller tells apart is an enum variant with its data. Nothing decides on the content of a string. Text from outside, such as a tool's stderr, only travels as data.
- The words for a family of codes live in one presentation function, and every surface uses it. Journals and stores keep codes, so a later build can word them anew.
- A field added to anything journaled, stored or sent still reads the old form, through a serde default or a migration. An entry that does not decode is dropped, and its operation's undo with it.
- Generated types are regenerated from Rust and committed with the change.

## Signs that the design is wrong

- A component, an effect or a Tauri command branches on a business fact.
- The same condition stands at several call sites of one feature.
- A test needs a `reset`, a `dispose` or a cast that production does not. Fix the lifetime or narrow the port.
- A machine keeps growing state that nothing else in it reads.
- A Rust struct has a positional field that means something. Name it.

# keepdeck-lifecycle

The lifecycle of KeepDeck's projects, teams and panes — creating them,
seating agents, continuing conversations, closing, archiving — as pure rules
written on `keepdeck-fsm` (`crates/keepdeck-fsm`). One machine with one
queue: every intent, every result of work and every timer goes through it one
at a time, so the rules need no locks.

Its layers are two modules. `domain` holds the rules and is pure: no I/O, no
clock, no threads, nothing from `infrastructure` — a test reads its source and
holds it to that. `infrastructure` runs the machine on `keepdeck-fsm-runtime`:
its handler is the only one that touches the world for it — the journal on
disk itself, and git, plantings, the stores and the sessions through the
`Doors` port the domain declares. The app (`src-tauri/src/lifecycle`) holds
the journal folder's claim, implements `Doors`, and starts the machine.
Processes are stopped by the sessions machine, a feature of its own.

## What lives here

| Module | Owns |
|---|---|
| `domain::ids` | The names the lifecycle gives: project and team tokens drawn by the door; pane, operation, permit and attempt counters that only grow within a launch; the exact id of a command |
| `domain::dir` | A directory's key — trailing slashes and surrounding space make no other folder |
| `domain::doors` | The port to what the lifecycle needs beyond its journal: git, the stores, the sessions machine, the start boundary |
| `domain::model` | The closed set of intents, how each meets another (exclusive, additive, gated), which keep a journal entry, the consent a Close carries, the refusals and the answer, and the strategy of each teardown |
| `domain::command` | The commands to the data owners that stay in TS — deck, boards, mail, launch state, notices, the fork step — and their answers |
| `domain::journal` | What the entry of an unfinished operation holds |
| `domain::places` | A team's place — `kd-<project>-N`, `kd/<project>/N` — and the first one nobody holds |
| `domain::world` | The living part of the deck as the machine keeps it: projects, teams and where they run, panes |
| `domain::machine` | The machine itself — `State`, `Event`, `Effect`, `update`, `work` — and the snapshot TS reads |
| `infrastructure::journal` | The journal on disk: one file per entry, written atomically; an entry's file name and format; how boot reads the files back |
| `infrastructure::handler` | The machine's effects carried out: the journal, the doors, the replies to whoever requested |
| `infrastructure::requester` | The machine for its callers: request-reply on `keepdeck_fsm_runtime::request` (`AskId` is the correlation id, `Effect::Answer` the reply), and what a request heard as the webview's `Reply` |
| `infrastructure::machine` | The machine started on the journal in a folder, behind its requester |

## The machine

`update` applies an event, then lets every operation go as far as the state
now allows: a step waits on facts — an entry on disk, a deck command
durable, the last session of a team ended — never on which event made them
true. Inside, by module:

| `domain::machine::…` | Owns |
|---|---|
| `capture` | Who goes first: exclusive operations hold a pane, a team, a project or a folder; additive ones go one after another; a Close takes over a creation and an archive, a project close joins a disband |
| `launch` | Permits for one owner and one target, spent by one admission; the sessions the sessions machine reports; a late session of something forgotten is stopped |
| `teardown` | The one core of every teardown: queued behind the additive operations begun before it, journaled with its final membership, «forgotten» and «retire», rows and stops, the start boundary, the plan read before the first removal, the steps, the debt |
| `create` | Projects, teams with their places and tickets, seats, resumes, relocations, and the fork — finished only once its launch is bound, rolled back whole otherwise |
| `boot` | The barrier, the handshake with its five load states, the operations the journal left, the reconciliation |
| `snapshot` | What TS sees: phases, each team's gates, «forgotten», the commands owed |

## The journal

One JSON file per operation, `op-N.json`, in `~/.config/keepdeck/lifecycle/`.
Only operations with a step that cannot be taken back keep one; it is on disk
before that step, and removed once every step is done and the operation's last
deck command is saved. In normal running the folder is empty.

`checkouts/` beside them holds a receipt for each worktree KeepDeck made: the
proof that it may remove that worktree and its branch. An operation that
removed both writes so in its entry, then removes the receipt, then the entry,
so a crash at any point leaves enough to finish. A receipt stays when the
checkout or the branch does, when nothing recorded their removal, and after a
removal that leaves the branch by design: an unheld worktree, or one removed
in the Git client.

An entry is self-sufficient: the tail of its operation needs nothing else. It
names no sessions — session ids start again with each launch.

Entries are written in format 2. Format 1 called a project a workspace: its
keys are renamed in memory, and the file stays as it was until its operation
writes it again or ends. Receipts name no format and are read by the key they
have.

An entry boot cannot read — corrupt, written by a newer build, misnamed — is
never replayed. It is moved to `unread/`, over nothing kept there before, and
boot goes on without it. What it would have removed stays held by the place
rules, as anything on disk does. A receipt that does not read proves nothing;
it and a stray file stay where they are. The log names these files and never
their content. A folder that cannot be read, or an entry that cannot be moved,
stops the start.

## Tests

```sh
cargo test -p keepdeck-lifecycle
```

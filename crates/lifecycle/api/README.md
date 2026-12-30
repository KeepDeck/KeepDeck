# keepdeck-lifecycle-api

What the lifecycle (`crates/lifecycle/impl`) offers other features, and
nothing else. Another feature depends on the lifecycle only through this
crate, never its `impl`.

It holds the following models:
- `WorkspaceId` and `LiveRoots`, the local workspace and team directories
  with their attachment generations within this launch.
- `SessionId`, the id of a session the lifecycle launched — what the terminal
  feature keys its table by;
- `PaneId`, a pane (`pane-N` on the deck), and `AttemptId`, an admitted launch
  attempt — what the PTY feature keys its process table and its start
  boundary by;
- `TeamId`, a team (`team-` and a token on the deck) — what the arrangement
  feature's frame door is asked for, with the team's panes.
- `Load`, how the deck loaded — what the page tells the lifecycle at its
  handshake, and the arrangement feature with the deck's teams;
- `ModelChoice`, the model a pane's agent is started with, and its effort —
  what a fresh start hands on, unread, to whoever builds its launch.

It is pure: no IO, no clock, no threads, no rules. A test reads its source and
holds it to serde and ts-rs.

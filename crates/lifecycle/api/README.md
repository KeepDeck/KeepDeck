# keepdeck-lifecycle-api

What the lifecycle (`crates/lifecycle/impl`) offers other features, and
nothing else. Another feature depends on the lifecycle only through this
crate, never its `impl`.

Today it holds four models:
- `SessionId`, the id of a session the lifecycle launched — what the terminal
  feature keys its table by;
- `PaneId`, a pane (`pane-N` on the deck), and `AttemptId`, an admitted launch
  attempt — what the PTY feature keys its process table and its start
  boundary by;
- `TeamId`, a team (`team-` and a token on the deck) — what the arrangement
  feature's frame door is asked for, with the team's panes.

It is pure: no IO, no clock, no threads, no rules. A test reads its source and
holds it to serde and ts-rs.

# keepdeck-pty-sessions

The PTY feature: KeepDeck's terminal sessions — a program in a pseudo-terminal,
its output read and handed on, its input written, its stop. The
pseudo-terminal itself and the process in it are the `keepdeck-pty` utility's;
what is done with them is this crate's.

- `domain::sessions` — the sessions machine: every session of a launch is a
  row, and stopping one is its stop rule (TERM, the grace, KILL, the bound).
  Beside it, the rule of who speaks for a pane (`judge_caller`).
- `domain::wire` — what the doors take from the page and give it back: the
  spawn request, a session's events, the end of a stop; which program a
  request runs, and which of its secrets a session holds.
- `infrastructure::sessions` — the machine running: its handler, and the doors
  that open a session, stop it, write to it, resize it and ask who a caller
  speaks for.
- `infrastructure::table` — the table that owns every session's process.
- `infrastructure::boundary` — the start boundary every launch crosses.
- `infrastructure::reader` — one thread per session reads its PTY to the end
  and pushes what it reads onto the session's queue, the exit last.
- `infrastructure::output` — that queue.
- `infrastructure::delivery` — a session's output to the page.
- `infrastructure::standing` — where a process stands to a terminal, as the
  kernel tells it.

The domain is pure, and `tests/domain_is_pure.rs` holds it to that. The crate
knows no Tauri: the app (`src-tauri`) builds it, admits each launch through
the lifecycle before its spawn door, and wires it to the rest.

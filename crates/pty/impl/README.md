# keepdeck-pty-sessions

The PTY feature: KeepDeck's terminal sessions — a program in a pseudo-terminal,
its output read and handed on, its input written, its stop. The
pseudo-terminal itself and the process in it are the `keepdeck-pty` utility's;
what is done with them is this crate's.

- `domain::sessions` — the sessions machine: every session of a launch is a
  row, and stopping one is its stop rule (TERM, the grace, KILL, the bound).
  Beside it, the rule of who speaks for a pane (`judge_caller`).
- `infrastructure::reader` — one thread per session reads its PTY to the end
  and pushes what it reads onto the session's queue, the exit last.
- `infrastructure::output` — that queue.
- `infrastructure::standing` — where a process stands to a terminal, as the
  kernel tells it.

The domain is pure, and `tests/domain_is_pure.rs` holds it to that. The crate
knows no Tauri: the app (`src-tauri`) builds it and wires it to the rest.

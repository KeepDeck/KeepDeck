# keepdeck-pty-sessions

The PTY feature: KeepDeck's terminal sessions — a program in a pseudo-terminal,
its output read and handed on, its input written, its stop. The
pseudo-terminal itself and the process in it are the `keepdeck-pty` utility's;
what is done with them is this crate's.

A session has a mode, chosen at its start. A **Pane** session's output goes to
a screen of the app's terminal engine, every byte: when the screen is behind,
the program waits. A **Bytes** session's output goes to the page as raw bytes,
and its program never waits on the page: past the cap, the oldest output goes
and the gap is announced in the stream.

- `domain::sessions` — the sessions machine: every session of a launch is a
  row, and stopping one is its stop rule (TERM, the grace, KILL, the bound).
  A session nobody hears any more — its page's channel gone — is stopped if
  it is Bytes and runs on if it is Pane. Beside it, the rule of who speaks
  for a pane (`judge_caller`).
- `domain::mode` — the mode, what a full queue does in it, and who drives a
  session's PTY (`Sessions::accepts` in the machine holds it, and says why
  not as a code).
- `domain::screens` — the port to the screens a Pane session's output goes
  to; the app implements it.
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
- `infrastructure::output` — that queue, dropping or waiting at its cap.
- `infrastructure::delivery` — a session's output onward: a Bytes session's
  to the page, a Pane session's to its screen.
- `infrastructure::standing` — where a process stands to a terminal, as the
  kernel tells it.

The domain is pure, and `tests/domain_is_pure.rs` holds it to that. The crate
knows no Tauri: the app (`src-tauri`) builds it, admits each launch through
the lifecycle before its spawn door, and wires it to the rest.

## A flood in a Pane session

`cat` of 100 MB of numbered lines in a Pane session, through the spawn door
into the app's terminal core (`cargo test -p keepdeck --release cat_100_mb
-- --ignored --nocapture`, run by hand, not in CI): the screen's last Frame
shows the file's tail byte for byte, each row the line of its number, and
the lines' titles came in order. The one run so far — when every line's
title was still told — had it on the screen 0.98 s after the spawn, about
100 MB/s (December 2026, an M2 Pro). Nothing was dropped: `cat` writes
faster than the screen reads, and it waited for the screen. The same test
with 8 MiB runs with the app's tests.

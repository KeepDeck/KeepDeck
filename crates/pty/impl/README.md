# keepdeck-pty-sessions

The PTY feature: KeepDeck's terminal sessions — a program in a pseudo-terminal,
its output read and handed on, its input written. The pseudo-terminal itself
and the process in it are the `keepdeck-pty` utility's; what is done with them
is this crate's.

- `infrastructure::reader` — one thread per session reads its PTY to the end
  and pushes what it reads onto the session's queue, the exit last.
- `infrastructure::output` — that queue.

It knows no Tauri: the app (`src-tauri`) builds it and wires it to the rest.

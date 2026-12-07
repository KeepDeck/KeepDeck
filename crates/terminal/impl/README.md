# keepdeck-terminal

The terminal feature: what a pane shows and when — the Frame, its theme,
the keys, the page's layout of the views and each terminal's own machine,
as a pure domain — and its infrastructure: the feeder that reads each
terminal's output into its screen on a thread of its own and answers its
program through the ordered write, the packer of the histories, the GPU
painter and, on macOS, the display below the page. The crate's docs
(`src/lib.rs`) describe each part.

## A terminal and its program

A terminal is opened with its PTY as a port of the domain, `PtyWriter`:
bytes go to the program in the order given, each buffer whole and never
interleaved with another, and the caller never waits for them; a size
reaches the PTY at once. `OrderedWrite` implements it — one unbounded
queue and one writer thread per terminal, the size not queued behind the
bytes; how the bytes reach the PTY is the two closures the app gives it.
Through that port the feeder carries out:

- **Answers.** After each piece of output, the screen's answers to what
  the program asked (device attributes, the cursor's place, the colours)
  are written at once — whether or not any view shows the terminal, and
  inside an open synchronized update too, which holds only the Frames.
- **Facts.** What the program reported about itself — its title, its
  directory, a prompt's marks, the clipboard — is handed out as
  `Out::Fact`, in order, as read.
- **Input.** «Paste and send» is one command of the domain,
  `Input::Paste { text, submit }`: the paste is one write — line breaks as
  CR, bracketed only when the program set `?2004` by the time the feeder
  reaches it, nothing for an empty text — and Enter, when `submit`, a
  write of its own after it. Input comes through the terminal's inbox, so
  an answer and the input around it reach the program in the order they
  arose. A fallen screen takes no input.
- **Size.** The size the terminal's machine owes the program, after the
  resize-end wait, goes to the PTY's resize.

At most 256 KiB of a terminal's output (`OUTPUT_IN_FLIGHT`) is handed to
its feeder and not read yet. `Terminals::output` waits past that, so a
flood fills the PTY side's queue — where the PTY feature decides, by the
session's mode, whether the program waits — and not the feeder's inbox. A
release lets an output waiting there go, its bytes dropped; a release
answers whether a terminal was open.

## What a feeder costs

A terminal's feeder reads every piece of its program's output as it comes,
with no wait for more, and outside a synchronized update builds a Frame of
the live screen for each piece on its own thread.
`cargo bench -p keepdeck-terminal --bench feeder`, run by hand and not in
CI, measures that through the terminals' public API: 120×40, 10 000 rows of
history, agent-like output with SGR from a seeded generator, no queries. The
CPU is the whole process's — the feeder, the history's packer and the
bench's own thread, which only hands the pieces over and waits. The last
run (December 2026, this machine):

| Load | Read | CPU | Frames | CPU a Frame |
|---|---|---|---|---|
| A heavy agent: 311 KB/s in 4 KiB pieces, 5 s | at its pace | 1.75% of a core | 75.9 a second | 231 µs |
| A flood of 100 MB in 4 KiB pieces | 44.7 MB/s | 2.45 s | 24 415 | 100 µs |
| The same flood in 64 KiB pieces | 84.3 MB/s | 1.35 s | 1 526 | 882 µs |
| The same bytes through a bare emulator, no Frame | 91.1 MB/s | 1.10 s | — | — |

Sixteen heavy agents would take about 28% of one core. Under a flood the
emulator's reading sets the pace: with a Frame for every 4 KiB piece, the
Frame, its hand-over and the packing take 55% of the feeder's CPU (55 µs a
Frame) and halve the rate; in 64 KiB pieces they take 18%, and the feeder
reads within 8% of the bare emulator.

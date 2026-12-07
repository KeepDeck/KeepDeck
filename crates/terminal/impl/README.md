# keepdeck-terminal

The terminal feature: what a pane shows and when — the Frame, its theme,
the keys, the page's layout of the views and each terminal's own machine,
as a pure domain — and its infrastructure: the feeder that reads each
terminal's output into its screen on a thread of its own, the packer of
the histories, the GPU painter and, on macOS, the display below the page.
The crate's docs (`src/lib.rs`) describe each part.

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

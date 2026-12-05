# keepdeck-vt

A VT emulator by the xterm standard: the bytes a program writes to its
terminal, parsed (a Paul Williams state machine) and applied to a screen of
fixed-width cells with its scrollback, its modes and the replies the terminal
owes the program. It is a utility: no IO, no clock, no threads, no product
rule and no machine — a caller feeds it bytes and reads the screen.
`tests/pure.rs` reads its source and holds it to that.

## What it offers

- `VtEmulator` — `process` the program's bytes, `resize` the screen, `view`
  the rows (scrollback first, then the screen) with the first one's line
  number, `take_responses` to write back to the program, and the modes and
  facts the program set: mouse protocol, bracketed paste, application cursor
  keys, focus reporting, the title and the working directory (OSC 7).
- `Cell`, `Row`, `CellFlags`, `TermColor` — what a cell holds. Colours stay
  codes: `Default`, an index, or a 24-bit value. `xterm_256` gives the xterm
  standard's colour for indexes 16–255; the sixteen below are a theme's.
- `LineNo` — a line of output's number, the one type every layer above keys a
  line by. The view numbers its rows: whoever reads it never counts evicted
  lines itself.

## What it does not know

Pixels, fonts, colours as a theme paints them, scrolling a view, selection, or
any process: drawing the screen and running the program are the terminal
feature's.

## Where it comes from

Forked from ClaudeWrapper's `term_core` (Apache License 2.0, by the same
author). `NOTICE` names the origin and every change made in the fork.

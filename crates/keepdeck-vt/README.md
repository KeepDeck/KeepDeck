# keepdeck-vt

A VT emulator that follows xterm.js 5.5: the bytes a program writes to its
terminal, read as xterm reads them and applied to a screen of fixed-width
cells with its scrollback, its modes and the replies the terminal owes the
program. It is a utility: no IO, no clock, no threads, no randomness, no
product rule and no machine — a caller feeds it bytes and reads the screen.
`tests/pure.rs` reads its source and holds it to that.

## What it offers

- `VtEmulator` — made from a `Setup` (size, scrollback, base palette, LNM,
  cursor blink). `process` the program's bytes (it stops right after a
  sequence that closes a synchronized update, DEC 2026, and is called again
  with the rest; `end_synchronized_update` closes one the program left
  open), `resize` the screen, `view`
  the rows (scrollback first, then the screen) with the first one's line
  number, the cursor and the colours; `modes` to encode input and draw by
  (mouse protocol, bracketed paste, application cursor keys, focus reporting,
  synchronized output, the alternate screen); `set_focused` when the
  terminal gains or loses the focus; `take_responses` to write back to the
  program; `take_facts` for what the program reported about itself
  (title, icon name, working directory, prompt marks, clipboard requests);
  `take_changes` for the lines that changed since the last take.
- `Cell`, `Row`, `CellFlags`, `UnderlineStyle`, `TermColor` — what a cell
  holds: its grapheme cluster, its width (a wide cluster's head and spacer),
  colours as codes (`Default`, an index or a 24-bit value), its attributes,
  the underline's style and colour (SGR 4:x and 58) and its hyperlink
  (OSC 8). `Colors` resolves a code to RGB: the base palette for 0–15, the
  xterm standard for 16–255, as the program last set them (OSC 4/10/11/12).
- `encode_key`, `encode_paste`, `VtEmulator::report_mouse`,
  `VtEmulator::wheel` and `VtEmulator::move_to_cell` — what the user does, as
  the bytes xterm 5.5 sends for it in a macOS WebKit pane (Option is the
  third level, not Meta): a key press (`KeyPress`), a paste (line breaks to
  CR, bracketed when asked), a mouse event (`MouseEvent`, in the program's
  protocol and encoding), a wheel turn (`Wheel`: a report, the arrow keys on
  a screen with no scrollback, or a scroll of the view) and an Option+click
  (the arrow keys that walk the shell's cursor to the cell).
- `LineNo` — a line of output's number, the one type every layer above keys a
  line by. The view numbers its rows: whoever reads it never counts evicted
  lines itself.

## How it reads the bytes

- The parser is xterm's: its UTF-8 decoder (a malformed sequence is dropped,
  never U+FFFD), its VT500 transition table over code points, CSI and ESC
  dispatched by their exact prefix, intermediates and final byte, and OSC
  payloads collected up to xterm's limit.
- The screen is xterm's `Buffer`: a ring of lines with the scrollback, the
  cursor with its pending wrap, the scroll region, tab stops, the saved
  cursor, the wrapped flags, and the main and alternate buffers. A resize
  rewraps the main buffer's wrapped lines as xterm's reflow does.
- Text is printed by grapheme cluster as Ink counts it: UAX #29 says where a
  cluster ends (`unicode-segmentation`), string-width's rules say how many
  columns it takes (`unicode-width` for East Asian Width, and the emoji,
  default-ignorable and spacing-mark sets V8 knows, generated into
  `src/width/sets.rs`). A cluster wider than two columns pads the rest with
  blanks; a cluster that widens or narrows as code points join it moves the
  cursor with it.

Its two dependencies are `unicode-segmentation` and `unicode-width`.

## Conformance

`pnpm test:vt` runs the checks against the JavaScript the crate follows. It
regenerates nothing by default: it fails when a file it generates differs
from what the JavaScript makes now. `VT_CONFORMANCE=write pnpm test:vt`
writes them anew. The generators are `conformance/*.test.ts`:

- `unicodeSets.test.ts`: `src/width/sets.rs` and
  `tests/conformance/rgi_singles.json`, from V8's Unicode sets;
- `replies.test.ts`, `mouse.test.ts`, `paste.test.ts` and
  `moveToCell.test.ts`: what xterm 5.5 answers and sends, run as it is
  (`@xterm/headless`, and xterm's own sources with the browser parts ported
  in `conformance/xterm`);
- `keys.test.ts`: every key of the ABC and Russian – PC layouts with every
  modifier, as WebKit reports it (`conformance/webkit.ts`,
  `conformance/layouts.ts`), through xterm's key path, beside what today's
  KeepDeck sends. What macOS gives with Option, Ctrl or Cmd held is read
  from the layouts, not recorded; `conformance/manual/README.md` is the
  person's check of it.

The Rust tests (`tests/replies.rs`, `tests/mouse.rs`, `tests/paste.rs`,
`tests/move_to_cell.rs`, `tests/keys.rs`) read the committed tables and
hold the crate to them byte for byte.

## Speed

`cargo bench -p keepdeck-vt --bench vt` measures it on a pane's kinds of
output: plain lines into a full history, coloured compiler output, an Ink
app's synchronized redraws, wide text and clusters, and a reflow of a long
history. CI runs it on every push; a slowdown shows in the log.

## What it does not know

Pixels, fonts, colours as a theme paints them, scrolling a view, selection, or
any process: drawing the screen and running the program are the terminal
feature's.

## Where it comes from

Forked from ClaudeWrapper's `term_core` (Apache License 2.0, by the same
author); its parser and screen are now ports of xterm.js 5.5.0 (MIT). `NOTICE`
names the origins and every change made in the fork.

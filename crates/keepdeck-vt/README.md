# keepdeck-vt

A VT emulator that follows xterm.js 5.5: the bytes a program writes to its
terminal, read as xterm reads them and applied to a screen of fixed-width
cells with its scrollback, its modes and the replies the terminal owes the
program. It is a utility: no IO, no clock, no threads, no randomness, no
product rule and no machine — a caller feeds it bytes and reads the screen.
`tests/pure.rs` reads its source and holds it to that.

## What it offers

- `VtEmulator` — made from a `Setup` (size, scrollback, base palette, LNM,
  cursor blink). `process` the program's bytes: the read stops right after
  a sequence that opens a synchronized update, DEC 2026 (also one already
  open), or closes an open one, so the caller can show what stands before
  an update and an update whole; it is called again with the rest. It
  returns where it stopped (`Some(n)`, also when the sequence ends the
  bytes) or `None` when it read them all, and after a stop
  `modes().synchronized_output` tells an opening from a closing. The
  emulator holds no timer and no rule about showing — it only reports
  where it stopped; `end_synchronized_update` closes an update the program
  left open. `resize` the screen, `view`
  the rows (scrollback first, then the screen), each with its `RowId`, the
  cursor and the colours; `view_at` the same at any width — the history
  laid out at it, the screen's rows cut to it or filled with empty cells,
  keeping their ids, as a view narrower or wider than the program's screen
  shows them; `view_for_step` a view whose rows are not counted, to step from
  a row it has, or to count its exact height in portions while output goes on
  (`RenderView::exact_height`, `count_exact`), choose a row by its index once
  all is counted and find that row again wherever it went (`target_row`) — a
  resize, a switch of the screen or a wipe ends both the count and the row;
  `view_for_scrollbar` the same view with the history's heights summed for
  its `scroll_extent`;
  `set_history_limit` to change how many rows the
  history keeps, at once; `close_frame` when a frame of output ends (the
  lines a program printed again after ED3 or RIS take back their numbers,
  and every window `show` kept goes);
  `wipes` to count the times ED3 or RIS wiped the history, which tells a
  line they took from one the limit evicted, and `history_lost` to tell
  whether a trim the app chose dropped lines since;
  `scan` the history's lines as text, from a line toward older or newer
  ones; `snapshot` a range of the lines as they stand, to read apart from
  the emulator; `show` the rows a view of a width shows, so the history
  keeps them unpacked — one window a view, until the frame closes or `forget_view`
  says the view is gone for good; `take_pack_job`
  for a closed block of the history to `pack` on
  any thread, and `install_packed` for the result; `modes` to encode input
  and draw by
  (mouse protocol, bracketed paste, application cursor keys, focus reporting,
  synchronized output, the alternate screen); `set_focused` when the
  terminal gains or loses the focus; `take_responses` to write back to the
  program; `take_facts` for what the program reported about itself
  (title, icon name, working directory, prompt marks, clipboard requests
  and OSC 7501 program status);
  `take_changes` for the lines that changed since the last take — the
  first take counts every line as changed, so nothing is recorded for a
  caller that never takes; `take_shifts` for the text a resize gave other
  line numbers.
- `Cell`, `Row`, `CellFlags`, `UnderlineStyle`, `TermColor` — what a cell
  holds: its grapheme cluster, its width (a wide cluster's head and spacer),
  colours as codes (`Default`, an index or a 24-bit value), its attributes
  (the overline, SGR 53, among them), the underline's style and colour
  (SGR 4:x and 58) and its hyperlink (OSC 8; `Cell::hyperlink` is read by
  the terminal's link handling, by its Frame, which draws a link's cells
  dashed, and by the diff-run, against xterm's link). Blink is kept but not
  offered: nothing outside the crate reads it yet.
  `Colors` resolves a code to RGB: the base palette for 0–15, the
  xterm standard for 16–255, as the program last set them (OSC 4/10/11/12).
- `encode_key`, `encode_paste`, `VtEmulator::report_mouse`,
  `VtEmulator::wheel` and `VtEmulator::move_to_cell` — what the user does, as
  the bytes xterm 5.5 sends for it in a macOS WebKit pane (Option is the
  third level, not Meta): a key press (`KeyPress`), a paste (line breaks to
  CR, bracketed when asked), a mouse event (`MouseEvent`, in the program's
  protocol, in SGR only), a wheel turn (`Wheel`: a report or the arrow keys
  on a screen with no scrollback, for whole lines, or a scroll of the view,
  a part of a line too) and an Option+click
  (the arrow keys that walk the shell's cursor to the cell). One departure:
  a program that tracks the mouse without SGR (`?1006`, or `?1016` in
  pixels) hears none of it, as one that tracks nothing
  (`MouseProtocol::reported`) — xterm's DEFAULT encoding, `CSI M` and three
  bytes, is never sent.
- `LineNo` — a logical line's number (the rows a line took when it wrapped
  are one line), the one type every layer above keys a line by. Settled
  numbers rise and are never given to another line. After ED3 or RIS the
  numbers given are provisional until the frame closes: the lines printed
  again take back theirs, a changed line keeps its number with its new
  content, and the provisional ones are given out again. `RowId` is a
  shown row: its line and its place in it. The view numbers its rows
  (`ShownRow`: the id, the row's first cell in its line, the row): whoever
  reads it never counts evicted lines itself. `LineText` is a line's text
  with its cells (a selection's and a search's points are a line and a cell
  of it) and its clusters, each one's bytes and cells read in one walk
  (`Cluster`), `Toward` the way `scan` goes.

## How it reads the bytes

- The parser is xterm's: its UTF-8 decoder (a malformed sequence is dropped,
  never U+FFFD), its VT500 transition table over code points, CSI and ESC
  dispatched by their exact prefix, intermediates and final byte, and OSC
  payloads collected up to xterm's limit.
- KeepDeck also reads [OSC 7501 program status](../../docs/agents/program-status.md).
  A valid report yields one `Fact::ProgramStatus` in stream order. The
  emulator accepts BEL and ST and answers a `?` support probe in kind.
  It carries lifecycle fields only. Agent plugins decide what they mean.
- The screen is xterm's `Buffer`: a ring of rows, the cursor with its
  pending wrap, the scroll region, tab stops, the saved cursor, the wrapped
  flags, and the main and alternate buffers. A resize rewraps the main
  buffer's wrapped lines as xterm's reflow does. It departs from xterm on
  purpose in two places:
  - SU is the scroll a line feed does at the region's bottom, `count` times
    and no more than the region's rows, the cursor staying where it is. With
    the region at the top of the main buffer its first rows go into the
    history, under its limit, as a line feed sends them; xterm drops them.
    On the alternate buffer, and in a region below a top margin, they
    leave.
  - A row continues the row above only while that row is the one it
    wrapped from. IL, DL, SD, RI at the region's top and a scroll that
    keeps no history end the continuation of each row they stand under
    another row or under none: the row moved up into a gap (the screen's
    first row too, on the alternate buffer or with no line held above it:
    its line's head is gone, and it starts a line of its own), the row
    pushed down below the rows put in, and the first row below the
    region. Neither copy nor a resize joins two lines that never were one;
    xterm keeps the flag and joins them. Rows a scroll sends into the
    history keep their continuation, and blank rows come in continuing
    nothing.
- The main buffer's history is a line store: a line that leaves the screen
  whole is kept once, as its UTF-8 text, its style runs over a palette its
  block shares, and where its wide clusters fell, and laid out again at any
  width. Blocks hold 256 lines or 64 KiB of text. The limit counts the rows
  a line took at the width it arrived at and evicts whole lines; the rows
  of a line still on the screen wait in the ring, and one longer than 256
  rows is kept a piece at a time. A shrink sends rows into the history and
  a grow pulls the newest lines back, with their numbers. A view at another
  width reads the lines laid out at its width: their rows there are counted
  a block at a time and kept while the block holds the same lines, so
  eviction stays O(1) and a new width is counted once (a block keeps one
  other width). ED3 and RIS set
  the history aside: when the frame closes, the lines printed again match
  it by their hashes and keep their numbers (a changed line keeps its
  number too); the rest of it goes.
- A closed block no view's window shows can be packed with LZ4: the
  emulator hands it out as a `PackJob`, the caller runs `pack` on a thread
  of its own and installs the `Packed` result, which the block keeps if it
  is still there, unpacked and not shown. A window is the rows a view, at
  its width, was last shown at since the frame's close: one a view, two
  views at one width each keeping their own. Bodies never change once closed
  and a block's serial is never reused, so a late result is right or
  dropped. A packed block is read through a cache of the four bodies read
  last, which `show`, `scan`, a resize and the frame's close fill — a count
  at another width reads around it; a view's read of a packed block the
  cache does not hold unpacks it for that read.
- Text is printed by grapheme cluster as Ink counts it: UAX #29 says where a
  cluster ends (`unicode-segmentation`), string-width's rules say how many
  columns it takes (`unicode-width` for East Asian Width, and the emoji,
  default-ignorable and spacing-mark sets V8 knows, generated into
  `src/width/sets.rs`). A cluster wider than two columns pads the rest with
  blanks; a cluster that widens or narrows as code points join it moves the
  cursor with it.

Its four dependencies are `unicode-segmentation`, `unicode-width`,
`lz4_flex` (LZ4's block format, in its safe modes, without std) and
`crc32fast` for the record checksums.

## Conformance

The tables the crate is held to were generated from xterm.js 5.5 and V8
by generators since removed; the generators are kept in git history
(`git log --diff-filter=D -- crates/keepdeck-vt/conformance` names the
commit that removed them, and its parent still has them). Nothing
regenerates the tables now: committed, they are the Rust tests' expected
values. They were made so:

- `src/width/sets.rs` and `tests/conformance/rgi_singles.json`: V8's
  Unicode sets;
- `replies.json`, `mouse.json`, `paste.json` and `move_to_cell.json`: what
  xterm 5.5 answers and sends, run as it is (xterm.js's headless build, and
  xterm's own sources with the browser parts ported);
- `keys.json`: every key of the ABC and Russian – PC layouts with every
  modifier, as WebKit reports it, through xterm's key path, beside what
  KeepDeck's xterm.js pane sent. That `today` column is the terminal
  feature's check (its key tests read it, this crate's do not). What macOS
  gives with Option, Ctrl or Cmd held was read from the layouts, not
  recorded.

- `snapshots/`: the diff-run's references. Every stream under
  `tests/conformance/streams` ran through xterm.js 5.5's headless build
  twice — `today` (the options KeepDeck's xterm.js pane had, Unicode 6) and
  `unicode11` (the same with the Unicode 11 addon) — and what a program
  shows at each quiet point went into
  `tests/conformance/snapshots/<stream>.<reference>.json`.

The Rust tests (`tests/replies.rs`, `tests/mouse.rs`, `tests/paste.rs`,
`tests/move_to_cell.rs`, `tests/keys.rs`) read the committed tables and
hold the crate to them byte for byte — but for the mouse table's DEFAULT
rows, which `tests/mouse.rs` reads as the program hearing nothing: no
report, and the wheel turn its row with no tracking has; and for the
Option+click rows with a `keepdeck` answer, where the alternate screen's
first row, moved up by a scroll, starts a line of its own (the table's
header says how the walk reads it).

### The diff-run

A stream is JSONL: a header `{cols, rows, scrollback, source}`, then steps
`{bytes: hex}`, `{resize: [cols, rows]}` and `{quiet: true}` (a point where
both sides are compared). The scrollback is 1000, as today's least, but in
one stream that fills 10 000. The committed streams are:

- scenarios (the SGR matrix, charsets, tabs, regions, the alternate
  screen, height and width changes, wide characters and clusters, a UTF-8
  sequence split after `E2 80`, modes, erases and edits, ED1 in the last column, start-up probes, Ink-like
  frames, OSC titles and colours), each written as text and control
  sequences in a script that turned them into streams;
- recordings of plain tools, made with macOS `script -q -r` and turned into
  a stream (a quiet point at every gap of 300 ms or more), each run as
  `sh -c 'export TERM=xterm-256color; stty cols 100 rows 30; …'` with keys
  from a pipe kept open past the program's exit:
  `ls -la -G` and `git --no-pager log --graph --decorate --color=always
  -n 150` on this repository (150 keeps the recording under 256 KiB),
  `vim -u NONE -N` editing a file and quitting, `less` on this README, a
  curses demo and a `printf` of Unicode samples. Nothing that lists
  processes, and no agent CLI, is recorded. The scenarios' script, the
  recordings' converter and the demo went with the generators
  (`conformance/record`, in git history);
- the first 50 streams of the fuzz grammar (`fuzz-NNNN`), written by
  `VT_CAMPAIGN_DIR=… VT_CAMPAIGN_STREAMS=50 cargo test -p keepdeck-vt
  --release --lib props::tests::write_campaign_streams -- --ignored`.

`src/diff_run` replays each stream into a `VtEmulator` with the pane's
options and palette, compares it with each reference at every quiet point
(skipping a point while a synchronized update is open) and classifies every
divergence; one with no class fails the test.

Every divergence falls in one class:

- `widths`: a cluster's width or grouping as Ink counts it where xterm
  counts by its Unicode version and joins only zero-width code points — a
  cell whose cluster the two sides measure apart, or that xterm splits
  where UAX #29 joins — and what that moved along the rest of its row and
  the rows it wraps into;
- `widths·displaced`: rows, history, cursor and cursor reports that a
  width earlier in the output moved, read by content: the logical lines,
  aligned from the last, still match pair by pair (cut to what a side whose
  first row continues a line still holds, and past as many empty lines as
  the drift), or a line written since lies within the drift of its own,
  where the drift is how far Ink's span and xterm's advance set apart the
  clusters that reached print (read by a parser beside the emulator's, as
  xterm joins and advances); a mark in a title or a DCS moves nothing;
- `reflow`: an alternate-screen cell xterm keeps past the width and shows
  again when the screen widens, or that a left shift (DCH, SL, DECDC)
  since brought into view; keepdeck-vt cuts alternate lines to the width;
- `lnm`: LNM is the pane's `convertEol` on both sides, so nothing is
  expected here and the count stays 0;
- `improvement:<name>`, where keepdeck-vt differs from xterm on purpose:
  `cluster-cap` (a cell holds 32 code points, xterm's grows without
  bound), `ed1-wrap-below-cursor` (xterm's ED1 in the last column clears
  the wrap of a ring line, not the row below, and throws on the last row
  with no history; a reflow that rewraps that line keeps the class),
  `wide-pair-hygiene` (xterm leaves half a wide pair — a head whose second
  column a narrow character overwrote with DECAWM off, a tail with no head
  — or blanks the tail of a pair keepdeck-vt holds whole),
  `utf8-split-after-80` (xterm loses a character whose UTF-8 sequence a
  chunk split after a held `0x80`), `sgr59-default-underline` (SGR 59
  reads back as white in xterm), `alt-keeps-no-history` (xterm's
  alternate buffer, made shorter while hidden, keeps lines above its
  screen and brings them back when it grows: only where its rows and its
  cursor stand that many rows lower), `su-to-history` (keepdeck-vt's
  history holds the lines an SU sent there, which xterm's SU drops: only
  the lines the replay saw an SU send since a point last matched fully,
  every other history line paired with xterm's from the last, xterm's
  older lines left over only where keepdeck-vt's history is at its limit)
  and `continuation-cut` (a row keepdeck-vt parted from the row above
  where xterm's still continues it, only while rows can part: since an
  IL, DL, SD or an RI on the screen's top row, or in a region short of
  the screen, until a point matches fully. Before a width change only the
  flag differs; after one, xterm's lines are keepdeck-vt's joined where
  blanks run to the end of a row at a width the screen had since, and
  what that join moved. The alternate screen's first row, which a scroll
  or DL moved up under no row of keepdeck-vt's, takes the class at any
  point where only xterm's flag sets it apart).

One difference has no class and no committed stream: DECRC goes back to
the place on the screen DECSC saved, as DEC defines them, where xterm goes
back to a line of its history and so lands higher after a scroll. Named
tests in `tests/emulator_smoke.rs` hold it; a campaign stream that scrolls
between the two shows it as unclassified.

### The campaigns

Two campaigns go further than `cargo test`, and run by hand:

- The fuzzing: the grammar's streams with every grid invariant checked
  after every step,
  `PROPTEST_CASES=200000 cargo test -p keepdeck-vt --release --lib
  props::tests::fuzz_keeps_the_grid_invariants -- --exact`, and each
  property the same way at 20 000 cases. A failure's seed stays in
  `proptest-regressions/`, and its fix has a test of its own.
- The diff-run over 2000 streams of the grammar: written by
  `write_campaign_streams` (above) with `VT_CAMPAIGN_STREAMS=2000`, run
  through xterm.js by the snapshots' generator, on a commit that still has
  it (see Conformance): `VT_CAMPAIGN_DIR=… pnpm vitest run -c
  vitest.vt.config.ts crates/keepdeck-vt/conformance/snapshots.test.ts`,
  then replayed by `VT_CAMPAIGN_DIR=… cargo test -p keepdeck-vt --release
  --lib diff_run::tests::campaign -- --ignored --nocapture`, which writes
  `report.json` beside them and fails on a divergence with no class. Two
  controls run the same streams with the code points above U+009F taken
  out, by a script on that commit, `python3 -I
  conformance/record/controls.py ascii|samewidth SRC DST`: all of them, or
  all but the CJK, Hangul and fullwidth ones both sides measure as two
  columns. With no width counted apart, the widths classes have nothing to
  excuse, and the controls check wide characters, wrapping, reflow and pair
  hygiene on their own.

The last run (December 2026) fuzzed 200 000 streams (6 minutes), each
property at 20 000 cases (the reflow property at 100 000), and compared
5415 points per reference:

| Divergences | `today` | `unicode11` |
|---|---|---|
| committed streams (284 points) | widths 403, displaced 85, reflow 8, ed1 4, utf8 4, sgr59 2, hygiene 1 | widths 387, displaced 68, reflow 8, ed1 4, utf8 4, hygiene 3, sgr59 2 |
| 2000 generated streams | widths 11 299, displaced 1701, alt history 77, cluster cap 55, reflow 23, utf8 7, **unclassified 19** (2 streams) | widths 11 532, displaced 2083, alt history 80, cluster cap 65, reflow 23, utf8 6, **unclassified 30** (3 streams) |
| the same, every code point above U+009F taken out | alt history 78, reflow 56 | alt history 78, reflow 56 |
| the same, CJK, Hangul and fullwidth kept | alt history 77, reflow 57, hygiene 9, displaced 2, widths 1 | alt history 77, reflow 57, hygiene 9, displaced 2, widths 1 |

The unclassified ones (`fuzz-1196` and `fuzz-1401` under both references,
`fuzz-0309` and `fuzz-1041` under `unicode11`) are lines a width moved
onto other rows that an erase or a scroll then took on one side only: the
controls of the same streams are clean, but no content left on the screen
shows the move, so no class takes them.

## Speed

`cargo bench -p keepdeck-vt --bench vt` measures it on a pane's kinds of
output: plain lines into a full history, coloured compiler output, an Ink
app's synchronized redraws, wide text and clusters, and the reflow of a
long history (`reflow_10k`: two reflows, 10 000 lines narrowed from 120
columns to 80 and widened back). CI runs it on every push; a slowdown
shows in the log. The last run: plain lines 135 MiB/s, compiler output 70.5
MiB/s, Ink redraws 75.6 MiB/s, wide text and clusters 27.6 MiB/s, 10 000
lines narrowed and widened back 0.42 ms. Each line that leaves the screen
is encoded into the line store once: that is what plain lines and compiler
output pay against the ring of rows the history was before (292 and 140
MiB/s on the same machine), and why a reflow no longer touches the history
(9.7 ms before).

`cargo bench -p keepdeck-vt --bench history`, run by hand and not in CI,
measures what packing the history saves and what it costs: a history of
agent-like output (the shape of the plan's prototype stream, re-typed) and
of a truecolor gradient (a colour a cell, the palettes' worst case), 10 000
and 200 000 lines at 120 columns. The last run (December 2026, this
machine), the bytes counted by the allocator:

| | agent, 10k | agent, 200k | gradient, 10k | gradient, 200k |
|---|---|---|---|---|
| history, unpacked → packed | 1.25 → 0.90 MiB | 24.3 → 16.6 MiB | 24.3 → 15.5 MiB | 475 → 297 MiB |
| bytes a line | 131 → 95 | 127 → 87 | 2550 → 1624 | 2493 → 1556 |
| 60-row window, p50 / p99: unpacked | 56 / 72 µs | 57 / 69 µs | 154 / 173 µs | 162 / 186 µs |
| packed, cold | 64 / 80 µs | 68 / 88 µs | 256 / 400 µs | 274 / 417 µs |
| packed, from the cache | 54 / 67 µs | 56 / 69 µs | 150 / 170 µs | 153 / 178 µs |
| a word through every line, unpacked / packed | 1.15 / 1.48 ms | 23.0 / 29.8 ms | 2.8 / 8.2 ms | 53 / 166 ms |
| the whole text, unpacked / packed | 0.49 / 0.80 ms | 10.3 / 17.1 ms | 2.4 / 7.9 ms | 48 / 159 ms |

Packing keeps 62–72% of the history. A window at a new place pays for
unpacking the one or two blocks it holds; once they are cached it costs
what an unpacked one does. A search or a copy of everything unpacks every
block once. In the gradient every cell has a style of its own, so a
block's palette outweighs its text: about 2.5 KB a line.

## What it does not know

Pixels, fonts, colours as a theme paints them, scrolling a view, selection, or
any process: drawing the screen and running the program are the terminal
feature's.

## Where it comes from

Forked from ClaudeWrapper's `term_core` (Apache License 2.0, by the same
author); its parser and screen are now ports of xterm.js 5.5.0 (MIT). `NOTICE`
names the origins and every change made in the fork.

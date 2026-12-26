# keepdeck-terminal

The terminal feature: what a pane shows and when — the Frame, its theme,
the keys, the page's layout of the views and each terminal's own machine,
as a pure domain — and its infrastructure: the feeder that reads each
terminal's output into its screen on a thread of its own and answers its
program through the ordered write, the packer of the histories, the GPU
painter and, on macOS, the display below the page and the window's scroll
events, read for the scroll gesture and let go on unchanged. The crate's
docs (`src/lib.rs`) describe each part.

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
  directory, a prompt's marks and [OSC 7501 program status](../../../docs/agents/program-status.md)
  — is handed out as `Out::Fact`, in order,
  as read; but a title only when it is new, and of the titles one piece
  of output sets only the last (`domain::reports`): a program may name
  its terminal on every line, and only the name it has now is worth
  telling.
- **The clipboard.** What the program writes for the clipboard (OSC 52)
  goes to the clipboard, a port of the domain (`Clipboard`), in its place
  among the facts: texts land in order and the feeder never waits for
  them. A program may write the clipboard, never read it, and a write of
  no UTF-8 text writes nothing (`domain::clipboard`).
- **A copy.** `Terminals::copy` puts the terminal's whole shown buffer on
  the clipboard — the history and the screen, or the alternate screen
  alone — after every output before it, as the domain's `Text` builds it,
  and answers `Copied::Text { lines, bytes }`, or `Copied::Nothing` for no
  text, a fallen screen or a terminal not open. The feeder only takes the
  lines as they stand (`VtEmulator::snapshot`); the history's packer reads
  them, a part a job, while output goes on (`domain::copies`). A part in a
  record on disk is read and verified there, past the history's own reads and
  cache, and the record's file outlives its lines until the copy has read it;
  a record that cannot be read refuses the copy. A copy of a selection whose
  word or line is still read waits for it; one that cannot be read leaves the
  cells the selection shows, and a selection dropped meanwhile copies nothing.
  The copy of the whole buffer waits for none. A terminal
  makes one copy at a time, and a newer one ends it. Every text for the
  clipboard, a program's too, has the turn it was asked at, and a late one
  never replaces a later one's (`Turns`, `Written`). The turn is given with
  the copy or the piece of output put into its terminal's inbox, both under
  the terminals' one lock, so a terminal that lags behind changes no order;
  the texts one piece writes share its turn and land in order, and a write
  split between pieces has the turn of the one that ends it. A rectangle is
  read the same way, at its view's width: the part its lower corner is in goes
  first as well, as either corner may set its columns.
- **Input.** «Paste and send» is one command of the domain,
  `Input::Paste { text, submit, by }`: the paste is one write — line breaks as
  CR, bracketed only when the program set `?2004` by the time the feeder
  reaches it, nothing for an empty text — and Enter, when `submit`, a
  write of its own after it. Input comes through the terminal's inbox, so
  an answer and the input around it reach the program in the order they
  arose. A fallen screen takes no input.
- **Size.** After the resize-end wait the terminal's machine gives the size
  to the screen and the PTY together: the screen is resized, then the PTY.
  While the size is frozen (`Event::Freeze { by, on }`) — by the person's
  gesture over the deck's layout (`Gesture`, as the layout holds it), or
  by a window that is not settled (`Window`) — a new size is only
  remembered: no wait runs, and neither the screen nor the PTY takes it.
  Once the last reason is lifted, the size remembered waits for quiet and
  is taken once; the size the terminal already has changes nothing. A
  terminal whose program ended is frozen too, and, lifted, its screen
  takes the size at once: there is no PTY to tell.

At most 256 KiB of a terminal's output (`OUTPUT_IN_FLIGHT`) is handed to
its feeder and not read yet. `Terminals::output` waits past that, so a
flood fills the PTY side's queue — where the PTY feature decides, by the
session's mode, whether the program waits — and not the feeder's inbox. A
terminal is released two ways: by the lifecycle's command
(`Terminals::release`, which answers whether a terminal was open), or —
all of them at once — by the end of the page life they were opened in
(`Terminals::page_gone`); an exit frees nothing. A release lets an output
waiting there go, its bytes dropped. The released terminal's feeder still
reads what came before the release, draws it and hands out its facts, then
lets go of every view that shows it — its last word, after which nothing
of it comes.

## Where its Frames are shown

The display is a port of the domain too, `TerminalDisplay`: a new page
life (`connect`), the page's layout of one epoch (`place`), a view's latest
Frame (`show`), a view gone with its terminal (`release`), a view the page
let go (`forget`). Any thread may call it, and the
calls take effect in the order they were made. On macOS `Display::port()`
implements it: a Frame shown goes to the render thread at once and is
drawn on the display's next tick if it differs from the one the view
shows. A gliding Frame holds every row its glide passes over and is never
drawn whole: each tick draws its cut at the tick's time — the time the
refresh shows — and the ticks go on until the glide stops, so a glide
costs the terminal one Frame, not one a refresh. The main thread is woken
for a Frame only when it has work there —
a view's first Frame, which its panes are made from, or a new background.
A layout, a new page life and a view gone with its terminal wait for the
stage's next pass, in order, before Core Animation's commit; a view the
page let go leaves the stage nothing — its Frame forgotten, its panes go
as the layouts that list it go.

The page's layout says which view shows which terminal (`ViewTerminal`,
in the domain's layout), and what its cells are counted from: a tile's
view by its hole's form (`ViewTerminal.form`) at the stage's area the
layout carries (`Layout.stage`) — the form and the area its tile's first
size was counted from, by the same rule (`cells_in`, in the terminal's
api), so a terminal started at that size hears no other once its tile is
laid — and any other view by its hole's box (`cells_of`). The layout says
too whether the person's gesture holds every terminal's size
(`Layout.held`). `Routes` keep which terminal each view shows: the one it
is listed with first, still while it is hidden — and, for each listed
view, what its cells are counted from (`Measure`). A hole that leaves the page — let go, not merely hidden — is
said in the next layout (`Layout.gone`), and its view is gone for the rest
of the page life: in that layout's step the routes forget its route and
the display its Frame — its panes go in the commit that places that
layout, as a hidden view's do, so its hole never shows empty while the
page still shows it — every terminal's views
machine forgets its row — its place, selection, search, glide, the focus
and the caret, the program hearing the focus lost if it heard it — its
screen keeps none of its rows from packing, though no frame closes, and no
later layout routes it again. The routes keep the views gone as runs of
ids, so a hole remounted on every switch costs nothing per switch. Which
Frame each view is shown, and when, is the views machine's
(`domain::views`), one per terminal:

- A view counts its own cells, by what they are counted from, with the
  display's cell, its scale and the scrollbar's track (`CellFacts`). A
  view whose hole holds no whole cell is not shown: one that loses its
  whole cell is let go on the display, and drawn anew once it holds one
  again. A terminal is drawn only in the views that show it — one no view
  shows hands out no Frame — at the size of the first one shown, each
  view at its own height.
- A view follows the newest output, or is pinned to a row of the history.
  Output never moves a pinned view; the person's keys and paste bring
  every view back to the bottom, the deck's text moves none. Where a view
  stands is settled in the step that draws it: a row evicted gives way to
  the oldest one held, and a row ED3 or RIS wiped to the bottom — unless
  the program printed it again.
- A wheel turn goes to the program or scrolls the view, as the screen
  says; after a gesture a pinned view glides on, its glide in its Frame.
- A view takes the person's input to the program, or not, as the layout
  lists it (`ViewTerminal.input`; a row written without it takes input).
  A view without input — a built-in plugin's log, read-only until its
  owner arms it — still selects, copies, finds, scrolls and opens links;
  what the person does in it reaches the program as follows:

  | The person does, in a view without input | The core does |
  |---|---|
  | a press or a drag, the program tracking the mouse too | selects, as with tracking off: no report, the pointer shaped as untracked |
  | Option+click | walks no cursor |
  | the wheel | never goes to the program: on the main screen it scrolls the view, on the alternate one nothing |
  | the focus | the view draws focused; the program hears only the focus of a view with input, told anew when the focused view's input changes |
  | an input method's composition | ignored |
  | a key, typed text, a paste of the pasteboard | not written (`views::writes`, asked by the feeder); Shift+PageUp and Shift+PageDown still page the view |

Each terminal's feeder runs its views next to its own machine, and draws a
view only when the views ask: its place seated against the history, its
Frame built at its height and shown on the display while the view shows
that terminal. `Terminals` take the page's layout (`layout`), the end of
a page life (`page_gone`), the display's cell (`metrics`) and the display
itself (`attach`); before a display is attached a Frame goes nowhere. The
window's scroll gesture runs on a thread of its own: it takes the scroll
source's events (`scroll`) and the page's claim of a gesture for a view
(`claim`), and what it asks of a view — a scroll, a glide, a halt — goes
to the terminal the view is routed to.

## A view's search

Each view keeps a search of its own (`domain::search`, held by the views):
a regular expression or a literal, matched one logical line at a time over
the screen and the whole history in one numbering, packed blocks read
through the history's cache. `Terminals::search` takes what the page asks
of a view's search — a Find, a step older or newer, the end — in the
order it comes with the input; a Find that offers the selection is given
its text by the feeder first, when it lies within one line and takes 4096
bytes at most, once its word or line is read; a rectangle within one line,
when the text a copy of it takes is one line, the rows with none at its end
left out. Its own query stays otherwise, and a newer Find or the search's end
drops it meanwhile. Then, on the feeder's thread:

- **A Find** reads the screen's lines at once, and the history from the
  screen's top toward the oldest line 4096 lines at a time — less, once a
  chunk has read 512 KiB of text, each match it tried counted as 16 bytes
  of it, so long lines and a query that matches nothing cost a chunk no
  more: each chunk's hits come back through the feeder's inbox, behind the
  output and input waiting there, so a keystroke or a piece of output
  waits for one chunk at most. A newer Find is a new attempt, and an older
  one's late chunk changes nothing. No chunk is read while the program
  holds an update open: the next change of the screen goes on with the
  reading.
- **Each change of the screen** reads the screen's lines again first — the
  ones output pushed into the history since too — so the change draws its
  own hits; the lines evicted — by output, or by a lower history limit,
  which shows the screen at once — take their hits with them, and ED3 or
  RIS reads the history again without dropping what is shown meanwhile.
- **Its hits are drawn natively**, on the Frame's rows alone: the found
  text and the hit it stands on in the theme's colours, under the
  selection, the link under the pointer over them all; a focused block
  cursor's cells show no found tint. A step older or newer moves to the
  next hit round both ends and shows it, five rows inside the view, and
  the view stays there, output or not, until the person moves it.
- **The page is told** what a search finds — its count, the hit it stands
  on, whether it is still reading, whether it lacks lines that could not be
  read, a query refused with that query — as `Out::Found`, when that
  changes; a switch of the screens ends the search, and its end, naming the
  Find it ended, is told whether that Find was answered or not.

## The terminals in the app

The app (`src-tauri/src/terminal_core`) builds the window's terminals at
the page's first claim, in the page's theme, each screen keeping
`HISTORY_ROWS` (100 000) rows of history, and links them to the rest. The
newest five screen heights of displayed history stay in memory, including
the whole block that crosses the boundary. Older lines can move to the
run's history directory and are read back on demand. Manual cleanup keeps
at least the latest 5 000 displayed history rows, including those on disk.

- **A Pane session's output** is read into its terminal: the app's
  terminals are the PTY feature's screens. The terminal writes its program
  through the PTY feature's door as the session's one writer, by an
  ordered write — so nothing else writes between an answer and the input
  around it.
- **The page's doors**: `term_claim` — a page life's theme and the window's
  one facts channel, answered with the epoch marker's format; a claim after
  the first is a new page life, and every terminal of the one before is
  freed (`page_gone`), as it is when the page goes; `term_layout` — which
  terminal each shown view shows, with a tile's hole's form, the stage's
  area and whether a gesture holds the sizes, for the views to count what
  each terminal takes and draws, and the views the page let go since its
  layout before; `term_input` — «paste and send»;
  `term_copy` — the terminal's whole shown buffer copied from the core
  straight to the clipboard, answered with its lines and bytes once it is
  (`Copied`); `term_select` — a view's selection the page asks for: all of
  it; `term_search` — a view's search: a Find, a step to an older or a
  newer hit, its end, what it finds told on the facts channel;
  `term_link` — the link a click at a point of a view opens, if any;
  `term_wheel` — the window's scroll gesture claimed for a view, at the
  pointer's point; `term_history_limit` — the rows of history every
  terminal keeps, from then on and in each one opened after (the page sets
  it once it has claimed the terminals), the lines past it dropped at
  once; `term_history_usage` — what the history on the disk takes, at once:
  its directory being prepared, unavailable, or ready with the files of
  every session generation (those of terminals gone and not yet removed
  too) and their sum; `pty_release` — the terminal and its history freed, answered
  `Freed` or `Nothing`. A release and the end of the page life the
  terminal was opened in are the two ways a history goes: a program's exit
  frees nothing. A door that names a view the page let go reaches no
  terminal — checked and sent under the routes' lock, so nothing asked
  before the layout that let it go comes after it: `term_input` (any input
  the person gives through a hole), `term_select` and `term_search` answer
  `ViewGone`, `term_copy` of its selection `Nothing` and `term_link` none,
  at once, and `term_wheel` claims nothing. Input that names no view — the
  deck's text and paste, a drop — and a view no layout listed yet go as
  ever.
- **The clipboard** is written through the app's clipboard plugin, by one
  thread, in order; an app built without the plugin — the host harness —
  writes nothing.
- **Facts for the page** go out on the facts channel: of a terminal, its
  title, each program status record, its fall, its release's last word, its
  launch, the input written to it and whether its history lost lines for want
  of memory or disk room (`HistoryLost`; not those past its limit or wiped);
  of a view, where its caret stands, whether it selects
  anything, what the pointer over it shows, what its search finds
  (`Found`: its count, the hit it stands on, whether it still reads or
  lacks lines, a query refused with that query, the end of the Find it names),
  and whether the frame it is to show is late (`Late`) or could not be read,
  the last one left on screen (`Unreadable`), which name its session too —
  told only while the view shows that terminal, so none once the page let
  it go; of the window's display, its cell, its scale, whether the page shows it
  through, and how the system shows scrollbars. A terminal's directory,
  its prompts' marks and its icon name have no reader yet.

What crosses to the page — the theme, the layout, the input, a selection
asked, a search, a link, the marker's format, the facts, a release's
answer, a copy's answer — is typed for it by ts-rs, in
`src/ipc/generated/terminal`, written by `cargo test`.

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

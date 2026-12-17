//! The fuzzing (`process` + `resize` with the grid invariants after every
//! step), the properties, and the writer of the diff-run's generated
//! streams. Run long in release: `PROPTEST_CASES=200000 cargo test -p
//! keepdeck-vt --release props::tests::fuzz`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::strategy::ValueTree;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use unicode_segmentation::UnicodeSegmentation;

use super::run::{feed, Run};
use super::streams::{self, Grammar, Step, FUZZ};
use crate::charset::Charset;
use crate::parser::Params;
use crate::pen::Pen;
use crate::screen::{Print, Screen};
use crate::{
    encode_paste, width, Cell, Changes, Colors, CursorState, Fact, LineNo, Modes, RowId, Setup,
    VtEmulator,
};

/// The grammar without payloads past the limit, for properties that feed a
/// byte at a time.
const SHORT: Grammar = Grammar {
    max_param: u64::MAX,
    over_limit: false,
};

fn setup_of(cols: usize, rows: usize, scrollback: usize) -> Setup {
    Setup {
        cols,
        rows,
        scrollback,
        palette: streams::palette(7),
        new_line_mode: false,
        cursor_blink: true,
    }
}

fn fed(setup: Setup, bytes: &[u8]) -> Result<VtEmulator, TestCaseError> {
    let mut em = VtEmulator::new(setup);
    feed(&mut em, bytes).map_err(TestCaseError::fail)?;
    Ok(em)
}

/// Each held row of the shown buffer: its id, its cells and whether it
/// continues the row above.
type Lines = Vec<(RowId, Vec<Cell>, bool)>;

fn held_lines(em: &VtEmulator) -> Lines {
    let view = em.view();
    view.rows(0..view.held())
        .map(|shown| (shown.id, shown.row.cells().to_vec(), shown.row.wrapped()))
        .collect()
}

/// Everything a caller sees of an emulator, its queues taken.
#[derive(Debug, PartialEq)]
struct Seen {
    lines: Lines,
    first: u64,
    cursor: CursorState,
    modes: Modes,
    colors: Colors,
    responses: Vec<u8>,
    facts: Vec<Fact>,
    changes: Changes,
}

fn seen(em: &mut VtEmulator) -> Seen {
    let view = em.view();
    let (first, cursor, colors) = (view.first().0, view.cursor(), view.colors().clone());
    Seen {
        lines: held_lines(em),
        first,
        cursor,
        modes: em.modes(),
        colors,
        responses: em.take_responses(),
        facts: em.take_facts(),
        changes: em.take_changes(),
    }
}

/// Where two sightings first differ, or `None`.
fn difference(a: &Seen, b: &Seen) -> Option<String> {
    if a.lines.len() != b.lines.len() {
        return Some(format!(
            "{} and {} held lines",
            a.lines.len(),
            b.lines.len()
        ));
    }
    if let Some(at) = (0..a.lines.len()).find(|&at| a.lines[at] != b.lines[at]) {
        return Some(format!(
            "held row {at}: {:?} {:?} and {:?} {:?}",
            a.lines[at].0,
            text(&a.lines[at].1),
            b.lines[at].0,
            text(&b.lines[at].1)
        ));
    }
    let parts = [
        (a.first != b.first, "first"),
        (a.cursor != b.cursor, "cursor"),
        (a.modes != b.modes, "modes"),
        (a.colors != b.colors, "colours"),
        (a.responses != b.responses, "replies"),
        (a.facts != b.facts, "facts"),
        (a.changes != b.changes, "changes"),
    ];
    let differ = parts.iter().find(|(differ, _)| *differ)?;
    Some(format!("{}: {a:?} and {b:?}", differ.1))
}

fn text(cells: &[Cell]) -> String {
    cells.iter().flat_map(Cell::cluster).collect()
}

proptest! {
    /// Any steps leave every grid invariant whole: no panic, no broken
    /// row, cursor, region, pair or count.
    #[test]
    fn fuzz_keeps_the_grid_invariants(setup in streams::setup(), steps in streams::steps(24)) {
        let mut run = Run::new(setup);
        for (at, step) in steps.iter().enumerate() {
            if let Err(broken) = run.step(step) {
                return Err(TestCaseError::fail(format!("step {at}: {broken}")));
            }
        }
    }

    /// A stream split anywhere — inside UTF-8, after `E2 80`, inside an
    /// escape sequence or an OSC — reads as it reads whole.
    #[test]
    fn chunking_changes_nothing(
        setup in streams::setup(),
        pieces in vec(streams::piece(FUZZ), 1..16),
        cuts in vec(any::<Index>(), 0..12),
    ) {
        let stream = pieces.concat();
        let mut whole = fed(setup, &stream)?;
        let mut cut: Vec<usize> = cuts.iter().map(|cut| cut.index(stream.len() + 1)).collect();
        cut.sort_unstable();
        let mut split = VtEmulator::new(setup);
        let mut from = 0;
        for to in cut.into_iter().chain([stream.len()]) {
            feed(&mut split, &stream[from..to]).map_err(TestCaseError::fail)?;
            from = to;
        }
        let (a, b) = (seen(&mut whole), seen(&mut split));
        if let Some(differ) = difference(&a, &b) {
            return Err(TestCaseError::fail(differ));
        }
    }

    /// A run printed by the ASCII fast path is printed as by one code
    /// point at a time, from any screen state.
    #[test]
    fn print_ascii_equals_print_by_char(
        size in (2..=12usize, 1..=4usize, 0..=3usize),
        printed in vec(0..PIECES.len(), 0..20),
        setup_wraps in any::<bool>(),
        moved in proptest::option::of((any::<Index>(), any::<Index>())),
        coloured in any::<bool>(),
        wraps in any::<bool>(),
        inserts in any::<bool>(),
        charset in 0..CHARSETS.len(),
        run in vec(0x20u8..0x7F, 0..30),
    ) {
        let pen = if coloured { coloured_pen() } else { Pen::default() };
        let state = || chosen_screen(size, &printed, setup_wraps, moved, &pen);
        let (mut by_run, mut run_join) = state();
        let (mut by_char, mut char_join) = state();
        let print = Print { pen: &pen, wraparound: wraps, insert: inserts };
        let charset = CHARSETS[charset];
        by_run.begin_print(&pen);
        by_run.print_ascii(&run, charset, &print, &mut run_join);
        by_char.begin_print(&pen);
        for &byte in &run {
            by_char.print(charset.map(char::from(byte)), &print, &mut char_join);
        }
        let cols = by_run.cols();
        prop_assert_eq!(by_run.held_at(cols), by_char.held_at(cols));
        for at in 0..by_run.held_at(cols) {
            prop_assert_eq!(by_run.held_row_at(at, cols), by_char.held_row_at(at, cols), "held row {}", at);
        }
        prop_assert_eq!((by_run.x, by_run.y, run_join), (by_char.x, by_char.y, char_join));
        prop_assert_eq!(by_run.first_line(), by_char.first_line());
    }

    /// After each step every held line whose cells or `wrapped` changed,
    /// or that is new, is among the changed lines, or every line is.
    #[test]
    fn changed_lines_are_complete(
        setup in streams::setup(),
        steps in vec(prop_oneof![4 => streams::bytes(FUZZ).prop_map(Step::Bytes), 1 => streams::resize()], 1..12),
    ) {
        let mut run = Run::new(setup);
        run.em.take_changes();
        let by_id = |lines: Lines| -> BTreeMap<RowId, (Vec<Cell>, bool)> {
            lines.into_iter().map(|(id, cells, wrapped)| (id, (cells, wrapped))).collect()
        };
        let mut before = by_id(held_lines(&run.em));
        for (at, step) in steps.iter().enumerate() {
            run.step(step).map_err(TestCaseError::fail)?;
            let changes = run.em.take_changes();
            let after = held_lines(&run.em);
            if !changes.all {
                let changed: BTreeSet<u64> = changes.lines.iter().map(|line| line.0).collect();
                for (id, cells, wrapped) in &after {
                    let kept = before.get(id).is_some_and(|old| old.0 == *cells && old.1 == *wrapped);
                    prop_assert!(
                        kept || changed.contains(&id.line.0),
                        "step {}: row {:?} ({:?}) changed unmarked", at, id, text(cells)
                    );
                }
            }
            before = by_id(after);
        }
    }

    /// Clusters as Ink counts them. A sequence printed into a screen
    /// wide enough not to wrap reads back as the whole text segments: each
    /// cluster (its leading default-ignorables gone, cut to 32 code points)
    /// in a head cell, then its spacer and padding up to
    /// `max(1, ink_width)` columns. A CR and a CUF back, an SGR or an OSC
    /// between two code points segment the two sides apart.
    #[test]
    fn clusters_are_placed_as_ink_counts_them(
        items in vec(prop_oneof![
            12 => streams::code_point().prop_filter("printed", |&c| printed_alone(c)).prop_map(Item::Char),
            1 => Just(Item::Back),
            1 => Just(Item::Sgr),
            1 => Just(Item::Osc),
        ], 1..40),
    ) {
        let cols = 2 * items.len() + 4;
        let (bytes, expected, end) = clusters_model(&items);
        let em = fed(setup_of(cols, 1, 0), &bytes)?;
        let row = em.view().row(0).cells().to_vec();
        let got: Vec<Shape> = row.iter().map(shape).collect();
        prop_assert_eq!(got, expected);
        prop_assert_eq!(em.view().cursor().col, end);
    }

    /// A bracketed paste is the unbracketed one between `ESC [ 200 ~`
    /// and `ESC [ 201 ~`, with no line feed.
    #[test]
    fn bracketed_paste_wraps_the_plain_one(
        text in vec(prop_oneof![4 => any::<char>(), 1 => Just('\n'), 1 => Just('\r'), 1 => Just('\x1b')], 0..40)
            .prop_map(|chars| chars.into_iter().collect::<String>()),
    ) {
        let bracketed = encode_paste(&text, true);
        let plain = encode_paste(&text, false);
        prop_assert!(bracketed.starts_with(b"\x1b[200~"));
        prop_assert!(bracketed.ends_with(b"\x1b[201~"));
        prop_assert_eq!(&bracketed[6..bracketed.len() - 6], plain.as_slice());
        prop_assert!(!plain.contains(&b'\n'));
    }

    /// On the main buffer with the cursor on the last row, shrinking by
    /// `k` rows and growing back restores the screen and the cursor — when
    /// the lines the `k` rows belong to fit the history limit whole, as the
    /// history keeps whole lines.
    #[test]
    fn height_round_trip_restores_the_screen(
        size in (2..=40usize, 2..=20usize, 1..=64usize),
        pieces in vec(streams::piece(SHORT), 0..12),
        column in any::<Index>(),
        k in any::<Index>(),
    ) {
        let (cols, rows, limit) = size;
        let mut em = fed(setup_of(cols, rows, limit), &pieces.concat())?;
        let suffix = format!("\x1b[?1049l\x1b[?47l\x1b[r\x1b[999B\x1b[{}G", column.index(cols) + 1);
        feed(&mut em, suffix.as_bytes()).map_err(TestCaseError::fail)?;
        prop_assume!(!em.modes().alt_screen && em.view().cursor().row == rows - 1);
        let k = 1 + k.index((rows - 1).min(limit));
        let view = em.view();
        let leaving: BTreeSet<LineNo> = view
            .rows(view.visible_start()..view.visible_start() + k)
            .map(|row| row.id.line)
            .collect();
        let above = view
            .rows(0..view.visible_start())
            .filter(|row| leaving.contains(&row.id.line))
            .count();
        prop_assume!(above + k <= limit);
        let screen = |em: &VtEmulator| -> Vec<(Vec<Cell>, bool)> {
            let lines = held_lines(em);
            lines[lines.len() - rows..]
                .iter()
                .map(|(_, cells, wrapped)| (cells.clone(), *wrapped))
                .collect()
        };
        let before = (screen(&em), em.view().cursor());
        em.resize(cols, rows - k);
        em.resize(cols, rows);
        let after = (screen(&em), em.view().cursor());
        prop_assert_eq!(&after.0, &before.0);
        prop_assert_eq!(
            (after.1.row, after.1.col),
            (before.1.row, before.1.col.min(cols - 1))
        );
    }

    /// Whatever runs on the alternate screen between `?1049h` and
    /// `?1049l` leaves the main buffer's lines, numbers and history as they
    /// were.
    #[test]
    fn the_alt_screen_leaves_main_alone(
        setup in streams::setup(),
        before in vec(streams::piece(SHORT), 0..8),
        inside in vec(streams::piece(SHORT), 0..12),
    ) {
        // The main buffer shown, whatever `before` left.
        let before = [before.concat(), b"\x1b[?47l".to_vec()].concat();
        let inside = inside.concat();
        // `inside` up to the byte that leaves the alternate screen (a reset,
        // a leave): what comes after is not this property's case.
        let mut probe = fed(setup, &before)?;
        feed(&mut probe, b"\x1b[?1049h").map_err(TestCaseError::fail)?;
        let stays = inside
            .iter()
            .take_while(|&&byte| feed(&mut probe, &[byte]).is_ok() && probe.modes().alt_screen)
            .count();
        let mut em = fed(setup, &before)?;
        prop_assert!(!em.modes().alt_screen);
        let main = (held_lines(&em), em.view().first());
        feed(&mut em, b"\x1b[?1049h").map_err(TestCaseError::fail)?;
        feed(&mut em, &inside[..stays]).map_err(TestCaseError::fail)?;
        prop_assert!(em.modes().alt_screen);
        feed(&mut em, b"\x1b[?1049l").map_err(TestCaseError::fail)?;
        prop_assert!(!em.modes().alt_screen);
        prop_assert_eq!(em.view().first(), main.1);
        prop_assert!(held_lines(&em) == main.0, "the main buffer changed");
    }

    /// `process` stops exactly where a synchronized update opens or an
    /// open one closes, and reads everything else: the stops of a whole
    /// read are those found a byte at a time, and every change of the
    /// mode is among them.
    #[test]
    fn process_stops_only_where_an_update_opens_or_closes(
        setup in streams::setup(),
        pieces in vec(prop_oneof![
            6 => streams::piece(SHORT),
            2 => Just(b"\x1b[?2026h".to_vec()),
            2 => Just(b"\x1b[?2026l".to_vec()),
            1 => Just(b"\x1b[!p".to_vec()),
            1 => Just(b"\x1bc".to_vec()),
        ], 1..16),
    ) {
        let stream = pieces.concat();
        // Where the read stops, and where the mode changes, a byte at a
        // time.
        let mut by_byte = VtEmulator::new(setup);
        let (mut stops_by_byte, mut changes) = (Vec::new(), Vec::new());
        for (at, &byte) in stream.iter().enumerate() {
            let open = by_byte.modes().synchronized_output;
            match by_byte.process(&[byte]) {
                Some(1) => stops_by_byte.push(at + 1),
                None => {}
                other => prop_assert!(false, "a byte read as {:?}", other),
            }
            if open != by_byte.modes().synchronized_output {
                changes.push(at + 1);
            }
        }
        // Where `process` stops when given the whole stream.
        let mut whole = VtEmulator::new(setup);
        let mut stops = Vec::new();
        let mut from = 0;
        while from < stream.len() {
            match whole.process(&stream[from..]) {
                Some(taken) => {
                    prop_assert!(taken >= 1 && taken <= stream.len() - from);
                    from += taken;
                    stops.push(from);
                }
                None => from = stream.len(),
            }
        }
        prop_assert!(
            changes.iter().all(|at| stops_by_byte.contains(at)),
            "every change of the mode stops the read: {:?} among {:?}",
            changes,
            stops_by_byte
        );
        prop_assert_eq!(stops, stops_by_byte);
    }

    /// A width change keeps the content of every logical line wholly
    /// above the cursor's, in order, but for the lines the history limit
    /// drops from the top.
    #[test]
    fn reflow_keeps_the_lines_above_the_cursor(
        size in (2..=40usize, 1..=10usize, 0..=64usize),
        lines in vec(vec(prop_oneof![
            8 => (0..TOKENS.len()).prop_map(|at| TOKENS[at].as_bytes().to_vec()),
            1 => streams::piece(SHORT),
        ], 0..20), 0..30),
        narrows: bool,
        width in 2..=250usize,
    ) {
        let (cols, rows, limit) = size;
        // Half the widths narrow (2..=cols), half widen (cols..=250).
        let width = if narrows {
            2 + width % (cols - 1)
        } else {
            cols + width % (251 - cols)
        };
        let stream: Vec<u8> = lines.iter().flat_map(|line| [line.concat(), b"\r\n".to_vec()].concat()).collect();
        reflow_keeps_lines(setup_of(cols, rows, limit), &stream, width)?;
    }
}

/// The reflow property's check: `stream` fed to a screen of `setup`, a
/// resize to `width` columns keeps the content of every logical line wholly
/// above the cursor's, in order, but for the lines the history limit drops
/// from the top.
fn reflow_keeps_lines(setup: Setup, stream: &[u8], width: usize) -> Result<(), TestCaseError> {
    // The main buffer shown, whatever the lines left.
    let stream = [stream, b"\x1b[?47l".as_slice()].concat();
    let mut em = fed(setup, &stream)?;
    prop_assert!(!em.modes().alt_screen);
    // The batch is read: history an ED3 or RIS set aside is settled.
    em.close_frame();
    let (cols, rows) = (em.view().cols(), em.view().visible_rows());
    // A growing resize takes the newest stored lines back into the ring,
    // where a continuing one joins the line above. A narrowing resize
    // leaves closed history in the store and takes back only the chain
    // continuing the ring's first row. A request for the current size does
    // nothing (`VtEmulator::resize`): no line comes back.
    let pulled = if width == cols {
        usize::MAX
    } else {
        pull_start(&em, rows, width < cols)
    };
    let before = logical_lines(&em, true, pulled);
    let first = em.view().first();
    em.resize(width, rows);
    // xterm moves the cursor up for every row a widening removes, below
    // it too: the lines after the reflow are read whole.
    let after = logical_lines(&em, false, usize::MAX);
    // Only rows the history limit drops lose lines, or the top line's
    // start: each line takes a row at least, so no more lines than
    // rows evicted. A cut start may fall inside a cluster's padding,
    // which is left empty with its head gone.
    // A line the limit cut leaves its rest first, continuing.
    let evicted =
        (em.view().first().0 - first.0) as usize + usize::from(em.view().row(0).wrapped());
    let cut_start = after[0]
        .iter()
        .position(|cell| cell.has_content() || cell.is_spacer())
        .unwrap_or(after[0].len());
    let kept = (0..=before.len().min(evicted)).any(|dropped| {
        let old = &before[dropped..];
        let top = |line: &Vec<Cell>| {
            if evicted > 0 {
                line.ends_with(&after[0][cut_start..])
            } else {
                *line == after[0]
            }
        };
        old.is_empty()
            || (after.len() >= old.len() && top(&old[0]) && old[1..] == after[1..old.len()])
    });
    prop_assert!(
        kept,
        "the lines above the cursor {:?} became {:?}",
        before.iter().map(|line| text(line)).collect::<Vec<_>>(),
        after.iter().map(|line| text(line)).collect::<Vec<_>>()
    );
    Ok(())
}

/// The pieces the reflow property's lines are made of: words, spaces, wide
/// characters and clusters, colours.
const TOKENS: &[&str] = &[
    "ab",
    "xyz",
    "q",
    " ",
    "   ",
    "漢",
    "字字",
    "\u{2764}\u{FE0F}",
    "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
    "\u{1F44D}\u{1F3FD}",
    "e\u{301}",
    "\u{915}\u{94B}\u{903}",
    "\x1b[31m",
    "\x1b[44m",
    "\x1b[0m",
];

/// The shown buffer's logical lines, each its rows' cells joined: without
/// the empty cells a wide cluster left when it wrapped (one for two columns,
/// up to its span less one for a wider one), as `compared`, and without
/// trailing empty cells. With `above_cursor`, only the lines wholly above
/// the cursor's. A line is a held line: one that continues another (its
/// start cut, or a piece of a longer one) is laid out apart from it — but
/// past held row `pulled`, where a resize takes the lines back into the
/// screen's ring, it joins the line above as xterm's reflow joins a wrapped
/// row.
fn logical_lines(em: &VtEmulator, above_cursor: bool, pulled: usize) -> Vec<Vec<Cell>> {
    let view = em.view();
    let ids: Vec<RowId> = view.rows(0..view.held()).map(|row| row.id).collect();
    let joins = |index: usize| {
        index > 0
            && (ids[index - 1].line == ids[index].line
                || (index > pulled && view.row(index).wrapped()))
    };
    let mut start = view.held();
    if above_cursor {
        start = view.visible_start() + view.cursor().row;
        while joins(start) {
            start -= 1;
        }
    }
    let mut lines: Vec<Vec<Cell>> = Vec::new();
    for index in 0..start {
        let row = view.row(index);
        if !joins(index) {
            lines.push(Vec::new());
        }
        let mut cells = row.cells();
        // A wide cluster that wrapped left up to its span less one empty
        // cells at the end of the row before it, past the padding of the
        // row's own last cluster.
        let next = (index + 1 < start && joins(index + 1)).then(|| view.row(index + 1));
        let gap = next
            .filter(|next| next.wrapped() && next.cells()[0].is_wide())
            .map_or(0, |next| written_span(&next.cells()[0]) - 1);
        let mut covered = 0;
        for (at, cell) in cells.iter().enumerate() {
            if cell.has_content() {
                covered = at
                    + if cell.is_wide() {
                        written_span(cell)
                    } else {
                        1
                    };
            }
        }
        let left = gap.min(cells.len().saturating_sub(covered));
        cells = &cells[..cells.len() - left];
        if let Some(line) = lines.last_mut() {
            line.extend_from_slice(cells);
        }
    }
    for line in &mut lines {
        *line = compared(line);
        while line
            .last()
            .is_some_and(|cell| !cell.has_content() && !cell.is_spacer())
        {
            line.pop();
        }
    }
    lines
}

/// The held row a resize to `rows` rows starts taking lines back into the
/// screen's ring from (`pull_back`). A growing resize takes the first row
/// of the newest `min(lines, rows)` lines the history stores, or the
/// ring's first row when it stores none. A narrowing resize takes only the
/// chain continuing into the ring's first row: the first row of the oldest
/// pulled line, or the ring's first row when it does not continue one. The
/// ring starts at the screen's first row's line: its rows above the screen
/// are the open line's, which the history does not store yet.
fn pull_start(em: &VtEmulator, rows: usize, narrow: bool) -> usize {
    let view = em.view();
    let ids: Vec<RowId> = view.rows(0..view.held()).map(|row| row.id).collect();
    let open = ids[view.visible_start()].line;
    let ring = ids
        .iter()
        .position(|id| id.line == open)
        .expect("the screen's first row is held");
    let starts: Vec<usize> = (0..ring)
        .filter(|&at| at == 0 || ids[at - 1].line != ids[at].line)
        .collect();
    if narrow {
        if starts.is_empty() || !view.row(ring).wrapped() {
            return ring;
        }
        let limit = starts.len().min(rows);
        let mut first = starts.len() - 1;
        let mut pulled = 1;
        while pulled < limit && first > 0 && view.row(starts[first]).wrapped() {
            first -= 1;
            pulled += 1;
        }
        return starts[first];
    }
    match starts.len().min(rows) {
        0 => ring,
        pulled => starts[starts.len() - pulled],
    }
}

/// The columns a wide head's cluster took where it was written: Ink's span
/// whatever the row's width now, as the padding it was written with stays in
/// the row through a narrowing that cuts the cluster to fewer columns.
fn written_span(head: &Cell) -> usize {
    head.span(usize::MAX)
}

/// `line` as the reflow property compares it: without the blank cells that
/// pad a cluster wider than two, and without the empty cells right before a
/// wide head.
/// - A padding cell is blank, not content: a character printed over it
///   (after a BS, a CUB) stands where Ink's grid has the padding, and a
///   reflow may put the padding back before it.
/// - An empty cell at a row's end before a wrapped wide head is taken for
///   the one the head left when it wrapped (xterm's
///   `getWrappedLineTrimmedLength`), even when it was never one: a
///   narrowing that puts an empty run there loses a cell of it.
fn compared(line: &[Cell]) -> Vec<Cell> {
    let mut kept: Vec<Cell> = Vec::with_capacity(line.len());
    let mut padding = 0;
    for cell in line {
        let empty = !cell.has_content() && !cell.is_spacer();
        if padding > 0 && empty {
            padding -= 1;
            continue;
        }
        padding = if cell.is_wide() {
            while kept
                .last()
                .is_some_and(|last| !last.has_content() && !last.is_spacer())
            {
                kept.pop();
            }
            written_span(cell) - 2
        } else if cell.is_spacer() {
            padding
        } else {
            0
        };
        kept.push(cell.clone());
    }
    kept
}

/// What the cluster placement property writes: code points, and the breaks
/// between them.
#[derive(Debug, Clone)]
enum Item {
    Char(char),
    /// A CR, then a CUF back to where the cursor was.
    Back,
    Sgr,
    Osc,
}

/// Whether `c` reaches print on its own: not a control, not U+FEFF (the
/// decoder drops it).
fn printed_alone(c: char) -> bool {
    !(c < ' ' || ('\u{7F}'..='\u{9F}').contains(&c) || c == '\u{FEFF}')
}

/// A cell as the cluster placement property reads it: its cluster, and
/// whether it is a wide head, a spacer, or empty.
#[derive(Debug, Clone, PartialEq)]
enum Shape {
    Empty,
    Spacer,
    Head { cluster: String, wide: bool },
}

fn shape(cell: &Cell) -> Shape {
    if cell.is_spacer() {
        Shape::Spacer
    } else if !cell.has_content() {
        Shape::Empty
    } else {
        Shape::Head {
            cluster: cell.cluster().collect(),
            wide: cell.is_wide(),
        }
    }
}

/// The cluster placement property's model, the print rules of Ink's grid:
/// the bytes to send, the row they leave (as wide as the row the test makes)
/// and the cursor's column after them.
fn clusters_model(items: &[Item]) -> (Vec<u8>, Vec<Shape>, usize) {
    let cols = 2 * items.len() + 4;
    let mut bytes = Vec::new();
    let mut row = vec![Shape::Empty; cols];
    let mut x = 0;
    let mut text = String::new();
    let place = |text: &mut String, x: &mut usize, row: &mut Vec<Shape>| {
        for cluster in text.graphemes(true) {
            let kept: String = cluster
                .chars()
                .skip_while(|&c| width::is_default_ignorable(c))
                .take(width::CLUSTER_CAP)
                .collect();
            if kept.is_empty() {
                continue;
            }
            let span = width::span(&kept, cols);
            row[*x] = Shape::Head {
                cluster: kept,
                wide: span >= 2,
            };
            if span >= 2 {
                row[*x + 1] = Shape::Spacer;
            }
            *x += span;
        }
        text.clear();
    };
    for item in items {
        match item {
            Item::Char(c) => {
                text.push(*c);
                let mut utf8 = [0; 4];
                bytes.extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
            }
            Item::Back | Item::Sgr | Item::Osc => {
                place(&mut text, &mut x, &mut row);
                match item {
                    Item::Back if x > 0 => {
                        bytes.extend_from_slice(format!("\r\x1b[{x}C").as_bytes());
                    }
                    Item::Back => bytes.push(b'\r'),
                    Item::Sgr => bytes.extend_from_slice(b"\x1b[0m"),
                    _ => bytes.extend_from_slice(b"\x1b]0;t\x07"),
                }
            }
        }
    }
    place(&mut text, &mut x, &mut row);
    (bytes, row, x)
}

/// The pieces the ASCII run property's screens are printed from.
const PIECES: &[&str] = &[
    "a",
    "漢",
    "\u{600}",
    "e\u{301}",
    " ",
    "\u{200b}",
    "\u{1F44D}\u{1F3FD}",
    "~",
    "\u{915}\u{94B}\u{903}",
    "\u{2764}\u{FE0F}\u{200D}",
];

const CHARSETS: &[Charset] = &[
    Charset::Us,
    Charset::Us,
    Charset::DecSpecial,
    Charset::Swiss,
];

fn coloured_pen() -> Pen {
    let mut pen = Pen::default();
    let mut params = Params::new();
    params.add_param(41);
    pen.sgr(&params);
    pen
}

/// A screen in a chosen state, and the join state its printing left: its
/// size and history, the pieces printed, and the cursor moved anywhere (a
/// wide pair's spacer, the pending-wrap column) as a CUP leaves it.
fn chosen_screen(
    (cols, rows, limit): (usize, usize, usize),
    printed: &[usize],
    wraps: bool,
    moved: Option<(Index, Index)>,
    pen: &Pen,
) -> (Screen, usize) {
    let mut screen = Screen::main(cols, rows, limit);
    let print = Print {
        pen,
        wraparound: wraps,
        insert: false,
    };
    let mut join = 0;
    screen.begin_print(pen);
    for &piece in printed {
        for c in PIECES[piece].chars() {
            screen.print(c, &print, &mut join);
        }
    }
    if let Some((x, y)) = moved {
        screen.x = x.index(cols + 1);
        screen.y = y.index(rows);
        join = 0;
    }
    (screen, join)
}

/// The diff-run's generated streams: `VT_CAMPAIGN_STREAMS` streams (2000 by
/// default) of the fuzz grammar, from fixed seeds, as JSONL in
/// `VT_CAMPAIGN_DIR`. The 50 committed under `tests/conformance/streams` are
/// the first 50.
#[test]
#[ignore = "writes the diff-run's generated streams: VT_CAMPAIGN_DIR, VT_CAMPAIGN_STREAMS"]
fn write_campaign_streams() {
    let dir = std::env::var("VT_CAMPAIGN_DIR").expect("VT_CAMPAIGN_DIR names the directory");
    let count: u64 = std::env::var("VT_CAMPAIGN_STREAMS")
        .map(|count| count.parse().expect("a count"))
        .unwrap_or(2000);
    std::fs::create_dir_all(&dir).expect("the directory");
    for seed in 0..count {
        let path = std::path::Path::new(&dir).join(format!("fuzz-{seed:04}.jsonl"));
        std::fs::write(path, campaign_stream(seed)).expect("a stream written");
    }
}

/// One generated stream as JSONL, from `seed`: a header with scrollback
/// 1000, then bytes, resizes and quiet points. Counts stay within
/// `4 × rows × cols`; a quiet point stands only where no synchronized update
/// is open, and the stream ends with one.
fn campaign_stream(seed: u64) -> String {
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&seed.to_le_bytes());
    let mut runner = TestRunner::new_with_rng(
        Config::default(),
        TestRng::from_seed(RngAlgorithm::ChaCha, &bytes),
    );
    let size = (10..=100usize, 3..=30usize)
        .new_tree(&mut runner)
        .expect("a size")
        .current();
    let (cols, rows) = size;
    let grammar = Grammar {
        max_param: (4 * cols * rows) as u64,
        over_limit: false,
    };
    #[derive(Debug, Clone)]
    enum Out {
        Bytes(Vec<u8>),
        Resize(usize, usize),
        Quiet,
    }
    let steps = vec(
        prop_oneof![
            8 => streams::bytes(grammar).prop_map(Out::Bytes),
            1 => (2..=100usize, 1..=30usize).prop_map(|(cols, rows)| Out::Resize(cols, rows)),
            3 => Just(Out::Quiet),
        ],
        1..16,
    )
    .new_tree(&mut runner)
    .expect("the steps")
    .current();
    let setup = Setup {
        cols,
        rows,
        scrollback: 1000,
        palette: streams::palette(0),
        new_line_mode: true,
        cursor_blink: true,
    };
    let mut em = VtEmulator::new(setup);
    let mut out = format!(
        "{{\"cols\":{cols},\"rows\":{rows},\"scrollback\":1000,\"source\":\"the fuzz grammar, seed {seed}\"}}\n"
    );
    let write_bytes = |out: &mut String, em: &mut VtEmulator, bytes: &[u8]| {
        feed(em, bytes).expect("fed");
        let mut hex = String::with_capacity(2 * bytes.len());
        for byte in bytes {
            let _ = write!(hex, "{byte:02x}");
        }
        let _ = writeln!(out, "{{\"bytes\":\"{hex}\"}}");
    };
    for step in steps {
        match step {
            Out::Bytes(bytes) => write_bytes(&mut out, &mut em, &bytes),
            Out::Resize(cols, rows) => {
                em.resize(cols, rows);
                let _ = writeln!(out, "{{\"resize\":[{cols},{rows}]}}");
            }
            Out::Quiet if !em.modes().synchronized_output => out.push_str("{\"quiet\":true}\n"),
            Out::Quiet => {}
        }
    }
    if em.modes().synchronized_output {
        write_bytes(&mut out, &mut em, b"\x1b[?2026l");
    }
    out.push_str("{\"quiet\":true}\n");
    out
}

#[test]
fn a_cluster_a_narrowing_cuts_compares_with_the_padding_it_was_written_with() {
    // `कोः` is three columns to Ink: on a row of three it leaves a padding
    // cell, which a narrowing to two carries onto the next row before the
    // space. Read with the cluster's span on the row it stands on, the
    // padding would count as content after the narrowing, and not before.
    let mut em = fed(setup_of(3, 1, 33), "कोः \r\n".as_bytes()).expect("fed");
    let before = logical_lines(&em, true, usize::MAX);
    em.resize(2, 1);
    let after = logical_lines(&em, false, usize::MAX);
    // The head, its spacer and the space: no padding left as content.
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].len(), 3);
    assert_eq!(after[0], before[0]);
}

#[test]
fn the_reflow_check_joins_a_continuing_line_only_when_the_width_changes() {
    // A line of 300 rows goes to the history in a piece of `PIECE` rows,
    // and its rest, first in the ring, is a line of its own, continuing the
    // piece. A resize to another width takes the piece back into the ring
    // and joins the two; one to the current size does nothing, and the two
    // stay apart.
    let stream = ["a".repeat(4 * 300).as_bytes(), b"\r\n"].concat();
    reflow_keeps_lines(setup_of(4, 3, 1000), &stream, 5).expect("another width");
    reflow_keeps_lines(setup_of(4, 3, 1000), &stream, 3).expect("a narrower width");
    reflow_keeps_lines(setup_of(4, 3, 1000), &stream, 4).expect("the current size");
}

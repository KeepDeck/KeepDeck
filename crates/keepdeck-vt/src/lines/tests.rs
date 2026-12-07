//! The store against a plainly right history (`reference`), and the layout
//! of the lines a terminal makes hardest to lay out.

use std::ops::ControlFlow;

use proptest::collection::vec;
use proptest::prelude::*;

use super::reference::{self, RefLine, Reference};
use super::{Closed, LineNo, LineStore, RowId, Toward, PIECE};
use crate::{Palette, Row, Setup, TermColor, VtEmulator};

/// The clusters a line is printed from: narrow, wide, a VS16 emoji, a ZWJ
/// family, a combining mark and a written space.
const CLUSTERS: [&str; 9] = [
    "a",
    "Z",
    "~",
    "中",
    "文",
    "\u{2764}\u{fe0f}",
    "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
    "e\u{301}",
    " ",
];

/// The attributes a line is printed in: 16, 256 and RGB colours, an
/// underline's colour, a link, and back to the default.
const STYLES: [&str; 9] = [
    "\x1b[0m",
    "\x1b[31m",
    "\x1b[38;5;123m",
    "\x1b[48;2;1;2;3m",
    "\x1b[4:3m\x1b[58;5;9m",
    "\x1b]8;;https://example.com\x1b\\",
    "\x1b]8;;\x1b\\",
    "\x1b[1;7m",
    "\x1b[44m",
];

const PALETTE: Palette = Palette {
    foreground: [1, 2, 3],
    background: [4, 5, 6],
    cursor: [7, 8, 9],
    ansi: [[0; 3]; 16],
};

#[derive(Clone, Debug)]
enum Piece {
    Cluster(usize),
    Tab,
    Style(usize),
    /// Erases cells in the current background and steps over them.
    Erase(u8),
}

/// A line to print: what it holds, the width it arrives at, and whether it
/// continues the one before.
#[derive(Clone, Debug)]
struct Spec {
    pieces: Vec<Piece>,
    width: usize,
    continues: bool,
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        8 => (0..CLUSTERS.len()).prop_map(Piece::Cluster),
        1 => Just(Piece::Tab),
        2 => (0..STYLES.len()).prop_map(Piece::Style),
        1 => (1u8..6).prop_map(Piece::Erase),
    ]
}

fn spec() -> impl Strategy<Value = Spec> {
    (
        vec(piece(), 0..80),
        prop_oneof![3 => 2usize..=12, 1 => 2usize..=250],
        prop::bool::weighted(0.1),
    )
        .prop_map(|(pieces, width, continues)| Spec {
            pieces,
            width,
            continues,
        })
}

/// The rows `bytes` leave from the screen's top to the cursor's row, printed
/// at `width` columns.
fn printed(bytes: &[u8], width: usize, bound: usize) -> Vec<Row> {
    let mut em = VtEmulator::new(Setup {
        cols: width,
        rows: bound / width + 2,
        scrollback: 0,
        palette: PALETTE,
        new_line_mode: false,
        cursor_blink: false,
    });
    let mut rest = bytes;
    while !rest.is_empty() {
        let taken = em.process(rest);
        rest = &rest[taken..];
    }
    let view = em.view();
    (0..=view.cursor().row)
        .map(|row| Row::clone(&view.row(view.visible_start() + row)))
        .collect()
}

/// The rows `spec` arrives in, its text led by `serial` so no two lines are
/// equal.
fn arrive(spec: &Spec, serial: u64) -> Vec<Row> {
    let mut bytes = format!("#{serial}").into_bytes();
    for piece in &spec.pieces {
        match piece {
            Piece::Cluster(at) => bytes.extend_from_slice(CLUSTERS[*at].as_bytes()),
            Piece::Tab => bytes.push(b'\t'),
            Piece::Style(at) => bytes.extend_from_slice(STYLES[*at].as_bytes()),
            Piece::Erase(n) => bytes.extend_from_slice(format!("\x1b[{n}X\x1b[{n}C").as_bytes()),
        }
    }
    let mut rows = printed(&bytes, spec.width, 24 + spec.pieces.len() * 8);
    rows[0].set_wrapped(spec.continues);
    rows
}

/// How a cycle's reprint relates to the held lines.
#[derive(Clone, Debug)]
enum Shape {
    /// Held again, the lines the mask marks printed anew in place.
    Changed(Vec<bool>),
    /// Held again, then new lines.
    After,
    /// New lines among the held ones, before the one at the index.
    Inserted(usize),
    /// New lines, then the held ones, the newest left out or not.
    Before(bool),
}

#[derive(Clone, Debug)]
enum Op {
    Push(Spec),
    Width(usize),
    Limit(usize),
    Pull(usize),
    /// ED3, the reprint and the frame's close, with new lines from the
    /// specs, on a screen of so many rows.
    Cycle(Shape, Vec<Spec>, usize),
}

fn op() -> impl Strategy<Value = Op> {
    let shape = prop_oneof![
        vec(prop::bool::weighted(0.3), 0..40).prop_map(Shape::Changed),
        Just(Shape::After),
        (0usize..40).prop_map(Shape::Inserted),
        any::<bool>().prop_map(Shape::Before),
    ];
    prop_oneof![
        10 => spec().prop_map(Op::Push),
        2 => prop_oneof![3 => 1usize..=12, 1 => 1usize..=250].prop_map(Op::Width),
        2 => prop_oneof![0usize..=40, 40usize..=2000].prop_map(Op::Limit),
        1 => (1usize..4).prop_map(Op::Pull),
        2 => (shape, vec(spec(), 1..4), 1usize..4).prop_map(|(s, specs, rows)| Op::Cycle(s, specs, rows)),
    ]
}

/// The store and the reference, side by side, and the next line's number.
struct Pair {
    store: LineStore,
    reference: Reference,
    next: u64,
    serial: u64,
}

impl Pair {
    fn new() -> Self {
        Self {
            store: LineStore::new(1000, 20),
            reference: Reference {
                lines: Default::default(),
                limit: 1000,
                width: 20,
                cut: false,
            },
            next: 0,
            serial: 0,
        }
    }

    fn fresh(&mut self, spec: &Spec) -> Vec<Row> {
        self.serial += 1;
        arrive(spec, self.serial)
    }

    /// Stores `rows` as the next line in both.
    fn push(&mut self, rows: Vec<Row>) {
        self.store.push(&rows, self.next, None);
        self.store.fit(0);
        self.reference.lines.push_back(RefLine {
            number: self.next,
            arrival: rows.len() as u32,
            rows,
        });
        self.reference.fit();
        self.next += 1;
    }

    fn apply(&mut self, op: &Op) {
        match op {
            Op::Push(spec) => {
                let rows = self.fresh(spec);
                self.push(rows);
            }
            Op::Width(width) => {
                self.store.set_width(*width);
                self.reference.width = *width;
            }
            Op::Limit(limit) => {
                self.store.set_limit(*limit);
                self.store.fit(0);
                self.reference.set_limit(*limit);
            }
            Op::Pull(n) => {
                for _ in 0..*n {
                    let pulled = self.store.pull();
                    let line = self.reference.lines.pop_back();
                    assert_eq!(pulled.is_some(), line.is_some(), "a line to pull");
                    let (Some(pulled), Some(line)) = (pulled, line) else {
                        break;
                    };
                    assert_eq!(pulled.number, line.number);
                    assert_eq!(pulled.arrival, line.arrival);
                    assert_rows(
                        &pulled.rows,
                        &reference::layout(&line.rows, self.reference.width),
                    );
                }
            }
            Op::Cycle(shape, specs, screen_rows) => self.cycle(shape, specs, *screen_rows),
        }
    }

    /// ED3, the reprint `shape` makes, and the frame's close; what the
    /// reference keeps follows from the shape.
    fn cycle(&mut self, shape: &Shape, specs: &[Spec], screen_rows: usize) {
        let held: Vec<RefLine> = self.reference.lines.iter().cloned().collect();
        let mut fresh: Vec<Vec<Row>> = specs.iter().map(|spec| self.fresh(spec)).collect();
        // Each incoming line: its rows and the held line it is, if any.
        let mut incoming: Vec<(Vec<Row>, Option<usize>)> = Vec::new();
        // What the reference keeps if the reprint matches: (held line it
        // keeps the number of, or none for a new one; the rows).
        let mut matched: Vec<(Option<usize>, Vec<Row>)> = Vec::new();
        let mut skipped_any = false;
        match shape {
            Shape::Changed(mask) => {
                for (at, line) in held.iter().enumerate() {
                    if mask.get(at).copied().unwrap_or(false) && !fresh.is_empty() {
                        let rows = fresh.remove(0);
                        incoming.push((rows.clone(), None));
                        matched.push((Some(at), rows));
                    } else {
                        incoming.push((line.rows.clone(), Some(at)));
                        matched.push((Some(at), line.rows.clone()));
                    }
                }
            }
            Shape::After => {
                for (at, line) in held.iter().enumerate() {
                    incoming.push((line.rows.clone(), Some(at)));
                    matched.push((Some(at), line.rows.clone()));
                }
                for rows in fresh {
                    incoming.push((rows.clone(), None));
                    matched.push((None, rows));
                }
            }
            Shape::Inserted(before) => {
                let before = (*before).clamp(1, held.len().max(1));
                for (at, line) in held.iter().enumerate() {
                    if at == before {
                        for rows in std::mem::take(&mut fresh) {
                            incoming.push((rows.clone(), None));
                            matched.push((None, rows));
                        }
                    }
                    incoming.push((line.rows.clone(), Some(at)));
                    // Lines inserted end the matching: every later line is
                    // new.
                    let keeps = (at < before).then_some(at);
                    matched.push((keeps, line.rows.clone()));
                }
                for rows in fresh {
                    incoming.push((rows.clone(), None));
                    matched.push((None, rows));
                }
            }
            Shape::Before(leave_newest) => {
                for rows in fresh {
                    incoming.push((rows, None));
                }
                skipped_any = !incoming.is_empty();
                let end = held.len() - usize::from(*leave_newest && !held.is_empty());
                for (at, line) in held[..end].iter().enumerate() {
                    incoming.push((line.rows.clone(), Some(at)));
                    matched.push((Some(at), line.rows.clone()));
                }
            }
        }
        let arrival: u64 = incoming.iter().map(|(rows, _)| rows.len() as u64).sum();
        if arrival > self.reference.limit as u64 {
            // The reprint would evict itself; this test leaves that out.
            return;
        }
        let end = self.next;
        self.store.set_aside(end);
        for (number, (rows, _)) in (end..).zip(&incoming) {
            self.store.push(rows, number, None);
            assert_eq!(self.store.fit(0), 0);
        }
        let closed = self.store.close_frame(screen_rows);
        self.store.fit(0);
        // A match needs a held line printed again; a reprint of older lines
        // first needs a cut history.
        let anchored = incoming.iter().any(|(_, held)| held.is_some());
        let matches = !held.is_empty() && anchored && (!skipped_any || self.reference.cut);
        let reference = &mut self.reference;
        if matches {
            let mut lines = std::collections::VecDeque::new();
            let mut number = end;
            for (keeps, rows) in matched {
                let line = match keeps {
                    Some(at) => RefLine {
                        number: held[at].number,
                        arrival: rows.len() as u32,
                        rows,
                    },
                    None => {
                        number += 1;
                        RefLine {
                            number: number - 1,
                            arrival: rows.len() as u32,
                            rows,
                        }
                    }
                };
                lines.push_back(line);
            }
            reference.lines = lines;
            reference.cut |= skipped_any;
            self.next = number;
            assert!(
                matches!(closed, Closed::Matched { next, .. } if next == number),
                "{closed:?}"
            );
        } else {
            reference.lines = (end..)
                .zip(incoming)
                .map(|(number, (rows, _))| RefLine {
                    number,
                    arrival: rows.len() as u32,
                    rows,
                })
                .collect();
            if !held.is_empty() {
                reference.cut = false;
            }
            self.next = end + reference.lines.len() as u64;
            let expected = if held.is_empty() {
                Closed::Nothing
            } else {
                Closed::Unmatched
            };
            assert_eq!(closed, expected);
        }
        reference.fit();
    }

    /// Everything the store holds against the reference.
    fn check(&self) {
        let (store, reference) = (&self.store, &self.reference);
        store.check().unwrap();
        let numbers: Vec<u64> = reference.lines.iter().map(|line| line.number).collect();
        let expected = reference.rows();
        let mut rows = Vec::new();
        let mut starts = Vec::new();
        let mut held = Vec::new();
        let mut walk = store.rows_from(0);
        while let Some((number, _)) = walk.next_line(&mut rows, &mut starts) {
            held.push(number);
        }
        assert_eq!(held, numbers, "the held numbers");
        assert_eq!(store.lines(), numbers.len());
        assert_eq!(store.arrival(), reference.arrival(), "the arrival rows");
        assert_eq!(store.rows(), expected.len() as u64, "the rows at the width");
        let width = reference.width.max(1);
        for (at, (row, (number, sub, want))) in rows.iter().zip(&expected).enumerate() {
            assert_eq!(row.cells().len(), width);
            assert_eq!(
                (row.cells(), row.wrapped()),
                (want.cells(), want.wrapped()),
                "row {at}: line {number} row {sub}"
            );
        }
        // Where rows are found, held or not.
        if let (Some(first), Some(last)) = (numbers.first(), numbers.last()) {
            for line in [0, *first, first + (last - first) / 2, *last, last + 1] {
                for sub in [0, 1, 7] {
                    assert_eq!(
                        store.index_of(line, sub),
                        reference.index_of(line, sub),
                        "index of line {line} row {sub}"
                    );
                }
            }
            // The texts, both ways from the middle.
            let middle = first + (last - first) / 2;
            for toward in [Toward::Older, Toward::Newer] {
                let mut seen = Vec::new();
                let _ = store.scan(middle, toward, &mut |line, text| {
                    seen.push((line, text.text().to_string()));
                    ControlFlow::Continue(())
                });
                let mut want: Vec<(LineNo, String)> = reference
                    .lines
                    .iter()
                    .filter(|line| match toward {
                        Toward::Older => line.number <= middle,
                        Toward::Newer => line.number >= middle,
                    })
                    .map(|line| (LineNo(line.number), reference::text(&line.rows)))
                    .collect();
                if toward == Toward::Older {
                    want.reverse();
                }
                assert_eq!(seen, want, "scan {toward:?} from {middle}");
            }
        }
    }
}

fn assert_rows(got: &[Row], want: &[Row]) {
    assert_eq!(got.len(), want.len(), "rows");
    for (got, want) in got.iter().zip(want) {
        assert_eq!((got.cells(), got.wrapped()), (want.cells(), want.wrapped()));
    }
}

proptest! {
    #[test]
    fn store_matches_the_reference(ops in vec(op(), 1..40)) {
        let mut pair = Pair::new();
        for op in &ops {
            pair.apply(op);
            pair.check();
        }
    }
}

// --- The hardest lines -------------------------------------------------------

/// The store's rows for one line arrived in `rows`, laid out at `width`.
fn stored(rows: &[Row], width: usize) -> Vec<Row> {
    let mut store = LineStore::new(usize::MAX, rows[0].cells().len());
    store.push(rows, 0, None);
    store.set_width(width);
    let (mut out, mut starts) = (Vec::new(), Vec::new());
    store.rows_from(0).next_line(&mut out, &mut starts);
    out
}

fn texts(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            row.cells()
                .iter()
                .filter(|cell| !cell.is_spacer())
                .map(|cell| cell.cluster().collect::<String>())
                .collect::<String>()
                .replace('\0', " ")
                .trim_end()
                .to_string()
        })
        .collect()
}

#[test]
fn wide_char_at_the_right_edge_wraps_whole_and_keeps_its_gap() {
    let rows = printed("abc\x1b[44m中\x1b[0md".as_bytes(), 4, 8);
    assert_eq!(texts(&rows), ["abc", "中d"]);
    let gap = rows[0].cells()[3].clone();
    assert!(
        !gap.has_content() && gap.bg() != TermColor::Default,
        "{gap:?}"
    );
    let back = stored(&rows, 4);
    assert_rows(&back, &rows);
    assert_eq!(back[0].cells()[3], gap, "the gap keeps its colour");
    // At another width the gap is gone and the unit moves only if it must.
    assert_eq!(texts(&stored(&rows, 5)), ["abc中", "d"]);
    assert_eq!(texts(&stored(&rows, 3)), ["abc", "中d"]);
}

#[test]
fn vs16_widens_its_cluster_as_one_unit() {
    let rows = printed("a\u{2764}\u{fe0f}b".as_bytes(), 8, 8);
    let back = stored(&rows, 8);
    assert_rows(&back, &rows);
    let head = &back[0].cells()[1];
    assert!(head.is_wide());
    assert_eq!(head.cluster().collect::<String>(), "\u{2764}\u{fe0f}");
    assert!(back[0].cells()[2].is_spacer());
    assert_eq!(texts(&stored(&rows, 2)), ["a", "\u{2764}\u{fe0f}", "b"]);
}

#[test]
fn zwj_family_is_one_unit_at_every_width() {
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    let rows = printed(format!("x{family}{family}y").as_bytes(), 6, 8);
    for width in 1..=8 {
        let laid = stored(&rows, width);
        let heads: Vec<String> = laid
            .iter()
            .flat_map(|row| row.cells())
            .filter(|cell| cell.cluster_len() > 1)
            .map(|cell| cell.cluster().collect())
            .collect();
        assert_eq!(heads, [family, family], "width {width}");
    }
}

#[test]
fn width_one_lays_a_wide_unit_in_one_cell() {
    let rows = printed("a中b".as_bytes(), 6, 6);
    let laid = stored(&rows, 1);
    assert_eq!(texts(&laid), ["a", "中", "b"]);
    assert!(laid.iter().all(|row| row.cells().len() == 1));
    assert!(!laid[1].cells()[0].is_wide(), "one cell holds no spacer");
    assert!(laid[1].wrapped() && laid[2].wrapped());
}

#[test]
fn arrival_width_gives_back_the_rows() {
    let bytes = "\x1b[31mhello\x1b[0m \x1b[44m\x1b[3Xok\t中文\u{2764}\u{fe0f}e\u{301}\x1b]8;;u\x1b\\link\x1b]8;;\x1b\\ end".as_bytes();
    for width in [2, 3, 5, 7, 11] {
        let rows = printed(bytes, width, 80);
        assert_rows(&stored(&rows, width), &rows);
    }
}

// --- The limit and the open line, through the screen ----------------------------

fn emulator(cols: usize, rows: usize, limit: usize, bytes: &[u8]) -> VtEmulator {
    let mut em = VtEmulator::new(Setup {
        cols,
        rows,
        scrollback: limit,
        palette: PALETTE,
        new_line_mode: false,
        cursor_blink: false,
    });
    feed(&mut em, bytes);
    em
}

fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes);
        bytes = &bytes[taken..];
    }
}

/// Every held line's number and text.
fn lines(em: &VtEmulator) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    em.scan(LineNo(0), Toward::Newer, |line, text| {
        lines.push((line.0, text.text().trim_end().to_string()));
        ControlFlow::Continue(())
    });
    lines
}

fn numbered(lines: &[(u64, &str)]) -> Vec<(u64, String)> {
    lines
        .iter()
        .map(|(line, text)| (*line, text.to_string()))
        .collect()
}

#[test]
fn eviction_drops_whole_lines_and_counts_arrival_rows() {
    // `abcdefgh` arrived in two rows: with `x` and `y` in, the history's
    // four rows pass the limit of three, and the line leaves whole.
    let em = emulator(4, 2, 3, b"abcdefgh\r\nx\r\ny\r\nz\r\nw");
    assert_eq!(
        lines(&em),
        numbered(&[(1, "x"), (2, "y"), (3, "z"), (4, "w")])
    );
    // Narrowed, two lines take four rows of history and still count the two
    // they arrived in: the limit of two keeps both.
    let mut em = emulator(4, 2, 2, b"abcd\r\nefgh\r\ni\r\nj");
    em.resize(2, 2);
    assert_eq!(em.view().visible_start(), 4);
    assert_eq!(
        lines(&em),
        numbered(&[(0, "abcd"), (1, "efgh"), (2, "i"), (3, "j")])
    );
}

#[test]
fn lowering_the_limit_evicts_at_once() {
    let mut em = emulator(4, 2, 10, b"a\r\nb\r\nc\r\nd\r\ne");
    em.set_history_limit(1);
    assert_eq!(lines(&em), numbered(&[(2, "c"), (3, "d"), (4, "e")]));
    em.set_history_limit(0);
    assert_eq!(lines(&em), numbered(&[(3, "d"), (4, "e")]));
}

#[test]
fn raising_it_keeps_everything() {
    let mut em = emulator(4, 2, 2, b"a\r\nb\r\nc\r\nd\r\ne");
    assert_eq!(em.view().first(), LineNo(1));
    em.set_history_limit(100);
    assert_eq!(em.view().first(), LineNo(1), "nothing comes back");
    feed(&mut em, b"\r\nf\r\ng");
    let numbers: Vec<u64> = lines(&em).iter().map(|line| line.0).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6]);
}

#[test]
fn the_open_line_is_split_at_256_rows() {
    // A line of 300 rows: its first 256 go to the store as one line while
    // its rest is still on the screen, and the rest is the next number,
    // continuing it.
    let em = emulator(4, 2, 1000, "x".repeat(4 * 300).as_bytes());
    let view = em.view();
    assert_eq!(view.held(), 300);
    let ids: Vec<RowId> = view.rows(0..view.held()).map(|row| row.id).collect();
    assert_eq!(
        ids[PIECE - 1],
        RowId {
            line: LineNo(0),
            sub: PIECE as u32 - 1
        }
    );
    assert_eq!(
        ids[PIECE],
        RowId {
            line: LineNo(1),
            sub: 0
        }
    );
    assert_eq!(
        ids[299],
        RowId {
            line: LineNo(1),
            sub: 43
        }
    );
    let mut texts = Vec::new();
    em.scan(LineNo(0), Toward::Newer, |line, text| {
        texts.push((line.0, text.text().len(), text.continues()));
        ControlFlow::Continue(())
    });
    assert_eq!(texts, [(0, 4 * PIECE, false), (1, 4 * 44, true)]);
}

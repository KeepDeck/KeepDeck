//! The store against a plainly right history (`reference`), the layout of
//! the lines a terminal makes hardest to lay out, and packing.

use std::ops::ControlFlow;
use std::sync::Arc;

use proptest::collection::vec;
use proptest::prelude::*;

use super::block::{BlockView, Body, Builder, Input, BLOCK_LINES};
use super::pack::{unpack, unpack_count, Cache, PackedBody, Unpacked};
use super::reference::{self, RefLine, Reference};
use super::{
    pack, Closed, Finished, LineNo, LineStore, PackJob, Reserve, RowId, SpillJob, Toward, PIECE,
};
use crate::record::prepare_spill;
use crate::record::GeometryLine;
use crate::{Cell, CellFlags, Palette, Row, Setup, TermColor, VtEmulator};

mod filled;
mod restore;
pub(crate) use restore::{assert_restored, with_background};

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
pub(super) fn printed(bytes: &[u8], width: usize, bound: usize) -> Vec<Row> {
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
        let taken = em.process(rest).unwrap_or(rest.len());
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
    /// Every block the store hands out packed: what it reads must not
    /// change, then or after.
    Pack,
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
        2 => Just(Op::Pack),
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
                self.store.set_width(*width).expect("the body is available");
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
                    assert_eq!(pulled.arrival, Some(line.arrival));
                    assert_rows(
                        &pulled.rows,
                        &reference::layout(&line.rows, self.reference.width),
                    );
                }
            }
            Op::Cycle(shape, specs, screen_rows) => self.cycle(shape, specs, *screen_rows),
            Op::Pack => pack_all(&mut self.store),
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
    fn check(&mut self) {
        let (store, reference) = (&mut self.store, &self.reference);
        store.check().unwrap();
        let numbers: Vec<u64> = reference.lines.iter().map(|line| line.number).collect();
        let expected = reference.rows();
        let mut rows = Vec::new();
        let mut starts = Vec::new();
        let mut held = Vec::new();
        let width = reference.width.max(1);
        let mut walk = store.rows_from(0, width).expect("the body is available");
        while let Some((number, _)) = walk
            .next_line(&mut rows, &mut starts)
            .expect("the body is available")
        {
            held.push(number);
        }
        assert_eq!(held, numbers, "the held numbers");
        assert_eq!(store.lines(), numbers.len());
        assert_eq!(store.arrival(), reference.arrival(), "the arrival rows");
        assert_eq!(
            store.rows_at(width).expect("the body is available"),
            expected.len() as u64,
            "the rows at the width"
        );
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
                        store
                            .index_of(line, sub, width)
                            .expect("the body is available"),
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

/// Packs every block the store hands out, on this thread.
pub(super) fn pack_all(store: &mut LineStore) {
    while let Some(job) = store.take_pack_job() {
        store.install(pack(&job));
    }
}

pub(super) fn assert_rows(got: &[Row], want: &[Row]) {
    assert_eq!(got.len(), want.len(), "rows");
    for (got, want) in got.iter().zip(want) {
        assert_eq!((got.cells(), got.wrapped()), (want.cells(), want.wrapped()));
    }
}

fn report_record(
    name: &str,
    lines: usize,
    raw: usize,
    packed: usize,
    geometry: usize,
    record: u64,
) {
    println!(
        "record {name}: lines={lines} raw={raw} packed={packed} geometry={geometry} record={record}"
    );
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

/// The store's rows for one line arrived in `rows`, laid out at `width`,
/// as many as it counts.
fn stored(rows: &[Row], width: usize) -> Vec<Row> {
    let mut store = LineStore::new(usize::MAX, rows[0].cells().len());
    store.push(rows, 0, None);
    store.set_width(width).expect("the body is available");
    let (mut out, mut starts) = (Vec::new(), Vec::new());
    store
        .rows_from(0, width)
        .expect("the body is available")
        .next_line(&mut out, &mut starts)
        .expect("the body is available");
    assert_eq!(
        store.rows_at(width).expect("the body is available"),
        out.len() as u64,
        "counted as laid"
    );
    out
}

pub(super) fn texts(rows: &[Row]) -> Vec<String> {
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
fn width_one_lays_a_wide_unit_in_one_cell_and_its_lost_column_below() {
    let rows = printed("a中b".as_bytes(), 6, 6);
    let laid = stored(&rows, 1);
    assert_eq!(texts(&laid), ["a", "中", "", "b"]);
    assert!(laid.iter().all(|row| row.cells().len() == 1));
    assert!(!laid[1].cells()[0].is_wide(), "one cell holds no spacer");
    let lost = &laid[2].cells()[0];
    assert!(
        !lost.has_content() && !lost.is_spacer(),
        "the lost column is an empty cell: {lost:?}"
    );
    assert!(laid[1..].iter().all(Row::wrapped));
}

/// The rows line `line` is shown in.
pub(super) fn shown_rows(em: &VtEmulator, line: u64) -> Vec<Row> {
    let view = em.view();
    (0..view.held())
        .filter(|&at| view.rows(at..at + 1).all(|row| row.id.line == LineNo(line)))
        .map(|at| Row::clone(&view.row(at)))
        .collect()
}

#[test]
fn a_cluster_wider_than_the_row_lays_the_same_cells_in_the_ring_and_in_the_store() {
    // `कोः` takes three columns. Narrowed to two, xterm's reflow of the
    // ring cuts it after its spacer and its padding starts the next row;
    // the store lays the line it holds the same way.
    let line = "aकोःb";
    let mut em = emulator(80, 8, 100, format!("{line}\r\n").as_bytes());
    em.resize(2, 8);
    assert_eq!(em.view().visible_start(), 0, "the line is the ring's");
    let ring = shown_rows(&em, 0);
    assert_eq!(texts(&ring), ["a", "कोः", "b"]);
    assert!(
        !ring[2].cells()[0].has_content(),
        "the padding starts a row"
    );
    assert_rows(&stored(&printed(line.as_bytes(), 80, 80), 2), &ring);
    // Stored from the ring's rows, the line gives them back at that width.
    assert_rows(&stored(&ring, 2), &ring);
}

#[test]
fn at_its_width_a_unit_xterm_cut_at_a_row_s_end_is_cut_there_again() {
    // At three columns xterm's reflow keeps `कोः`'s head and spacer after
    // `a` and starts the next row with its padding: the unit was cut, not
    // moved down, and a line stored from those rows is laid out so again.
    let mut em = emulator(80, 8, 100, "aकोःb\r\n".as_bytes());
    em.resize(3, 8);
    let ring = shown_rows(&em, 0);
    assert_eq!(texts(&ring), ["aकोः", "b"]);
    assert_rows(&stored(&ring, 3), &ring);
}

#[test]
fn a_cut_cluster_leaves_its_line_s_text_as_it_was_at_every_width() {
    let mut em = emulator(80, 8, 100, "aकोःb\r\n".as_bytes());
    let text = |em: &mut VtEmulator| lines(em)[0].1.clone();
    assert_eq!(text(&mut em), "aकोःb");
    for width in [3, 2, 80] {
        em.resize(width, 8);
        assert_eq!(text(&mut em), "aकोःb", "at {width} columns");
    }
}

/// Line `line`'s clusters: each one's text and cells.
fn clusters_of(em: &mut VtEmulator, line: u64) -> Vec<(String, u32, u32)> {
    let mut clusters = Vec::new();
    em.scan(LineNo(line), Toward::Newer, |_, text| {
        clusters = text
            .clusters()
            .map(|cluster| {
                let bytes = &text.text()[cluster.bytes];
                (bytes.to_string(), cluster.cells.start, cluster.cells.end)
            })
            .collect();
        ControlFlow::Break(())
    });
    clusters
}

fn want(clusters: &[(&str, u32, u32)]) -> Vec<(String, u32, u32)> {
    clusters
        .iter()
        .map(|&(text, start, end)| (text.to_string(), start, end))
        .collect()
}

#[test]
fn a_line_s_clusters_are_its_items_with_their_bytes_and_cells() {
    // A combining mark is its base's, a wide char covers its spacer, an
    // empty cell is a space of its own.
    let mut em = emulator(80, 8, 100, "e\u{301}中\x1b[2Cz\r\n".as_bytes());
    let expected = [
        ("e\u{301}", 0, 1),
        ("中", 1, 3),
        (" ", 3, 4),
        (" ", 4, 5),
        ("z", 5, 6),
    ];
    assert_eq!(clusters_of(&mut em, 0), want(&expected));
    // The columns a narrowing cut off `कोः` are its own: no cluster of
    // theirs, at the width that cut it and at the one it came at.
    let mut em = emulator(80, 8, 100, "aकोःb\r\n".as_bytes());
    let expected = want(&[("a", 0, 1), ("कोः", 1, 4), ("b", 4, 5)]);
    assert_eq!(clusters_of(&mut em, 0), expected);
    em.resize(2, 8);
    assert_eq!(clusters_of(&mut em, 0), expected);
}

#[test]
fn at_its_width_a_unit_after_its_gap_starts_a_row_where_it_would_fit() {
    // `कोः` takes three columns: at column 2 of four it wraps whole and
    // leaves a gap of two. A `z` written over its padding leaves the unit
    // two columns, which would fit the gap; at the width it arrived at, the
    // line still starts a row with it.
    let rows = printed("  कोः\x1b[2;3Hz".as_bytes(), 4, 8);
    assert_eq!(texts(&rows), ["", "कोःz"]);
    let mut store = LineStore::new(usize::MAX, 5);
    store.push(&rows, 0, None);
    store.set_width(4).expect("the body is available");
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        2,
        "counted"
    );
    let (mut back, mut starts) = (Vec::new(), Vec::new());
    store
        .rows_from(0, 4)
        .expect("the body is available")
        .next_line(&mut back, &mut starts)
        .expect("the body is available");
    assert_rows(&back, &rows);
}

#[test]
fn arrival_width_gives_back_the_rows() {
    let bytes = "\x1b[31mhello\x1b[0m \x1b[44m\x1b[3Xok\t中文\u{2764}\u{fe0f}e\u{301}\x1b]8;;u\x1b\\link\x1b]8;;\x1b\\ end".as_bytes();
    for width in [2, 3, 5, 7, 11] {
        let rows = printed(bytes, width, 80);
        assert_rows(&stored(&rows, width), &rows);
    }
}

/// Each cell of `row`: whether it has a link, and its address if it tells it.
fn links(row: &Row) -> Vec<(bool, Option<String>)> {
    let told = |cell: &Cell| cell.hyperlink().map(str::to_string);
    let cells = row.cells().iter();
    cells
        .map(|cell| (cell.has_hyperlink(), told(cell)))
        .collect()
}

#[test]
fn a_row_read_of_the_history_tells_no_address_longer_than_asked() {
    let bytes = b"\x1b]8;;http://a\x07a\x1b]8;;http://ab\x07b\x1b]8;;\x07c";
    let mut em = emulator(3, 1, 10, bytes);
    let id = RowId {
        line: LineNo(0),
        sub: 0,
    };
    let asked = |em: &VtEmulator, longest| {
        let row = em.view().row_of(id, longest).expect("in memory");
        links(&row.expect("a held row").row)
    };
    let eight = (true, Some("http://a".to_string()));
    let nine = (true, Some("http://ab".to_string()));
    let none = (false, None);
    let whole = [eight.clone(), nine, none.clone()];
    assert_eq!(asked(&em, 8), whole, "on the screen, as it stands");

    feed(&mut em, b"\r\nx");
    assert_eq!(em.view().live(), LineNo(1), "gone to the history");
    assert_eq!(asked(&em, 8), [eight, (true, None), none]);
    assert_eq!(asked(&em, 9), whole);
    assert_eq!(links(&em.view().row(0)), whole, "read with no bound");
}

// --- The limit and the open line, through the screen ----------------------------

pub(super) fn emulator(cols: usize, rows: usize, limit: usize, bytes: &[u8]) -> VtEmulator {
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

pub(super) fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes).unwrap_or(bytes.len());
        bytes = &bytes[taken..];
    }
}

/// An emulator with `lines` short numbered lines, one per row, no wraps.
pub(crate) fn numbered_emulator(lines: usize) -> VtEmulator {
    let mut emulator = emulator(8, 2, 10_000, b"");
    for number in 0..lines {
        feed(&mut emulator, format!("{number:04}\r\n").as_bytes());
    }
    emulator
}

/// Every held line's number and text.
fn lines(em: &mut VtEmulator) -> Vec<(u64, String)> {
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
    let mut em = emulator(4, 2, 3, b"abcdefgh\r\nx\r\ny\r\nz\r\nw");
    assert_eq!(
        lines(&mut em),
        numbered(&[(1, "x"), (2, "y"), (3, "z"), (4, "w")])
    );
    // Narrowed, two lines take four rows of history and still count the two
    // they arrived in: the limit of two keeps both.
    let mut em = emulator(4, 2, 2, b"abcd\r\nefgh\r\ni\r\nj");
    em.resize(2, 2);
    assert_eq!(em.view().visible_start(), 4);
    assert_eq!(
        lines(&mut em),
        numbered(&[(0, "abcd"), (1, "efgh"), (2, "i"), (3, "j")])
    );
}

#[test]
fn lowering_the_limit_evicts_at_once() {
    let mut em = emulator(4, 2, 10, b"a\r\nb\r\nc\r\nd\r\ne");
    em.set_history_limit(1);
    assert_eq!(lines(&mut em), numbered(&[(2, "c"), (3, "d"), (4, "e")]));
    em.set_history_limit(0);
    assert_eq!(lines(&mut em), numbered(&[(3, "d"), (4, "e")]));
}

#[test]
fn raising_it_keeps_everything() {
    let mut em = emulator(4, 2, 2, b"a\r\nb\r\nc\r\nd\r\ne");
    assert_eq!(em.view().first(), LineNo(1));
    em.set_history_limit(100);
    assert_eq!(em.view().first(), LineNo(1), "nothing comes back");
    feed(&mut em, b"\r\nf\r\ng");
    let numbers: Vec<u64> = lines(&mut em).iter().map(|line| line.0).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6]);
}

#[test]
fn the_open_line_is_split_at_256_rows() {
    // A line of 300 rows: its first 256 go to the store as one line while
    // its rest is still on the screen, and the rest is the next number,
    // continuing it.
    let mut em = emulator(4, 2, 1000, "x".repeat(4 * 300).as_bytes());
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

const LAST_BLOCK: (u64, usize) = (9728, 256);

fn v_lines(short_lines: usize, x_count: usize) -> Vec<u8> {
    v_lines_after(short_lines, x_count, &[])
}

/// The same with the lines `between` the long one and `v00`.
fn v_lines_after(short_lines: usize, x_count: usize, between: &[&str]) -> Vec<u8> {
    let mut lines = Vec::with_capacity(short_lines + 1 + between.len() + 24);
    lines.push("FIRST".to_string());
    for number in 1..short_lines {
        lines.push(format!("line {number}"));
    }
    lines.push("x".repeat(x_count));
    lines.extend(between.iter().map(|line| line.to_string()));
    for v in 0..24 {
        lines.push(format!("v{v:02}"));
    }
    lines.join("\r\n").into_bytes()
}

fn v_input() -> Vec<u8> {
    v_lines(9983, 2720)
}

fn scan_counts(em: &mut VtEmulator) -> (bool, usize) {
    let (mut first, mut x) = (false, 0);
    em.scan(LineNo(0), Toward::Newer, |_, part| {
        let text = part.text();
        first |= text == "FIRST";
        x += text.bytes().filter(|&b| b == b'x').count();
        ControlFlow::Continue(())
    });
    (first, x)
}

fn spill_reserve(id: u64) -> Reserve {
    Reserve {
        session: 1828,
        generation: 1,
        id,
    }
}

fn packed_block(em: &mut VtEmulator, reserve: Reserve) -> SpillJob {
    let job = em.take_pack_job().expect("the newest closed block");
    em.install_packed(pack(&job));
    em.take_spill_job(reserve, 0).expect("the packed block")
}

fn packed_last_block(em: &mut VtEmulator, reserve: Reserve) -> SpillJob {
    let spill = packed_block(em, reserve);
    assert_eq!((spill.base(), spill.geometry().len()), LAST_BLOCK);
    spill
}

fn assert_last_block_after_growth(
    em: &mut VtEmulator,
    what: &str,
    x_count: usize,
    visible_start: usize,
) {
    let (first_present, actual_x) = scan_counts(em);
    assert_eq!(actual_x, x_count, "{what} x count after growth");
    let (cursor, post_first, post_visible, screen) = {
        let view = em.view();
        let screen: Vec<Row> = view
            .rows(view.visible_start()..view.held())
            .map(|shown| shown.row.into_owned())
            .collect();
        (
            (view.cursor().row, view.cursor().col),
            view.first().0,
            view.visible_start(),
            screen,
        )
    };
    let mut expected = vec!["x".repeat(80)];
    expected.extend((0..24).map(|v| format!("v{v:02}")));
    assert_eq!(texts(&screen), expected, "{what} screen after growth");
    assert_eq!(cursor, (24, 3), "{what} cursor after growth");
    assert_eq!(post_first, 0, "{what} first after growth");
    assert!(first_present, "{what} FIRST after growth");
    assert_eq!(
        post_visible, visible_start,
        "{what} visible_start after growth"
    );
}

#[test]
fn the_last_block_reads_the_same_closed_packed_and_recorded() {
    let bytes = v_input();

    // The closed branch cannot be packed without changing its state; an
    // identical probe confirms the newest closed block's range through the
    // shape of its packed body's spill.
    let mut probe = emulator(160, 24, 10_000, &bytes);
    let spill = packed_last_block(&mut probe, spill_reserve(1));
    assert_eq!(probe.cancel_spill(spill), Finished::Cancelled);

    #[derive(Clone, Copy, Debug)]
    enum State {
        Closed,
        Packed,
        Recorded,
    }
    for (index, state) in [State::Closed, State::Packed, State::Recorded]
        .into_iter()
        .enumerate()
    {
        let mut em = emulator(160, 24, 10_000, &bytes);
        let id = 10 + index as u64 * 10;
        match state {
            State::Closed => {
                assert!(
                    em.take_spill_job(spill_reserve(id), 0).is_none(),
                    "the closed branch has no packed block"
                );
            }
            State::Packed => {
                let spill = packed_last_block(&mut em, spill_reserve(id));
                assert_eq!(em.cancel_spill(spill), Finished::Cancelled);
            }
            State::Recorded => {
                let spill = packed_last_block(&mut em, spill_reserve(id));
                let prepared = prepare_spill(&spill).expect("prepared spill");
                let receipt = prepared.confirm();
                assert_eq!(em.finish_spill(receipt), Finished::Accepted);
                assert!(
                    em.take_spill_job(spill_reserve(id + 1), 0).is_none(),
                    "the recorded block is not spillable"
                );
            }
        }

        assert_eq!(em.view().first(), LineNo(0), "{state:?} before shrink");
        assert!(scan_counts(&mut em).0, "{state:?} FIRST before shrink");
        assert_eq!(em.view().visible_start(), 10_000, "{state:?} before shrink");

        em.resize(80, 24);
        assert_eq!(em.view().first(), LineNo(0), "{state:?} after shrink");
        assert!(scan_counts(&mut em).0, "{state:?} FIRST after shrink");
        assert_eq!(em.view().visible_start(), 10_017, "{state:?} after shrink");

        em.resize(80, 25);
        assert_last_block_after_growth(&mut em, &format!("{state:?}"), 2720, 10_016);
    }
}

#[test]
fn the_last_block_grows_cold_without_prior_reads() {
    let bytes = v_input();

    #[derive(Clone, Copy, Debug)]
    enum State {
        Packed,
        Recorded,
    }
    for (index, state) in [State::Packed, State::Recorded].into_iter().enumerate() {
        let mut em = emulator(160, 24, 10_000, &bytes);
        let id = 40 + index as u64 * 10;
        match state {
            State::Packed => {
                let spill = packed_last_block(&mut em, spill_reserve(id));
                assert_eq!(em.cancel_spill(spill), Finished::Cancelled);
            }
            State::Recorded => {
                let spill = packed_last_block(&mut em, spill_reserve(id));
                let prepared = prepare_spill(&spill).expect("prepared spill");
                let receipt = prepared.confirm();
                assert_eq!(em.finish_spill(receipt), Finished::Accepted);
                assert!(em.take_spill_job(spill_reserve(id + 1), 0).is_none());
            }
        }

        em.resize(80, 24);
        em.resize(80, 25);
        assert_last_block_after_growth(&mut em, &format!("{state:?} cold"), 2720, 10_016);
    }
}

/// How the block that holds the long line is kept.
#[derive(Clone, Copy, Debug)]
enum Kept {
    Closed,
    Packed,
    Recorded,
}

/// 160×24 over a full history that ends in `x` 2720 times, 17 rows, then
/// the lines `between` it and `v00`; the saved cursor is on `v05`.
fn full_history(kept: Kept, between: &[&str]) -> VtEmulator {
    let bytes = v_lines_after(9983 - between.len(), 2720, between);
    let mut em = emulator(160, 24, 10_000, &bytes);
    feed(&mut em, b"\x1b[6;3H\x1b7\x1b[24;4H");
    match kept {
        Kept::Closed => {}
        Kept::Packed => {
            let spill = packed_last_block(&mut em, spill_reserve(70));
            assert_eq!(em.cancel_spill(spill), Finished::Cancelled);
        }
        Kept::Recorded => {
            let spill = packed_last_block(&mut em, spill_reserve(71));
            let receipt = prepare_spill(&spill).expect("prepared spill").confirm();
            assert_eq!(em.finish_spill(receipt), Finished::Accepted);
        }
    }
    em.resize(80, 24);
    em
}

/// Each line with an `x` in it: its number and its text.
fn x_lines(em: &mut VtEmulator) -> Vec<(u64, String)> {
    lines(em)
        .into_iter()
        .filter(|(_, text)| text.contains('x'))
        .collect()
}

/// The number of the line `v00` is on.
fn v00(em: &VtEmulator) -> u64 {
    let view = em.view();
    let start = view.visible_start();
    let mut rows = view.rows(start..view.held());
    rows.find(|shown| texts(&[shown.row.clone().into_owned()]) == ["v00"])
        .map(|shown| shown.id.line.0)
        .expect("v00 is on the screen")
}

#[test]
fn a_height_that_comes_back_gives_the_long_line_its_tail_and_the_numbers_theirs() {
    const CYCLES: [&[usize]; 3] = [&[25, 24], &[26, 24], &[25, 26, 25, 24]];
    for kept in [Kept::Closed, Kept::Packed, Kept::Recorded] {
        let betweens: [&[&str]; 2] = [&[], &["short"]];
        for between in betweens {
            let mut em = full_history(kept, between);
            // Rows the screen gains come from below the long line first.
            let long = 9983 - between.len() as u64;
            let whole = (long, "x".repeat(2720));
            assert_eq!(v00(&em), 9984);
            assert_eq!(em.view().visible_start(), 10_017);

            for height in CYCLES.concat() {
                let what = format!("{kept:?}, {between:?} between, {height} rows");
                em.resize(80, height);
                assert_eq!(em.check(0), Ok(0), "{what}: no line left");
                let gained = height - 24;
                let below = gained.min(between.len());
                let tail = gained - below;
                let view = em.view();
                assert_eq!(view.first(), LineNo(0), "{what}");
                assert_eq!(view.visible_start(), 10_017 - gained, "{what}");
                assert_eq!((view.cursor().row, view.cursor().col), (height - 1, 3));
                let screen: Vec<Row> = view
                    .rows(view.visible_start()..view.held())
                    .map(|shown| shown.row.into_owned())
                    .collect();
                let mut expected = vec!["x".repeat(80); tail];
                let short = &between[between.len() - below..];
                expected.extend(short.iter().map(|line| line.to_string()));
                expected.extend((0..24).map(|v| format!("v{v:02}")));
                assert_eq!(texts(&screen), expected, "{what}");
                assert_eq!(scan_counts(&mut em), (true, 2720), "{what}");
                // The tail on the screen is a line of its own, numbered past
                // every line the history held.
                let after_tail = 9985 + between.len() as u64;
                assert_eq!(
                    v00(&em),
                    if tail == 0 { 9984 } else { after_tail },
                    "{what}"
                );
                if tail == 0 {
                    assert_eq!(x_lines(&mut em).as_slice(), std::slice::from_ref(&whole), "{what}: one line");
                }
            }

            feed(&mut em, b"\x1b8");
            let cursor = em.view().cursor();
            assert_eq!((cursor.row, cursor.col), (5, 2), "saved on v05");
            feed(&mut em, b"\x1b[24;4H");
            em.resize(160, 24);
            assert_eq!(em.check(0), Ok(0), "no line left at the first width");
            assert_eq!(em.view().visible_start(), 10_000);
            assert_eq!(x_lines(&mut em), [whole]);
        }
    }
}

#[test]
fn a_long_line_whole_again_counts_the_rows_it_arrived_in_through_the_next_resize() {
    let mut em = full_history(Kept::Closed, &[]);
    em.resize(80, 26);
    em.resize(80, 24);
    // Taken off the store whole and laid out again, it takes 28 rows.
    feed(&mut em, b"\x1b[H");
    em.resize(100, 30);
    assert_eq!(em.check(0), Ok(0), "no line left");
    assert_eq!(x_lines(&mut em), [(9983, "x".repeat(2720))]);
}

#[test]
fn a_changed_tail_of_the_long_line_keeps_its_change_beside_it() {
    let bold = |cell: &Cell| cell.flags().contains(CellFlags::BOLD);
    // The changed row of the two on the screen, and what is written there.
    for (row, written, letter) in [(2, "Y", 'Y'), (1, "Y", 'Y'), (2, "\x1b[1mx\x1b[m", 'x')] {
        let what = format!("{written:?} on row {row}");
        let mut em = full_history(Kept::Closed, &[]);
        em.resize(80, 26);
        feed(
            &mut em,
            format!("\x1b[{row};10H{written}\x1b[26;4H").as_bytes(),
        );

        em.resize(80, 25);
        assert_eq!(em.check(0), Ok(0), "{what}: no line left yet");
        em.resize(80, 24);
        // The changed tail is a line of its own, and its row more is paid.
        assert_eq!(em.check(0), Ok(1), "{what}: one old line left");
        assert_eq!(em.view().visible_start(), 10_016, "{what}");
        assert_eq!(v00(&em), 9985, "{what}");
        let kept = if row == 2 { 2640 } else { 2560 };
        let mut tail = "x".repeat(2720 - kept);
        tail.replace_range(9..10, &letter.to_string());
        assert_eq!(
            x_lines(&mut em),
            [(9983, "x".repeat(kept)), (9984, tail)],
            "{what}"
        );
        let view = em.view();
        let at = 10_016 - (2720 - kept) / 80;
        let changed = view.rows(at..at + 1).next().expect("the changed row").row;
        let cell = &changed.cells()[9];
        assert_eq!((cell.base(), bold(cell)), (letter, letter == 'x'), "{what}");
    }

    // The same letter written again changes nothing.
    let mut em = full_history(Kept::Closed, &[]);
    em.resize(80, 26);
    feed(&mut em, b"\x1b[2;10Hx\x1b[26;4H");
    em.resize(80, 25);
    em.resize(80, 24);
    assert_eq!(em.check(0), Ok(0), "no line left");
    assert_eq!(x_lines(&mut em), [(9983, "x".repeat(2720))]);
}

#[test]
fn output_that_moves_the_tail_above_the_screen_drops_no_old_line_for_it() {
    let mut em = full_history(Kept::Closed, &[]);
    em.resize(80, 26);
    // One row of the tail leaves the screen: it takes the place in the limit
    // that the long line's part in the history does not.
    feed(&mut em, b"\r\n");
    assert_eq!(em.check(0), Ok(0), "no line left");
    assert_eq!(scan_counts(&mut em), (true, 2720));

    // The other leaves by the height: both come back at once.
    em.resize(80, 25);
    assert_eq!(em.check(0), Ok(0), "no line left");
    assert_eq!(em.view().visible_start(), 10_017);
    assert_eq!(v00(&em), 9984);
    assert_eq!(x_lines(&mut em), [(9983, "x".repeat(2720))]);
}

/// `cols`×24 over a full history that ends in `x` `count` times and the
/// lines `below` them, each of these in one row there. The screen is laid out
/// at 80 now, and the saved cursor is on `v05`.
fn full_history_from(cols: usize, count: usize, below: &[&str]) -> VtEmulator {
    let short = 10_000 - count.div_ceil(cols) - below.len();
    let mut em = emulator(cols, 24, 10_000, &v_lines_after(short, count, below));
    feed(&mut em, b"\x1b[6;3H\x1b7\x1b[24;4H");
    assert_eq!(em.view().visible_start(), 10_000, "the history is full");
    em.resize(80, 24);
    assert_eq!(em.check(0), Ok(0));
    assert_eq!(v00(&em), (short + 1 + below.len()) as u64);
    em
}

/// The same from 160 columns with 100 `x`: they and the lines `below` past 80
/// columns take two rows at 80, and `v00` is line 10 000.
fn full_history_of(below: &[&str]) -> VtEmulator {
    let em = full_history_from(160, 100, below);
    let long = 1 + below.iter().filter(|line| line.len() > 80).count();
    assert_eq!(em.view().visible_start(), 10_000 + long, "two each");
    assert_eq!(v00(&em), 10_000);
    em
}

/// How many rows the newest `count` lines of the history take, the ones
/// before them one each.
fn newest_rows(em: &VtEmulator, count: usize) -> usize {
    em.view().visible_start() + count - v00(em) as usize
}

/// The newest `count` lines of the history.
fn newest(em: &mut VtEmulator, count: u64) -> Vec<(u64, String)> {
    let first = v00(em) - count;
    let mut held = lines(em);
    held.retain(|&(line, _)| (first..first + count).contains(&line));
    held
}

/// Two lines of wide characters, each in one row of 160 columns and in two of
/// 80: the first row full, and one with a gap where the next character did
/// not fit.
fn wide_lines() -> [String; 2] {
    ["界".repeat(50), format!("a{}", "界".repeat(50))]
}

#[test]
fn a_line_of_wide_characters_partly_on_the_screen_drops_no_old_line() {
    for line in wide_lines() {
        let mut em = full_history_from(160, 1, &[&line]);
        for way in [&[25, 24][..], &[25, 26, 24]].repeat(2) {
            for &height in way {
                em.resize(80, height);
                assert_eq!(em.check(0), Ok(0), "{way:?} at {height}: no line left");
            }
            assert_eq!(v00(&em), 10_000, "{way:?}");
            assert_eq!(em.view().visible_start(), 10_001, "{way:?}");
            assert_eq!(newest(&mut em, 1), [(9999, line.clone())], "{way:?}");
            assert_eq!(lines(&mut em)[0], (0, "FIRST".to_string()), "{way:?}");
        }
    }
}

/// The line takes two rows of 160 columns and three of 80, and leaves a gap
/// before its linked part at both widths: the link is on the gap too.
#[test]
fn a_linked_gap_that_comes_back_unchanged_drops_no_old_line() {
    let before = format!("{}a{}", "界".repeat(40), "界".repeat(39));
    let linked = "界".repeat(40);
    let line = format!("{before}\x1b]8;;http://a\x07{linked}\x1b]8;;\x07");
    let mut em = emulator(160, 24, 10_000, &v_lines_after(9997, 1, &[&line]));
    assert_eq!(em.view().visible_start(), 10_000, "the history is full");
    em.resize(80, 24);
    for way in [&[26, 24][..], &[25, 26, 25, 24]].repeat(2) {
        for &height in way {
            em.resize(80, height);
            assert_eq!(em.check(0), Ok(0), "{way:?} at {height}: no line left");
        }
        assert_eq!(v00(&em), 9999, "{way:?}");
        assert_eq!(em.view().visible_start(), 10_001, "{way:?}");
        let text = format!("{before}{linked}");
        assert_eq!(newest(&mut em, 1), [(9998, text)], "{way:?}");
    }
}

#[test]
fn a_changed_tail_of_wide_characters_keeps_its_change_beside_its_line() {
    for (line, kept) in wide_lines().into_iter().zip([40, 39]) {
        let mut em = full_history_from(160, 1, &[&line]);
        em.resize(80, 25);
        // Half of the tail's first character goes, and the rest with it.
        feed(&mut em, b"\x1b[1;2H\x1b[X\x1b[25;4H");
        em.resize(80, 24);
        assert_eq!(em.check(0), Ok(1), "one old line left");
        assert_eq!(v00(&em), 10_001);
        let head: String = line.chars().take_while(|&c| c == 'a').collect();
        let tail = 50 - kept - 1;
        assert_eq!(
            newest(&mut em, 2),
            [
                (9999, head + &"界".repeat(kept)),
                (10_000, format!("  {}", "界".repeat(tail))),
            ]
        );
    }
}

#[test]
fn a_line_of_wide_characters_cut_by_the_height_is_whole_at_another_width() {
    for line in wide_lines() {
        let mut em = full_history_from(160, 1, &[&line]);
        em.resize(80, 25);
        em.resize(100, 25);
        assert_eq!(em.check(0), Ok(0), "no line left");
        let mut held = lines(&mut em);
        held.retain(|(_, text)| text.contains('界'));
        let texts: Vec<_> = held.into_iter().map(|(_, text)| text).collect();
        assert_eq!(texts, [line]);
    }
}

#[test]
fn whole_lines_a_taller_screen_took_count_the_same_once_the_height_comes_back() {
    let (y, wide) = ("y".repeat(100), "中".repeat(45));
    let red = format!("\x1b[31m{}\x1b[m", "z".repeat(100));
    let [even, gapped] = wide_lines();
    // The last two are of three rows that count one, and of four that count
    // two.
    let cases: [(usize, usize, &[&str]); 10] = [
        (160, 100, &[]),
        (160, 100, &["short"]),
        (160, 100, &[&y, "short"]),
        (160, 100, &[&y, &y]),
        (160, 100, &[&y, &red]),
        (160, 100, &[&wide, &red]),
        (160, 100, &[&even]),
        (160, 100, &[&gapped]),
        (240, 200, &[]),
        (160, 300, &["short"]),
    ];
    for (cols, x_count, below) in cases {
        let mut em = full_history_from(cols, x_count, below);
        let count = 1 + below.len();
        let before = newest(&mut em, count as u64);
        let (start, number) = (em.view().visible_start(), v00(&em));
        let (low, high) = (24, 24 + newest_rows(&em, count));
        // At once, then down row by row.
        let mut heights = vec![high, low, high];
        heights.extend((low..high).rev());
        // Up row by row, then both ways down, and from within a line.
        heights.extend(low + 1..=high);
        heights.extend((low..high).rev());
        heights.extend(low + 1..=high);
        heights.extend([low, low + 1, high, low]);
        heights.extend([low + 1, low + 2, low + 1, low + 2, low]);
        heights.extend([low + 1, low]);
        let (mut last, mut whole) = (low, true);
        for (step, height) in heights.into_iter().enumerate() {
            let what = format!("{x_count} x, {below:?} below, step {step}, {height} rows");
            em.resize(80, height);
            assert_eq!(em.check(0), Ok(0), "{what}: no line left");
            let view = em.view();
            assert_eq!(view.visible_start(), start + low - height, "{what}");
            assert_eq!((view.cursor().row, view.cursor().col), (height - 1, 3));
            // On the way up a line's tail may be on the screen without its
            // head. All of them have their numbers once none is, and keep
            // them on the way down.
            whole = [low, high].contains(&height) || whole && height < last;
            if whole {
                assert_eq!(v00(&em), number, "{what}");
            }
            if height == low {
                assert_eq!(newest(&mut em, count as u64), before, "{what}");
            }
            last = height;
        }
        feed(&mut em, b"\x1b8");
        let cursor = em.view().cursor();
        assert_eq!((cursor.row, cursor.col), (5, 2), "saved on v05");
        feed(&mut em, b"\x1b[24;4H");
        em.resize(cols, 24);
        assert_eq!(em.check(0), Ok(0), "no line left at the first width");
        assert_eq!(em.view().visible_start(), 10_000);
    }
}

#[test]
fn a_styled_tail_that_comes_back_unchanged_drops_no_old_line() {
    let z = "z".repeat(100);
    // The line as it is printed, and what each of its cells is to keep.
    type KeepsStyle = fn(&Cell) -> bool;
    let cases: [(String, KeepsStyle); 2] = [
        (format!("\x1b[31m{z}\x1b[m"), |cell| {
            cell.fg() == TermColor::Indexed(1)
        }),
        (format!("\x1b]8;;http://a\x07{z}\x1b]8;;\x07"), |cell| {
            cell.hyperlink() == Some("http://a")
        }),
    ];
    for (line, keeps) in cases {
        let mut em = full_history_from(160, 1, &[&line]);
        let kept = |em: &VtEmulator| {
            let view = em.view();
            let ids: Vec<_> = view.rows(9999..10_001).map(|shown| shown.id).collect();
            let whole = |id| {
                let row = view.row_of(id, usize::MAX).expect("in memory");
                row.expect("a held row")
            };
            ids.into_iter()
                .flat_map(|id| whole(id).row.cells().to_vec())
                .filter(keeps)
                .count()
        };
        assert_eq!(kept(&em), 100, "{line:?}");
        for cycle in 0..2 {
            let what = format!("{line:?}, cycle {cycle}");
            em.resize(80, 25);
            assert_eq!(em.check(0), Ok(0), "{what}: no line left");
            em.resize(80, 24);
            assert_eq!(em.check(0), Ok(0), "{what}: no line left");
            assert_eq!(v00(&em), 10_000, "{what}");
            assert_eq!(em.view().visible_start(), 10_001, "{what}");
            assert_eq!(newest(&mut em, 1), [(9999, z.clone())], "{what}");
            assert_eq!(kept(&em), 100, "{what}");
        }
    }
}

#[test]
fn a_whole_line_taken_before_or_with_the_tail_of_the_one_above_counts_the_same_too() {
    let y = "y".repeat(100);
    let mut em = full_history_of(&[&y]);
    // `y` whole: with the tail of `x`, before it, and as a head that its own
    // tail came before.
    let ways: [&[usize]; 4] = [&[27], &[26, 27], &[25, 27], &[25, 26, 27]];
    for way in ways.into_iter().chain(ways) {
        for &height in way {
            em.resize(80, height);
            assert_eq!(em.check(0), Ok(0), "{way:?} at {height}: no line left");
            // A tail is a line of its own, numbered past those held before.
            let number = [10_001, 10_000, 10_002][height - 25];
            assert_eq!(v00(&em), number, "{way:?} at {height}");
        }
        em.resize(80, 24);
        assert_eq!(em.check(0), Ok(0), "{way:?}: no line left");
        assert_eq!(v00(&em), 10_000, "{way:?}");
        assert_eq!(
            newest(&mut em, 2),
            [(9998, "x".repeat(100)), (9999, y.clone())],
            "{way:?}"
        );
    }
}

#[test]
fn a_whole_line_changed_on_the_screen_keeps_its_change_and_counts_its_rows() {
    let bold = |cell: &Cell| cell.flags().contains(CellFlags::BOLD);
    let writes = [("Y", 'Y', 1), ("\x1b[1mx\x1b[m", 'x', 1), ("x", 'x', 0)];
    // The line's last row is changed with all of it on the screen, or before
    // its head joins it there.
    for (at, (written, letter, lost)) in [26, 25].into_iter().flat_map(|at| writes.map(|w| (at, w)))
    {
        let what = format!("{written:?} at {at} rows");
        let mut em = full_history_of(&[]);
        em.resize(80, at);
        let row = at - 24;
        feed(
            &mut em,
            format!("\x1b[{row};5H{written}\x1b[{at};4H").as_bytes(),
        );
        em.resize(80, 26);
        em.resize(80, 24);
        assert_eq!(em.check(0), Ok(lost), "{what}: old lines that left");
        assert_eq!(v00(&em), 10_000, "{what}");
        let mut text = "x".repeat(100);
        text.replace_range(84..85, &letter.to_string());
        assert_eq!(newest(&mut em, 1), [(9999, text)], "{what}");
        let view = em.view();
        let at = view.visible_start() - 1;
        let changed = view.rows(at..at + 1).next().expect("its last row").row;
        let cell = &changed.cells()[4];
        assert_eq!(
            (cell.base(), bold(cell)),
            (letter, written.len() > 1),
            "{what}"
        );
    }
}

#[test]
fn a_head_whose_tail_is_no_longer_below_it_is_a_line_of_its_own() {
    // 240 `x` arrived in two rows; the first of them is what the head took.
    let mut em = emulator(160, 24, 10_000, &v_lines_after(9998, 240, &[]));
    em.resize(80, 24);
    em.resize(80, 25);
    assert_eq!(em.check(0), Ok(0));
    // A blank row opens above the tail, and `v23` leaves the screen.
    feed(&mut em, b"\x1b[H\x1b[L\x1b[25;1H");
    em.resize(80, 27);
    assert_eq!(em.check(0), Ok(0), "no line left");
    em.resize(80, 24);
    // The head counts one row and the blank one does: they fill the place of
    // the two the whole line took. The tail stands on the screen's first row.
    assert_eq!(em.check(0), Ok(0), "no line left yet");
    em.resize(80, 23);
    // The tail counts one row more, as a line of its own.
    assert_eq!(em.check(0), Ok(1), "one old line left");
    assert!(x_lines(&mut em).contains(&(9998, "x".repeat(160))));
}

#[test]
fn whole_lines_that_output_sends_back_count_what_they_did_before() {
    let y = "y".repeat(100);
    let red = |count| format!("\x1b[31m{}\x1b[m", "z".repeat(count));
    let (red, long_red) = (red(100), red(200));
    let cases: [(usize, usize, &[&str]); 6] = [
        (160, 100, &[]),
        (160, 100, &[&y]),
        (160, 100, &[&red]),
        (240, 200, &[]),
        (240, 200, &[&long_red]),
        (160, 300, &[]),
    ];
    for (cols, x_count, below) in cases {
        let what = format!("{x_count} x, {below:?} below");
        let mut em = full_history_from(cols, x_count, below);
        let count = 1 + below.len();
        let before = newest(&mut em, count as u64);
        let rows = newest_rows(&em, count);
        em.resize(80, 24 + rows);
        for fed in 1..=rows {
            feed(&mut em, b"\r\n");
            assert_eq!(em.check(0), Ok(0), "{what}, {fed} rows: no line left");
        }
        assert_eq!(newest(&mut em, count as u64), before, "{what}");
        assert!(scan_counts(&mut em).0, "{what}: FIRST is held");
        // Every row after them takes the place of an old line.
        for lost in 1..=3 {
            feed(&mut em, b"\r\n");
            assert_eq!(em.check(0), Ok(lost), "{what}, {lost} rows more");
        }
    }
}

#[test]
fn a_whole_line_changed_before_output_sends_it_back_counts_its_rows_once_it_left() {
    // 200 `x` came in one row and take three.
    for given_back in [false, true] {
        let mut em = full_history_from(240, 200, &[]);
        em.resize(80, 27);
        feed(&mut em, b"\x1b[3;5HY\x1b[27;4H\r\n\r\n");
        assert_eq!(em.check(0), Ok(0), "its last row may change yet");
        assert_eq!(em.view().visible_start(), 10_001, "all rows are held");
        let mut text = "x".repeat(200);
        let lost = if given_back {
            feed(&mut em, b"\x1b[1;5Hx\x1b[27;4H");
            0
        } else {
            text.replace_range(164..165, "Y");
            2
        };
        feed(&mut em, b"\r\n");
        assert_eq!(em.check(0), Ok(lost), "given back: {given_back}");
        assert_eq!(newest(&mut em, 1), [(9999, text)]);
        feed(&mut em, b"\r\n");
        assert_eq!(em.check(0), Ok(lost + 1), "given back: {given_back}");
    }

    // The changed line fills the history to the limit, and the one below it
    // counts nothing while all its rows are on the screen.
    let mut em = full_history_of(&[&"y".repeat(100)]);
    em.resize(80, 28);
    feed(&mut em, b"\x1b[2;5HY\x1b[28;4H\r\n\r\n");
    assert_eq!(em.check(0), Ok(0), "all of `y` is on the screen");
    assert!(scan_counts(&mut em).0, "FIRST is held");
    // Its first row counts one, and so does the whole of it.
    for what in ["its first row", "all of it"] {
        feed(&mut em, b"\r\n");
        assert_eq!(em.check(0), Ok(1), "{what} left the screen");
    }
}

#[test]
fn a_limit_below_what_the_open_line_counts_cuts_it_by_its_rows() {
    // 300 `x` came in two rows and take four, three of them above the
    // screen now.
    let opened = || {
        let mut em = full_history_from(160, 300, &[]);
        em.resize(80, 28);
        feed(&mut em, b"\r\n\r\n\r\n");
        assert_eq!(em.check(0), Ok(0));
        em
    };
    // Its count fits: only the older lines leave, and it is whole.
    let mut em = opened();
    em.set_history_limit(2);
    assert_eq!(em.check(0), Ok(9998));
    assert_eq!(em.view().visible_start(), 3);
    feed(&mut em, b"\r\n");
    assert_eq!(em.check(0), Ok(9998), "it left the screen");
    assert_eq!(x_lines(&mut em), [(9998, "x".repeat(300))]);

    // It does not: one row of three is left, and the line is another one.
    let mut em = opened();
    em.set_history_limit(1);
    assert_eq!(em.check(0), Ok(9998));
    assert_eq!(em.view().visible_start(), 1);
    assert_eq!(x_lines(&mut em), [(9998, "x".repeat(140))]);
    feed(&mut em, b"\r\n");
    assert_eq!(em.check(0), Ok(9999), "its two rows are over the limit");

    // What it counted is forgotten though the limit rises to it again. 400
    // `x` came in two rows and take five: one is cut, then one more, as
    // three above the screen count three.
    let mut em = full_history_from(240, 400, &[]);
    em.resize(80, 29);
    feed(&mut em, b"\r\n\r\n");
    em.set_history_limit(1);
    assert_eq!(em.view().visible_start(), 1);
    em.set_history_limit(2);
    feed(&mut em, b"\r\n\r\n");
    assert_eq!(em.check(0), Ok(9998));
    assert_eq!(em.view().visible_start(), 2);
    assert_eq!(x_lines(&mut em), [(9998, "x".repeat(240))]);
}

#[test]
fn a_line_taken_that_repeats_make_longer_keeps_the_limit_s_rows() {
    let mut em = emulator(12, 2, 5, b"abcdefghijkl\r\ne0\r\ne1");
    em.resize(4, 2);
    em.resize(4, 5);
    assert_eq!(em.view().visible_start(), 0, "all of it is on the screen");
    // It goes on over the lines below, far past the screen and the limit.
    feed(&mut em, b"\x1b[3;4Hx\x1b[9999b");
    assert_eq!(em.check(0), Ok(0));
    let view = em.view();
    assert_eq!(view.visible_start(), 5);
    let above: Vec<Row> = view
        .rows(0..5)
        .map(|shown| shown.row.into_owned())
        .collect();
    assert_eq!(texts(&above), ["xxxx"; 5]);
}

/// The sequence of VT calls `draw` makes on the Follow/Bottom path, with
/// no feeder or UI: a view at width 7 reads the last 3 or 2 rows of one
/// packed closed block once cold and once warm.
#[test]
fn follow_bottom_vt_calls_measure_a_repeated_view_at_another_width() {
    let mut input = String::new();
    for number in 0..255 {
        input.push_str(&format!("{number:04}\r\n"));
    }
    input.push_str("ab中cd\r\nv0\r\nv1");
    let input = input.into_bytes();

    struct Measured {
        seat_held: usize,
        top: RowId,
        visible: Option<(LineNo, LineNo)>,
        rows: Vec<(RowId, Row)>,
        deltas: [usize; 3],
    }

    fn measure(em: &mut VtEmulator, view_rows: usize) -> Measured {
        let width = 7;
        let before = unpack_count();
        let seat_held = em.view_at(width).held();
        let top = {
            let view = em.view_at(width);
            let start = view.held().saturating_sub(view_rows);
            view.rows(start..start + 1)
                .next()
                .expect("the bottom of the held rows has a row")
                .id
        };
        let before_show = unpack_count();
        em.show(1, width, top, view_rows);
        let after_show = unpack_count();

        let before_reads = unpack_count();
        let visible = {
            let view = em.view_at(width);
            let start = view.index_of(top).min(view.held());
            let first = view
                .rows(start..(start + 1).min(view.held()))
                .next()
                .map(|row| row.id.line);
            let last = view
                .rows(start + view_rows.saturating_sub(1)..(start + view_rows).min(view.held()))
                .last()
                .map(|row| row.id.line);
            first.zip(last)
        };
        let rows = {
            let view = em.view_at(width);
            let held = view.held();
            let start = held.saturating_sub(view_rows);
            view.rows(start..held)
                .map(|row| (row.id, row.row.into_owned()))
                .collect()
        };
        let after_reads = unpack_count();
        Measured {
            seat_held,
            top,
            visible,
            rows,
            deltas: [
                before_show - before,
                after_show - before_show,
                after_reads - before_reads,
            ],
        }
    }

    for view_rows in [3_usize, 2_usize] {
        let mut em = emulator(8, 2, 10_000, &input);
        let spill = packed_block(&mut em, spill_reserve(1));
        assert_eq!((spill.base(), spill.geometry().len()), (0, BLOCK_LINES));
        assert_eq!(
            spill
                .geometry()
                .iter()
                .filter(|line| line.has_unit())
                .count(),
            1,
            "the closed block has one line with a unit"
        );
        assert_eq!(em.cancel_spill(spill), Finished::Cancelled);

        let cold = measure(&mut em, view_rows);
        let warm = measure(&mut em, view_rows);
        // The cold deltas are measurements, not expectations; only a
        // repeated show of the same window must unpack no body.
        let _cold_deltas = cold.deltas;

        let (want_ids, want_texts, want_top, want_visible) = if view_rows == 3 {
            (
                [(255_u64, 0_u32), (256, 0), (257, 0)].to_vec(),
                vec!["ab中cd".to_string(), "v0".to_string(), "v1".to_string()],
                RowId {
                    line: LineNo(255),
                    sub: 0,
                },
                Some((LineNo(255), LineNo(257))),
            )
        } else {
            (
                [(256_u64, 0_u32), (257, 0)].to_vec(),
                vec!["v0".to_string(), "v1".to_string()],
                RowId {
                    line: LineNo(256),
                    sub: 0,
                },
                Some((LineNo(256), LineNo(257))),
            )
        };
        for (what, measured) in [("cold", &cold), ("warm", &warm)] {
            assert_eq!(measured.seat_held, 258, "{what}: held rows");
            assert_eq!(measured.top, want_top, "{what}: top row");
            assert_eq!(measured.visible, want_visible, "{what}: visible lines");
            let ids: Vec<(u64, u32)> = measured
                .rows
                .iter()
                .map(|(id, _)| (id.line.0, id.sub))
                .collect();
            assert_eq!(ids, want_ids, "{what}: shown row numbers");
            let shown: Vec<Row> = measured.rows.iter().map(|(_, row)| row.clone()).collect();
            assert_eq!(texts(&shown), want_texts, "{what}: shown row texts");
            assert_eq!(
                measured.rows.first().map(|(id, _)| *id),
                Some(want_top),
                "{what}: top row is the first shown"
            );
        }
        assert_eq!(
            warm.deltas,
            [0, 0, 0],
            "repeating the same window at width 7 unpacks no body"
        );
    }
}

#[test]
fn a_whole_last_line_and_part_of_the_closed_predecessor_keep_their_order() {
    let mut input = Vec::new();
    for number in 0..254 {
        input.extend_from_slice(format!("{number:04}\r\n").as_bytes());
    }
    input.extend_from_slice(b"abcdefghij\r\n");
    input.extend_from_slice(b"2555\r\ns0\r\ns1");
    let mut em = emulator(4, 2, 1000, &input);
    feed(&mut em, b"\x1b[1;2H\x1b7\x1b[2;3H");
    assert_eq!((em.view().cursor().row, em.view().cursor().col), (1, 2));

    em.resize(4, 4);

    let view = em.view();
    let start = view.visible_start();
    let ids: Vec<(u64, u32)> = view
        .rows(start..view.held())
        .map(|shown| (shown.id.line.0, shown.id.sub))
        .collect();
    assert_eq!(ids, [(256, 0), (257, 0), (258, 0), (259, 0)]);
    let rows: Vec<Row> = view
        .rows(start..view.held())
        .map(|shown| shown.row.into_owned())
        .collect();
    assert_eq!(texts(&rows), ["ij", "2555", "s0", "s1"]);
    assert_eq!((view.cursor().row, view.cursor().col), (3, 2));
    assert_eq!(start, 256);

    feed(&mut em, b"\x1b8");
    assert_eq!((em.view().cursor().row, em.view().cursor().col), (2, 1));
}

#[test]
fn growing_height_keeps_first_and_the_open_blocks_x_run() {
    let short_lines = 9990;
    let x_count = 1600;
    let bytes = v_lines(short_lines, x_count);
    let mut em = emulator(160, 24, 10_000, &bytes);
    let first = em.check(0).expect("the initial emulator invariants hold");
    assert_eq!(first, 0);
    assert_eq!(em.view().first(), LineNo(0));
    assert_eq!(em.view().visible_start(), 10_000);

    em.resize(80, 24);
    let first = em
        .check(first)
        .expect("the emulator invariants hold after the width shrink");
    assert_eq!(em.view().first(), LineNo(0));
    assert_eq!(em.view().visible_start(), 10_010);
    let visible_first = {
        let view = em.view();
        view.rows(view.visible_start()..view.visible_start() + 1)
            .next()
            .expect("the screen has a first row")
            .id
            .line
    };
    assert_eq!(
        visible_first,
        LineNo(9_991),
        "9991 stored lines end before v00"
    );
    assert_ne!(
        visible_first.0 % BLOCK_LINES as u64,
        0,
        "the observed v00 number must leave the newest history block open; adjust the scenario if BLOCK_LINES changes"
    );

    em.resize(80, 25);
    assert_last_block_after_growth(&mut em, "A", 1600, 10_009);
    let first = em
        .check(first)
        .expect("the emulator invariants hold after height growth");
    assert_eq!(first, 0);

    feed(&mut em, b"\r\nz");
    let _first = em
        .check(first)
        .expect("the emulator invariants hold after further output");
    assert_eq!(
        scan_counts(&mut em).1,
        1600,
        "the total x count survives further output without loss or repeat"
    );
}

#[test]
fn growing_height_keeps_first_until_the_third_crlf_evicts_one_old_line() {
    let mut input = String::from("FIRST");
    for number in 1..9997 {
        input.push_str(&format!("\r\n{number:04}"));
    }
    input.push_str("\r\n");
    input.push_str(&"x".repeat(20));
    input.push_str("\r\nv0\r\nv1");
    let mut em = emulator(8, 2, 10_000, input.as_bytes());
    let first = em.check(0).expect("the initial emulator invariants hold");
    assert_eq!(first, 0);
    assert_eq!(
        em.view().visible_start(),
        10_000,
        "the history depth is full"
    );
    assert_eq!(scan_counts(&mut em), (true, 20));

    em.resize(8, 4);
    let first = em
        .check(first)
        .expect("the emulator invariants hold after height growth");
    assert_eq!(first, 0);
    let (cursor, screen) = {
        let view = em.view();
        let screen: Vec<Row> = view
            .rows(view.visible_start()..view.held())
            .map(|shown| shown.row.into_owned())
            .collect();
        (view.cursor(), screen)
    };
    assert_eq!(texts(&screen), ["xxxxxxxx", "xxxx", "v0", "v1"]);
    assert_eq!((cursor.row, cursor.col), (3, 2), "the cursor is at v1");
    assert_eq!(scan_counts(&mut em), (true, 20));

    feed(&mut em, b"\r\n");
    let first = em
        .check(first)
        .expect("the emulator invariants hold after the first CRLF");
    assert_eq!(first, 0, "the first CRLF keeps the first line at 0");
    assert_eq!(em.view().first(), LineNo(0));
    assert_eq!(
        scan_counts(&mut em),
        (true, 20),
        "FIRST and all 20 x after the first CRLF"
    );

    feed(&mut em, b"\r\n");
    let first = em
        .check(first)
        .expect("the emulator invariants hold after the second CRLF");
    assert_eq!(first, 0, "the second CRLF keeps the first line at 0");
    assert_eq!(em.view().first(), LineNo(0));
    assert_eq!(
        scan_counts(&mut em),
        (true, 20),
        "FIRST and all 20 x after the second CRLF"
    );

    feed(&mut em, b"\r\n");
    let first = em
        .check(first)
        .expect("the emulator invariants hold after the third CRLF");
    assert_eq!(first, 1, "the third CRLF evicts exactly one old line");
    assert_eq!(em.view().first(), LineNo(1));
    assert_eq!(
        scan_counts(&mut em),
        (false, 20),
        "FIRST left and all 20 x remain without duplicates"
    );
}

#[test]
fn widening_keeps_a_tall_closed_history_line_whole() {
    assert_eq!(
        BLOCK_LINES, 256,
        "the widening scenario stores 256 history lines; update its input and expectations if BLOCK_LINES changes"
    );
    let long = "ABCDEFGHIJKLMNOPQRST";
    let mut input = String::new();
    for number in 0..255 {
        input.push_str(&format!("{number:04}\r\n"));
    }
    input.push_str(long);
    input.push_str("\r\naaaaaaaa\r\nb");
    let bytes = input.into_bytes();
    let mut em = emulator(4, 3, 100_000, &bytes);

    let view = em.view();
    assert_eq!(view.first(), LineNo(0));
    assert_eq!(
        view.visible_start(),
        260,
        "256 lines fill the history block"
    );
    assert_eq!(view.held(), 263);
    assert_eq!(
        view.index_of(RowId {
            line: LineNo(255),
            sub: 4
        }),
        259,
        "the long line is the last stored line"
    );

    em.resize(8, 3);
    let view = em.view();
    assert_eq!(
        view.visible_start(),
        257,
        "the shortage pulls one screen row"
    );
    let shown: Vec<_> = view
        .rows(view.visible_start()..view.held())
        .map(|shown| {
            (
                shown.id.line.0,
                shown.id.sub,
                shown.start,
                shown.row.into_owned(),
            )
        })
        .collect();
    let ids: Vec<_> = shown
        .iter()
        .map(|(line, sub, start, _)| (*line, *sub, *start))
        .collect();
    assert_eq!(
        ids,
        [(255, 2, 16), (256, 0, 0), (257, 0, 0)],
        "the tail belongs to the long line under its original number"
    );
    let screen: Vec<Row> = shown.into_iter().map(|(_, _, _, row)| row).collect();
    assert_eq!(
        texts(&screen),
        ["QRST", "aaaaaaaa", "b"],
        "the tail is at the screen top, the neighbor follows"
    );
    assert_eq!(
        (view.cursor().row, view.cursor().col),
        (2, 1),
        "the cursor stays on b"
    );

    let mut visited = Vec::new();
    em.scan(LineNo(255), Toward::Newer, |line, text| {
        visited.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    });
    assert_eq!(
        visited,
        [
            (255, long.to_string()),
            (256, "aaaaaaaa".to_string()),
            (257, "b".to_string()),
        ],
        "one scan visit keeps the long line whole under its original number"
    );
}

// --- Packing ------------------------------------------------------------------

/// Line `number`, as the packing tests print it: its number first, then
/// clusters wide and narrow in turning styles, at 20 columns.
pub(super) fn styled_line(number: u64) -> Vec<Row> {
    let n = number as usize;
    let pieces = (0..12)
        .map(|k| {
            if k % 3 == 0 {
                Piece::Style((n + k) % STYLES.len())
            } else {
                Piece::Cluster((n * 7 + k) % CLUSTERS.len())
            }
        })
        .collect();
    let spec = Spec {
        pieces,
        width: 20,
        continues: false,
    };
    arrive(&spec, number)
}

/// A store at 20 columns holding `count` styled lines: closed blocks of 256
/// lines, then the open one.
pub(super) fn styled_store(count: u64) -> LineStore {
    let mut store = LineStore::new(usize::MAX, 20);
    for number in 0..count {
        store.push(&styled_line(number), number, None);
    }
    store
}

/// What a history gives back: every held row's cells and whether it
/// continues a line, and every line's number and text.
type ReadBack = (Vec<(Vec<Cell>, bool)>, Vec<(LineNo, String)>);

/// What the store gives back.
fn read_back(store: &mut LineStore) -> ReadBack {
    let (mut rows, mut starts) = (Vec::new(), Vec::new());
    let mut walk = store.rows_from(0, 20).expect("the body is available");
    while walk
        .next_line(&mut rows, &mut starts)
        .expect("the body is available")
        .is_some()
    {}
    let rows = rows
        .iter()
        .map(|row| (row.cells().to_vec(), row.wrapped()))
        .collect();
    let mut texts = Vec::new();
    let _ = store.scan(0, Toward::Newer, &mut |line, text| {
        texts.push((line, text.text().to_string()));
        ControlFlow::Continue(())
    });
    (rows, texts)
}

/// The number the first line of a job's block was printed with.
fn first_line(job: &PackJob) -> u64 {
    let text = BlockView::of(&job.body).line(0).text;
    text[1..]
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse().ok())
        .expect("a line's number leads its text")
}

/// The held rows of line `number`, as `show` takes them.
fn rows_of(store: &LineStore, number: u64) -> std::ops::Range<u64> {
    let top = store
        .index_of(number, 0, 20)
        .expect("the body is available");
    top..top + 3
}

#[test]
fn pack_then_unpack_gives_the_body_back() {
    let mut store = styled_store(BLOCK_LINES as u64 + 10);
    let before = read_back(&mut store);
    let job = store
        .take_pack_job()
        .expect("the closed block is handed out");
    assert!(
        store.take_pack_job().is_none(),
        "the open block is not, nor a block already out"
    );
    let packed = pack(&job);
    assert!(
        packed.bytes.len() < job.body.len(),
        "packed into {} bytes of {}",
        packed.bytes.len(),
        job.body.len()
    );
    assert_eq!(*unpack(&packed.bytes), *job.body, "byte for byte");
    store.install(packed);
    assert!(store.take_pack_job().is_none(), "a packed block is done");
    assert_eq!(
        read_back(&mut store),
        before,
        "the same rows, styles and text"
    );
}

#[test]
fn nothing_is_handed_out_to_pack_while_lines_are_pending() {
    let lines = BLOCK_LINES as u64;
    let mut store = styled_store(2 * lines + 10);
    store.set_aside(2 * lines + 10);
    // The reprint closes blocks of its own; the frame's close drops one
    // side, so packing waits for it.
    for number in 0..2 * lines + 10 {
        store.push(&styled_line(number), number + 2 * lines + 10, None);
    }
    assert!(store.take_pack_job().is_none(), "pending");
    let _ = store.close_frame(3);
    assert!(store.take_pack_job().is_some(), "the frame closed");
}

#[test]
fn a_scan_toward_older_from_the_last_number_reads_every_line() {
    // `u64::MAX` is any number past the newest: a backward search from the
    // end.
    let mut store = styled_store(10);
    let mut seen = Vec::new();
    let _ = store.scan(u64::MAX, Toward::Older, &mut |line, _| {
        seen.push(line.0);
        ControlFlow::Continue(())
    });
    assert_eq!(seen, (0..10).rev().collect::<Vec<u64>>());
}

#[test]
fn the_shown_window_is_not_offered() {
    let lines = BLOCK_LINES as u64;
    let mut store = styled_store(3 * lines + 10);
    let before = read_back(&mut store);
    // The view shows rows of the second block.
    store
        .show(1, 20, rows_of(&store, lines + 5))
        .expect("the body is available");
    let mut jobs = Vec::new();
    while let Some(job) = store.take_pack_job() {
        jobs.push(job);
    }
    let firsts: Vec<u64> = jobs.iter().map(first_line).collect();
    assert_eq!(
        firsts,
        [2 * lines, 0],
        "the newest first; never the open block"
    );
    for job in &jobs {
        store.install(pack(job));
    }
    // The view moves off it: it is handed out.
    store
        .show(1, 20, rows_of(&store, 5))
        .expect("the body is available");
    let job = store.take_pack_job().expect("the block no longer shown");
    assert_eq!(first_line(&job), lines);
    // Its packing comes back while the view shows it again: it stays
    // unpacked, and is handed out once the view leaves it.
    store
        .show(1, 20, rows_of(&store, lines + 200))
        .expect("the body is available");
    store.install(pack(&job));
    assert!(store.take_pack_job().is_none(), "shown");
    store.show(1, 20, 0..0).expect("the body is available");
    let again = store.take_pack_job().expect("not shown");
    assert_eq!(first_line(&again), lines);
    store.install(pack(&again));
    assert!(store.take_pack_job().is_none());
    assert_eq!(read_back(&mut store), before);
}

#[test]
fn the_cache_keeps_four_bodies() {
    let closed: Vec<_> = (0..6)
        .map(|number| {
            let mut builder = Builder::default();
            builder.push(Input::Rows(&styled_line(number), None));
            builder.close()
        })
        .collect();
    let bodies: Vec<Body> = (0u64..)
        .zip(&closed)
        .map(|(made, body)| {
            let job = PackJob {
                key: (0, made),
                body: body.clone(),
            };
            Body::Packed(Arc::new(PackedBody {
                bytes: pack(&job).bytes,
            }))
        })
        .collect();
    let cached = |cache: &Cache, made: u64| {
        matches!(
            cache.peek(made, bodies[made as usize].source()),
            Unpacked::Bytes(_)
        )
    };
    let mut cache = Cache::default();
    for made in 0..5 {
        cache.take(made, bodies[made as usize].source());
    }
    assert!(
        !cached(&cache, 0),
        "past four the least recently used leaves"
    );
    assert!((1..5).all(|made| cached(&cache, made)));
    // A read keeps its body: the one read longest ago leaves next.
    cache.take(1, bodies[1].source());
    cache.take(5, bodies[5].source());
    assert!(cached(&cache, 1) && !cached(&cache, 2));
    let Unpacked::Bytes(body) = cache.peek(3, bodies[3].source()) else {
        panic!("cached")
    };
    assert_eq!(body, &*closed[3], "the body unpacked");
    // A block that leaves the store leaves the cache.
    cache.forget(3);
    assert!(!cached(&cache, 3));
    // A verified body enters without unpacking and keeps the same bounds.
    let mut admitted = Cache::default();
    for made in 0..5 {
        admitted.admit(made, closed[made as usize].to_vec().into_boxed_slice());
    }
    assert!(
        !cached(&admitted, 0),
        "past four the least recently used admitted body leaves"
    );
    assert!((1..5).all(|made| cached(&admitted, made)));
    admitted.admit(3, closed[3].to_vec().into_boxed_slice());
    admitted.admit(5, closed[5].to_vec().into_boxed_slice());
    assert!(cached(&admitted, 3) && !cached(&admitted, 1));
    admitted.forget(3);
    assert!(!cached(&admitted, 3) && cached(&admitted, 4));
}

#[test]
fn a_late_result_for_a_gone_block_is_dropped() {
    let lines = BLOCK_LINES as u64;
    // Evicted while its packing was out.
    let mut store = styled_store(lines + 10);
    let job = store.take_pack_job().expect("the closed block");
    store.set_limit(4);
    store.fit(0);
    let kept = read_back(&mut store);
    store.install(pack(&job));
    store.check().unwrap();
    assert_eq!(read_back(&mut store), kept);
    // Written again by the frame's close, line 3 changed, while its packing
    // was out: the old body would give line 3 back as it was.
    let mut store = styled_store(lines + 10);
    let job = store.take_pack_job().expect("the closed block");
    let end = lines + 10;
    store.set_aside(end);
    for (at, number) in (end..).zip(0..end) {
        let rows = styled_line(if number == 3 { 9999 } else { number });
        store.push(&rows, at, None);
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: end,
            changed: vec![LineNo(3)]
        }
    );
    let written = read_back(&mut store);
    let (_, texts) = &written;
    let (_, third) = &texts[3];
    assert!(third.starts_with("#9999"), "{third:?}");
    store.install(pack(&job));
    assert_eq!(read_back(&mut store), written, "line 3 keeps its new text");
    let again = store.take_pack_job().expect("the block written again");
    assert_ne!(
        again.key.1, job.key.1,
        "a body written again is a new block"
    );
}

// --- At another width -----------------------------------------------------------

/// The store's rows at `width`, another than its own, against the
/// reference's at that width: every row, how many, a walk from the middle,
/// and where rows are found.
fn assert_at(store: &mut LineStore, reference: &Reference, width: usize) {
    store.count(width).expect("the body is available");
    let reference = Reference {
        width,
        ..reference.clone()
    };
    let expected = reference.rows();
    assert_eq!(
        store.rows_at(width).expect("the body is available"),
        expected.len() as u64,
        "the rows at {width}"
    );
    let (mut rows, mut starts) = (Vec::new(), Vec::new());
    let mut walk = store.rows_from(0, width).expect("the body is available");
    while walk
        .next_line(&mut rows, &mut starts)
        .expect("the body is available")
        .is_some()
    {}
    assert_eq!(rows.len(), expected.len(), "the rows walked at {width}");
    for (at, (row, (number, sub, want))) in rows.iter().zip(&expected).enumerate() {
        assert_eq!(
            (row.cells(), row.wrapped()),
            (want.cells(), want.wrapped()),
            "row {at} at {width}: line {number} row {sub}"
        );
    }
    let middle = expected.len() / 2;
    let (mut rows, mut starts) = (Vec::new(), Vec::new());
    let (number, sub, want) = &expected[middle];
    assert_eq!(
        store
            .rows_from(middle as u64, width)
            .expect("the body is available")
            .next_line(&mut rows, &mut starts)
            .expect("the body is available"),
        Some((*number, *sub)),
        "the walk from row {middle} at {width}"
    );
    assert_eq!(rows[0].cells(), want.cells());
    let numbers: Vec<u64> = reference.lines.iter().map(|line| line.number).collect();
    let (Some(&first), Some(&last)) = (numbers.first(), numbers.last()) else {
        return;
    };
    for line in [first, first + (last - first) / 2, last, last + 1] {
        for sub in [0, 1, 7] {
            assert_eq!(
                store
                    .index_of(line, sub, width)
                    .expect("the body is available"),
                reference.index_of(line, sub),
                "index of line {line} row {sub} at {width}"
            );
        }
    }
}

/// The reference holding styled lines `numbers`, at 20 columns.
fn styled_reference(numbers: std::ops::Range<u64>) -> Reference {
    Reference {
        lines: numbers
            .map(|number| {
                let rows = styled_line(number);
                RefLine {
                    number,
                    arrival: rows.len() as u32,
                    rows,
                }
            })
            .collect(),
        limit: usize::MAX,
        width: 20,
        cut: false,
    }
}

#[test]
fn the_history_at_another_width_is_the_reference_s_reflow() {
    let count = BLOCK_LINES as u64 + 40;
    let mut store = styled_store(count);
    // The closed block is read from its packed body.
    pack_all(&mut store);
    let reference = styled_reference(0..count);
    for width in [7, 33] {
        assert_at(&mut store, &reference, width);
    }
    // At its own width nothing changed.
    assert_at(&mut store, &reference, 20);
}

#[test]
fn rows_from_a_late_row_does_not_build_the_skipped_rows() {
    let line = vec![b'x'; 1024];
    let rows = printed(&line, 1024, 1024);
    assert_eq!(rows.len(), 1);
    let mut store = LineStore::new(usize::MAX, 1024);
    store.push(&rows, 0, None);
    store.set_width(2).expect("the body is available");
    let existing = Row::of(vec![Cell::default(); 2], true);
    let mut out = Vec::with_capacity(1);
    out.push(existing.clone());
    let mut starts = Vec::with_capacity(1);
    starts.push(77);

    assert_eq!(
        store
            .rows_from(511, 2)
            .expect("the body is available")
            .next_line(&mut out, &mut starts)
            .expect("the body is available"),
        Some((0, 511))
    );
    assert_eq!(out.len(), 2);
    assert_eq!(
        (out[0].cells(), out[0].wrapped()),
        (existing.cells(), existing.wrapped())
    );
    assert_eq!(texts(&out[1..]), ["xx"]);
    assert!(out[1].wrapped());
    assert_eq!(starts, [77, 1022]);
    assert!(out.capacity() < 512, "skipped rows were not built");
    assert!(starts.capacity() < 512, "skipped starts were not built");
}

fn closed_store_with(
    first: &[Row],
    second: &[Row],
    arrival_width: usize,
    width: usize,
) -> LineStore {
    let mut store = LineStore::new(usize::MAX, arrival_width);
    store.push(first, 0, None);
    store.push(second, 1, None);
    let filler = Row::new(arrival_width, &Cell::default(), false);
    for number in 2..BLOCK_LINES as u64 {
        store.push(std::slice::from_ref(&filler), number, None);
    }
    store.set_width(width).expect("the body is available");
    store
}

fn assert_middle_reads(store: &LineStore, width: usize) {
    let (mut full, mut full_starts) = (Vec::new(), Vec::new());
    assert_eq!(
        store
            .rows_from(0, width)
            .expect("the body is available")
            .next_line(&mut full, &mut full_starts)
            .expect("the body is available"),
        Some((0, 0))
    );
    assert!(full.len() > 1, "the line has an internal row");
    for skip in 0..full.len() {
        let existing = Row::of(vec![Cell::default(); width], true);
        let mut rows = Vec::with_capacity(1);
        rows.push(existing.clone());
        let mut starts = Vec::with_capacity(1);
        starts.push(91);
        let next = store
            .rows_from(skip as u64, width)
            .expect("the body is available")
            .next_line(&mut rows, &mut starts)
            .expect("the body is available");
        assert_eq!(
            next,
            Some((0, skip as u32)),
            "number and skip at row {skip}"
        );
        assert_eq!(
            (rows[0].cells(), rows[0].wrapped()),
            (existing.cells(), existing.wrapped()),
            "prefix row at skip {skip}"
        );
        assert_rows(&rows[1..], &full[skip..]);
        let mut want_starts = vec![91];
        want_starts.extend_from_slice(&full_starts[skip..]);
        assert_eq!(starts, want_starts, "starts from skip {skip}");
    }

    let line0_rows = full.len() as u64;
    let (mut line1, mut line1_starts) = (Vec::new(), Vec::new());
    assert_eq!(
        store
            .rows_from(line0_rows, width)
            .expect("the body is available")
            .next_line(&mut line1, &mut line1_starts)
            .expect("the body is available"),
        Some((1, 0))
    );
    assert!(!line1.is_empty());
    let last = full.len() - 1;
    let existing = Row::of(vec![Cell::default(); width], true);
    let mut rows = vec![existing.clone()];
    let mut starts = vec![23];
    let mut walk = store
        .rows_from(last as u64, width)
        .expect("the body is available");
    assert_eq!(
        walk.next_line(&mut rows, &mut starts)
            .expect("the body is available"),
        Some((0, last as u32))
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].cells(), rows[0].wrapped()),
        (existing.cells(), existing.wrapped())
    );
    assert_rows(&rows[1..], &full[last..]);
    assert_eq!(starts, [23, full_starts[last]]);
    let rows_from = rows.len();
    let starts_from = starts.len();
    assert_eq!(
        walk.next_line(&mut rows, &mut starts)
            .expect("the body is available"),
        Some((1, 0)),
        "second line skip resets"
    );
    assert_eq!(rows[0].cells(), existing.cells());
    assert_eq!(starts[0], 23);
    assert_rows(&rows[rows_from..], &line1);
    assert_eq!(&starts[starts_from..], line1_starts.as_slice());
}

#[test]
fn reading_stored_rows_from_the_middle_matches_full_layout() {
    let gap = printed("abc\x1b[44m中\x1b[0md".as_bytes(), 4, 8);
    let second = printed(b"0123456789", 4, 80);
    let mut store = closed_store_with(&gap, &second, 4, 4);
    let (mut full, mut full_starts) = (Vec::new(), Vec::new());
    assert_eq!(
        store
            .rows_from(0, 4)
            .expect("the body is available")
            .next_line(&mut full, &mut full_starts)
            .expect("the body is available"),
        Some((0, 0))
    );
    assert_eq!(full_starts, [0, 3]);
    assert_eq!(full[1].cells()[0].base(), '中');
    assert!(full[1].cells()[0].is_wide());
    assert!(full[1].cells()[1].is_spacer());
    assert_eq!(full[1].cells()[2].base(), 'd');
    assert!(!full[1].cells()[3].has_content());
    let mut out = vec![Row::of(vec![Cell::default(); 4], true)];
    let mut starts = vec![99];
    assert_eq!(
        store
            .rows_from(1, 4)
            .expect("the body is available")
            .next_line(&mut out, &mut starts)
            .expect("the body is available"),
        Some((0, 1))
    );
    assert_eq!(texts(&out[1..]), ["中d"]);
    assert_eq!(starts, [99, 3]);
    assert!(out[1].cells()[0].is_wide());
    assert!(out[1].cells()[1].is_spacer());
    assert_eq!(out[1].cells()[2].base(), 'd');

    assert_middle_reads(&store, 4);
    let job = store.take_pack_job().expect("the closed block packs");
    store.install(pack(&job));
    assert!(store.take_pack_job().is_none(), "the block is packed");
    assert_middle_reads(&store, 4);

    for (text, arrival, width) in [("a中b", 6, 1), ("aकोःb", 80, 2), ("  कोः\x1b[2;3Hz", 4, 4)]
    {
        let first = printed(text.as_bytes(), arrival, arrival * 8);
        let second = printed(b"0123456789", arrival, arrival * 8);
        let mut store = closed_store_with(&first, &second, arrival, width);
        assert_middle_reads(&store, width);
        let job = store.take_pack_job().expect("the closed block packs");
        store.install(pack(&job));
        assert!(store.take_pack_job().is_none(), "the block is packed");
        assert_middle_reads(&store, width);
    }
}

#[test]
fn counts_at_another_width_follow_growth_eviction_and_a_pull() {
    let mut pair = Pair::new();
    for number in 0..200 {
        pair.push(styled_line(number));
    }
    assert_at(&mut pair.store, &pair.reference, 7);
    // The open block closes at 256 lines, and the next opens.
    for number in 200..300 {
        pair.push(styled_line(number));
    }
    assert_at(&mut pair.store, &pair.reference, 7);
    // The limit evicts into the first block's middle.
    let kept: u64 = pair
        .reference
        .lines
        .iter()
        .skip(128)
        .map(|line| u64::from(line.arrival))
        .sum();
    pair.apply(&Op::Limit(kept as usize));
    assert_eq!(pair.store.first(), Some(128));
    assert_at(&mut pair.store, &pair.reference, 7);
    // The newest line taken back, and a line of other rows at 7 stored in
    // its place — its number, the open block's same index — as a resize
    // gives a line back.
    let pulled = pair.reference.lines.back().expect("a held line").clone();
    pair.apply(&Op::Pull(1));
    pair.next = pulled.number;
    let short = arrive(
        &Spec {
            pieces: Vec::new(),
            width: 20,
            continues: false,
        },
        1,
    );
    assert_ne!(
        reference::layout(&pulled.rows, 7).len(),
        reference::layout(&short, 7).len(),
        "the line in its place lays out otherwise"
    );
    pair.push(short);
    assert_at(&mut pair.store, &pair.reference, 7);
}

#[test]
fn each_view_s_window_is_kept_from_packing_at_its_width_or_another_s() {
    let lines = BLOCK_LINES as u64;
    let mut store = styled_store(4 * lines + 10);
    store.count(7).expect("the body is available");
    let rows = |store: &LineStore, number: u64, width: usize| {
        let top = store
            .index_of(number, 0, width)
            .expect("the body is available");
        top..top + 3
    };
    // View 1 at the store's width shows block 0, view 2 at 7 block 1.
    store
        .show(1, 20, rows(&store, 5, 20))
        .expect("the body is available");
    store
        .show(2, 7, rows(&store, lines + 5, 7))
        .expect("the body is available");
    let job = store.take_pack_job().expect("the block no window shows");
    assert_eq!(first_line(&job), 3 * lines);
    // View 3, at view 1's width, shows block 2: each keeps its own window.
    store
        .show(3, 20, rows(&store, 2 * lines + 5, 20))
        .expect("the body is available");
    assert!(store.take_pack_job().is_none(), "blocks 0 to 2 are shown");
    // View 2 moves onto block 3 while its packing is out: its window
    // replaces its own, so block 1 is offered, and block 3's packing comes
    // back to a block shown.
    store
        .show(2, 7, rows(&store, 3 * lines + 5, 7))
        .expect("the body is available");
    let freed = store.take_pack_job().expect("block 1, no longer shown");
    assert_eq!(first_line(&freed), lines);
    store.install(pack(&job));
    store.install(pack(&freed));
    assert!(store.take_pack_job().is_none(), "block 3 is kept unpacked");
    // The frame's close: no window stands, and the rest is offered.
    store.forget_windows();
    let rest: Vec<u64> = std::iter::from_fn(|| store.take_pack_job())
        .map(|job| first_line(&job))
        .collect();
    assert_eq!(rest, [3 * lines, 2 * lines, 0]);
}

pub(crate) fn packed_record_block() -> (Vec<u8>, Vec<u8>, Vec<GeometryLine>) {
    let mut builder = Builder::default();
    let header = builder.push(Input::Rows(&styled_line(0), None));
    let body = builder.close();
    let raw = body.to_vec();
    let job = PackJob { key: (0, 1), body };
    let packed = pack(&job);
    (
        raw,
        packed.bytes.to_vec(),
        vec![GeometryLine::from(&header)],
    )
}

pub(crate) fn styled_two_line_record_block() -> (Vec<u8>, Vec<u8>, Vec<GeometryLine>) {
    let mut builder = Builder::default();
    let first = builder.push(Input::Rows(&printed(b"abcd", 10, 20), None));
    let second = builder.push(Input::Rows(&printed(b"\x1b[31mxy", 10, 20), None));
    let body = builder.close();
    let raw = body.to_vec();
    let packed = pack_record_body(body.to_vec());
    (
        raw,
        packed,
        vec![GeometryLine::from(&first), GeometryLine::from(&second)],
    )
}

fn record_block_from_rows(rows: &[Row]) -> (Vec<u8>, Vec<u8>, Vec<GeometryLine>) {
    let mut builder = Builder::default();
    let header = builder.push(Input::Rows(rows, None));
    let body = builder.close();
    let raw = body.to_vec();
    let packed = pack_record_body(body.to_vec());
    (raw, packed, vec![GeometryLine::from(&header)])
}

pub(crate) fn narrowed_cluster_record_block() -> (Vec<u8>, Vec<u8>, Vec<GeometryLine>) {
    let mut em = emulator(80, 8, 100, "aकोःb\r\n".as_bytes());
    em.resize(2, 8);
    record_block_from_rows(&shown_rows(&em, 0))
}

pub(crate) fn gap_overwrite_record_block() -> (Vec<u8>, Vec<u8>, Vec<GeometryLine>) {
    record_block_from_rows(&printed("  कोः\x1b[2;3Hz".as_bytes(), 4, 8))
}

pub(crate) fn pack_record_body(body: Vec<u8>) -> Vec<u8> {
    let job = PackJob {
        key: (0, 1),
        body: body.into(),
    };
    pack(&job).bytes.to_vec()
}

pub(crate) fn two_packed_record_blocks() -> [(Vec<u8>, Vec<u8>, Vec<GeometryLine>); 2] {
    [
        (b"abcd".as_slice(), 5usize, 20usize),
        (b"wxyz".as_slice(), 20, 40),
    ]
    .map(|(text, width, bound)| {
        let mut builder = Builder::default();
        let header = builder.push(Input::Rows(&printed(text, width, bound), None));
        let body = builder.close();
        let raw = body.to_vec();
        let job = PackJob { key: (0, 1), body };
        let packed = pack(&job);
        (
            raw,
            packed.bytes.to_vec(),
            vec![GeometryLine::from(&header)],
        )
    })
}

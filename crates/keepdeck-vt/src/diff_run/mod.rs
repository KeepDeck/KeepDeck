//! The diff-run against xterm.js 5.5: a stream replayed into a `VtEmulator`
//! and compared, at every quiet point, with the snapshot xterm.js's headless
//! build left there, written by a generator since removed and kept in git
//! history (the README's Conformance). What differs is classified
//! (`classify`); a difference with no class is a bug.
//!
//! This file holds the model both sides are read into, the replay and the
//! comparison; `tests.rs` reads the files.

mod classify;
mod reader;
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::mem;

pub(crate) use classify::{Class, Improvement};
use reader::{Marked, Printed, Reader};

use crate::{
    props, CellFlags, LineNo, MouseEncoding, MouseTracking, Palette, Row, RowId, Setup, TermColor,
    UnderlineStyle, VtEmulator,
};

/// A stream: the screen it starts with, then its steps.
#[derive(Debug, Clone)]
pub(crate) struct Stream {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) scrollback: usize,
    pub(crate) steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    Bytes(Vec<u8>),
    Resize(usize, usize),
    /// A quiet point: both sides are compared here.
    Quiet,
}

/// How a cell is drawn, as both sides are compared.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Style {
    pub(crate) fg: TermColor,
    pub(crate) bg: TermColor,
    /// Bold 1, dim 2, italic 4, blink 8, inverse 16, invisible 32,
    /// strikethrough 64, overline 128.
    pub(crate) flags: u8,
    /// xterm's `UnderlineStyle`, 0 (none) to 5 (dashed).
    pub(crate) underline: u8,
    /// Only while underlined.
    pub(crate) underline_color: Option<TermColor>,
    pub(crate) link: Option<String>,
}

/// One cell: its code points (none for a blank, a written space or a
/// spacer), its columns as xterm's `getWidth` gives them (2 for a wide head,
/// 0 for a spacer or xterm's lone zero-width cell, 1 otherwise) and its
/// style.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shown {
    pub(crate) chars: Vec<char>,
    pub(crate) width: u8,
    pub(crate) style: Style,
}

impl Shown {
    /// A cell read from either side. An empty cell and a written space are
    /// one (the public API does not tell them apart).
    pub(crate) fn new(mut chars: Vec<char>, width: u8, style: Style) -> Self {
        if width == 1 && chars == [' '] {
            chars.clear();
        }
        Self {
            chars,
            width,
            style,
        }
    }

    /// No code point, one column.
    pub(crate) fn is_blank(&self) -> bool {
        self.chars.is_empty() && self.width == 1
    }
}

/// A held line, cells `0..cols-1`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub(crate) wrapped: bool,
    pub(crate) cells: Vec<Shown>,
}

/// The modes compared: DECCKM, bracketed paste, mouse tracking (xterm's
/// names), focus reporting and the mouse encoding (xterm's names).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ModesShown {
    pub(crate) cursor_keys: bool,
    pub(crate) bracketed_paste: bool,
    pub(crate) tracking: String,
    pub(crate) focus: bool,
    pub(crate) encoding: String,
}

/// What a side shows at a quiet point.
#[derive(Debug, Clone)]
pub(crate) struct Shot {
    pub(crate) alt: bool,
    pub(crate) history: usize,
    /// Held lines, oldest first.
    pub(crate) lines: Vec<Line>,
    pub(crate) cursor: CursorShown,
    pub(crate) modes: ModesShown,
    pub(crate) replies: Vec<u8>,
}

/// Where a side's cursor stands on its screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CursorShown {
    /// `cols` while a wrap is pending.
    pub(crate) x: usize,
    pub(crate) y: usize,
    pub(crate) hidden: bool,
}

/// One reference's snapshots of a stream.
#[derive(Debug, Clone)]
pub(crate) struct Reference {
    /// xterm's width of every non-ASCII code point the stream holds.
    pub(crate) widths: BTreeMap<char, u8>,
    /// The step xterm threw at, and what it threw.
    pub(crate) error: Option<(usize, String)>,
    /// Each point's step, and what xterm showed there.
    pub(crate) points: Vec<(usize, Shot)>,
}

/// What differed at a compared point.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Item {
    Buffer,
    /// A held line, counted from the last (screen rows first).
    Row(usize),
    History,
    Cursor,
    Modes,
    Replies,
}

#[derive(Debug, Clone)]
pub(crate) struct Divergence {
    pub(crate) step: usize,
    pub(crate) item: Item,
    pub(crate) class: Class,
    /// The two sides, for the report.
    pub(crate) detail: String,
}

/// One stream against one reference.
#[derive(Debug, Clone, Default)]
pub(crate) struct Outcome {
    pub(crate) compared: usize,
    /// Points skipped while an update was open.
    pub(crate) skipped: usize,
    pub(crate) divergences: Vec<Divergence>,
    pub(crate) reference_error: Option<(usize, String)>,
}

/// What the replay records for the classes, across points.
#[derive(Debug, Default)]
pub(crate) struct Marks {
    /// The narrowest width the alternate buffer has had since it was last
    /// entered, while it is shown.
    pub(crate) narrowest: Option<usize>,
    /// How many cells each alternate line (by our row's id) moved left by
    /// DCH since the buffer was entered, and every line by SL and DECDC:
    /// cells xterm kept past a narrower width come into view as far.
    pub(crate) alt_shifts: BTreeMap<RowId, usize>,
    pub(crate) alt_shift_all: usize,
    /// Rows (by our id) whose `wrapped` an ED1 in the last column sets
    /// apart from xterm's.
    pub(crate) ed1: BTreeSet<RowId>,
    /// The last point differed by `ed1-wrap-below-cursor` and nothing else
    /// left unclassified.
    pub(crate) ed1_shown: bool,
    /// Since that point only resizes ran, one of them changing the width:
    /// each side rewrapped the lines its own wrapped flags join.
    pub(crate) ed1_reflowed: bool,
    /// Rows (by buffer and our id) printed while xterm's pen held SGR 59's
    /// colour.
    pub(crate) sgr59: BTreeSet<(bool, RowId)>,
    /// Where a character xterm loses after a split `E2 80` landed: our
    /// row's id and column.
    pub(crate) utf8: Vec<(RowId, usize)>,
    /// Rows (by buffer and our id) a `widths` taint reached at a point,
    /// and from which column, until the row matches xterm's again: what
    /// the widths laid out stays where it was when the cells that show the
    /// cause are written over.
    pub(crate) tainted: BTreeMap<(bool, RowId), usize>,
    /// The cursor may stand where a width the two sides count apart moved
    /// it: such a code point was written, or a point found the cursors apart
    /// in a widths class, and no point has found them together since.
    pub(crate) cursor_moved: bool,
    /// Rows (by buffer and our id) written while `cursor_moved`, each
    /// with the `drift` when it was last written, until a point matches
    /// fully: what a moved cursor writes lands at most that many columns
    /// elsewhere, and the rows it pairs with move as the sides scroll apart.
    pub(crate) written_moved: BTreeMap<(bool, RowId), usize>,
    /// How many columns what was printed since a point last matched fully
    /// can have moved things apart: the printed clusters' drift (see
    /// `Rules::drift`), and a column for each character xterm's decoder
    /// lost.
    pub(crate) drift: usize,
    /// xterm's alternate buffer's line limit (see `alt-keeps-no-history`):
    /// raised by every resize while the buffer is not shown, set to the
    /// rows by a resize while it is and when it is left.
    pub(crate) xterm_alt_limit: usize,
    /// xterm's alternate buffer, shown, has had its limit over the rows: it
    /// keeps what scrolls off it; until the buffer is left.
    pub(crate) alt_kept: bool,
    /// A resize gave the shown alternate buffer rows while `alt_kept`:
    /// what xterm kept may have come back down onto its screen; until the
    /// buffer is left.
    pub(crate) alt_brought_back: bool,
    /// A `widths` or `utf8-split-after-80` divergence was seen, or a
    /// cluster with a drift was printed, and no point has matched fully
    /// since.
    pub(crate) displaced: bool,
    /// Our lines, by number, an SU sent into the main buffer's history since
    /// a point last matched fully: xterm's SU drops them (see
    /// `su-to-history`).
    pub(crate) su_sent: BTreeSet<LineNo>,
    /// An IL, DL or SD, or an RI that left the cursor on the screen's top
    /// row, ran since a point last matched fully: a row may stand under
    /// another than the one it wrapped from (see `continuation-cut`).
    pub(crate) rows_moved: bool,
    /// A DECSTBM set a region short of the screen: a scroll inside it may
    /// stand a row under another; until a point matches fully with the
    /// region the screen again.
    pub(crate) region_set: bool,
    /// The region is short of the screen, as the last DECSTBM set it, until
    /// a resize, DECSTR or RIS sets it back.
    pub(crate) region_bounded: bool,
    /// The widths the screen had since a row may stand under another: one
    /// it stood under in xterm ends a row at one of them.
    pub(crate) parted_widths: BTreeSet<usize>,
    /// Since a row may stand under another, a resize changed the width:
    /// each side rewrapped the lines its own wrapped flags join; until a
    /// point matches fully.
    pub(crate) moved_reflowed: bool,
}

/// Replays `stream` and compares it with `reference` at every quiet point.
pub(crate) fn run(stream: &Stream, reference: &Reference, palette: Palette) -> Outcome {
    let mut em = emulator(stream, palette);
    let mut outcome = Outcome {
        reference_error: reference.error.clone(),
        ..Outcome::default()
    };
    let mut marks = Marks {
        xterm_alt_limit: stream.rows,
        ..Marks::default()
    };
    let mut points = reference.points.iter().peekable();
    let mut their_replies = Vec::new();
    let mut utf8 = Utf8Tail::default();
    let mut reader = Reader::new();
    let rules = classify::Rules {
        widths: &reference.widths,
    };
    // Since the last point: only resizes, and one changed the width.
    let (mut only_resizes, mut width_changed) = (true, false);
    for (index, step) in stream.steps.iter().enumerate() {
        if reference
            .error
            .as_ref()
            .is_some_and(|error| error.0 == index)
        {
            break;
        }
        let alt_before = em.modes().alt_screen;
        let rows_before = em.view().visible_rows();
        match step {
            Step::Bytes(bytes) => {
                only_resizes = false;
                let printed = feed(
                    &mut em,
                    &mut reader,
                    bytes,
                    &rules,
                    stream.scrollback,
                    &mut marks,
                );
                // A width the two sides count apart moves the cursor even
                // when what it wrote is gone by the next point (written
                // over, scrolled away, on the other buffer).
                if printed.drift > 0 {
                    marks.drift += printed.drift;
                    marks.displaced = true;
                    marks.cursor_moved = true;
                }
                let changes = em.take_changes();
                let alt = em.modes().alt_screen;
                let view = em.view();
                // The changed lines' rows.
                let changed: Vec<(bool, RowId)> = view
                    .rows(0..view.held())
                    .map(|row| row.id)
                    .filter(|id| changes.all || changes.lines.binary_search(&id.line).is_ok())
                    .map(|id| (alt, id))
                    .collect();
                if marks.cursor_moved {
                    let drift = marks.drift;
                    marks
                        .written_moved
                        .extend(changed.iter().map(|&line| (line, drift)));
                }
                if printed.under_sgr59 {
                    marks.sgr59.extend(changed);
                }
                if utf8.after(bytes) {
                    marks.utf8.push((cursor_line(&em), em.view().cursor().col));
                    marks.drift += 1;
                }
            }
            Step::Resize(cols, rows) => {
                let (before, line) = (em.view().cols(), cursor_line(&em));
                em.resize(*cols, *rows);
                width_changed |= em.view().cols() != before;
                marks.moved_reflowed |= marks.parted() && em.view().cols() != before;
                if marks.parted() {
                    marks.parted_widths.insert(em.view().cols());
                }
                // A resize sets the region back to the screen.
                let size = (em.view().cols(), em.view().visible_rows());
                marks.region_bounded &= size == (before, rows_before);
                if alt_before && em.modes().alt_screen {
                    let moved = cursor_line(&em).line.0 as i64 - line.line.0 as i64;
                    marks.follow_alt_lines(em.view().first(), moved);
                }
            }
            Step::Quiet => {
                marks.ed1_reflowed = marks.ed1_shown && only_resizes && width_changed;
                (only_resizes, width_changed) = (true, false);
                // xterm's replies since its previous point, compared or not.
                let Some((_, theirs)) = points.next_if(|point| point.0 == index) else {
                    outcome.divergences.push(Divergence {
                        step: index,
                        item: Item::Buffer,
                        class: Class::Unclassified,
                        detail: "the reference has no snapshot here".to_string(),
                    });
                    continue;
                };
                their_replies.extend_from_slice(&theirs.replies);
                if em.modes().synchronized_output {
                    outcome.skipped += 1;
                    continue;
                }
                outcome.compared += 1;
                let ours = shot(&mut em);
                let view = em.view();
                let ids: Vec<RowId> = view.rows(0..view.held()).map(|row| row.id).collect();
                let theirs = Shot {
                    replies: std::mem::take(&mut their_replies),
                    ..theirs.clone()
                };
                let found = classify::classify(
                    &classify::Frame {
                        cols: em.view().cols(),
                        scrollback: stream.scrollback,
                        ids: &ids,
                        ours: &ours,
                        theirs: &theirs,
                        widths: &reference.widths,
                    },
                    &mut marks,
                );
                outcome
                    .divergences
                    .extend(found.into_iter().map(|(item, class, detail)| Divergence {
                        step: index,
                        item,
                        class,
                        detail,
                    }));
            }
        }
        track_alt(&em, alt_before, &mut marks);
        let resized = matches!(step, Step::Resize(..));
        track_xterm_alt(&em, alt_before, resized.then_some(rows_before), &mut marks);
    }
    outcome
}

impl Marks {
    /// A row may stand under another than the one it wrapped from: rows
    /// moved since a point last matched fully, or a region short of the
    /// screen was set.
    pub(crate) fn parted(&self) -> bool {
        self.rows_moved || self.region_set
    }

    /// Rows moved on a screen `cols` wide.
    fn part_rows(&mut self, cols: usize) {
        self.rows_moved = true;
        self.parted_widths.insert(cols);
    }

    /// The alternate buffer's lines are numbered by where they stand: a
    /// resize that moves the cursor's line `moved` numbers moves every
    /// line's marks with it, and drops those of lines above `first`.
    fn follow_alt_lines(&mut self, first: LineNo, moved: i64) {
        let to = |id: RowId| {
            id.line
                .0
                .checked_add_signed(moved)
                .filter(|&to| to >= first.0)
                .map(|to| RowId {
                    line: LineNo(to),
                    sub: id.sub,
                })
        };
        let follow = |set: &mut BTreeSet<(bool, RowId)>| {
            *set = mem::take(set)
                .into_iter()
                .filter_map(|(alt, number)| match alt {
                    true => to(number).map(|to| (true, to)),
                    false => Some((false, number)),
                })
                .collect();
        };
        follow(&mut self.sgr59);
        self.written_moved = mem::take(&mut self.written_moved)
            .into_iter()
            .filter_map(|((alt, number), drift)| match alt {
                true => to(number).map(|to| ((true, to), drift)),
                false => Some(((false, number), drift)),
            })
            .collect();
        self.tainted = mem::take(&mut self.tainted)
            .into_iter()
            .filter_map(|((alt, number), col)| match alt {
                true => to(number).map(|to| ((true, to), col)),
                false => Some(((false, number), col)),
            })
            .collect();
        self.alt_shifts = mem::take(&mut self.alt_shifts)
            .into_iter()
            .filter_map(|(number, count)| to(number).map(|to| (to, count)))
            .collect();
    }
}

/// The id of the row the cursor stands on.
fn cursor_line(em: &VtEmulator) -> RowId {
    held_id(em, {
        let view = em.view();
        view.visible_start() + view.cursor().row
    })
}

/// The id of held row `index`.
fn held_id(em: &VtEmulator, index: usize) -> RowId {
    em.view()
        .rows(index..index + 1)
        .next()
        .expect("a held row")
        .id
}

/// An emulator with the pane's options, `stream`'s size and `palette`.
fn emulator(stream: &Stream, palette: Palette) -> VtEmulator {
    VtEmulator::new(Setup {
        cols: stream.cols,
        rows: stream.rows,
        scrollback: stream.scrollback,
        palette,
        new_line_mode: true,
        cursor_blink: true,
    })
}

/// The alternate buffer's narrowest width since it was entered; the left
/// shifts start again with it.
fn track_alt(em: &VtEmulator, alt_before: bool, marks: &mut Marks) {
    let cols = em.view().cols();
    if alt_before != em.modes().alt_screen {
        marks.alt_shifts.clear();
        marks.alt_shift_all = 0;
    }
    marks.narrowest = match (alt_before, em.modes().alt_screen) {
        (_, false) => None,
        (false, true) => Some(cols),
        (true, true) => Some(
            marks
                .narrowest
                .map_or(cols, |narrowest| narrowest.min(cols)),
        ),
    };
}

/// Follows xterm's alternate buffer's line limit through the resizes as
/// its `Buffer.resize` sets it (lowered only while the buffer holds lines,
/// that is while it is shown), and marks the buffer shown with the limit
/// over its rows (it keeps what scrolls off) and then given rows by a
/// resize (what it kept comes back down). `resized_from` is the rows
/// before a resize.
fn track_xterm_alt(
    em: &VtEmulator,
    alt_before: bool,
    resized_from: Option<usize>,
    marks: &mut Marks,
) {
    let alt = em.modes().alt_screen;
    let rows = em.view().visible_rows();
    let grew = resized_from.is_some_and(|before| rows > before);
    marks.alt_brought_back = alt && (marks.alt_brought_back || (marks.alt_kept && grew));
    if resized_from.is_some() {
        marks.xterm_alt_limit = if alt {
            rows
        } else {
            marks.xterm_alt_limit.max(rows)
        };
    }
    if alt_before && !alt {
        marks.xterm_alt_limit = rows;
    }
    marks.alt_kept = alt && (marks.alt_kept || marks.xterm_alt_limit > rows);
}

/// Feeds `bytes` to `em`, stopping after each sequence `reader` marks to
/// note what it did: the lines an ED1 in the last column sets apart, how
/// far DCH, SL and DECDC moved alternate lines left, the lines SU sent
/// into the history, and that rows moved or a region was set. Returns what
/// the bytes printed.
fn feed(
    em: &mut VtEmulator,
    reader: &mut Reader,
    bytes: &[u8],
    rules: &classify::Rules<'_>,
    scrollback: usize,
    marks: &mut Marks,
) -> Printed {
    let mut printed = Printed::default();
    let mut at = 0;
    while at < bytes.len() {
        let (read, marked) = reader.read(&bytes[at..], rules, &mut printed);
        let mut chunk = &bytes[at..at + read];
        at += read;
        // The rows an SU may send, read before it: up to its ESC, or before
        // the step when it began in an earlier one.
        let mut first_rows = Vec::new();
        if let Some(Marked::ScrollUp(count)) = marked {
            let start = chunk.iter().rposition(|&byte| byte == 0x1b).unwrap_or(0);
            props::feed(em, &chunk[..start]).expect("process reads it all");
            chunk = &chunk[start..];
            first_rows = rows_su_may_send(em, count);
        }
        props::feed(em, chunk).expect("process reads it all");
        let alt = em.modes().alt_screen;
        match marked {
            Some(Marked::Ed1) => mark_ed1(em, scrollback, &mut marks.ed1),
            Some(Marked::DeleteChars(count)) if alt => {
                *marks.alt_shifts.entry(cursor_line(em)).or_default() += count;
            }
            Some(Marked::ShiftLeft(count)) if alt => marks.alt_shift_all += count,
            // SU parts rows only inside a region short of the screen,
            // which `region_set` follows.
            Some(Marked::ScrollUp(_)) => mark_su_sent(em, &first_rows, &mut marks.su_sent),
            Some(Marked::RowsMoved) => marks.part_rows(em.view().cols()),
            // RI scrolls at the region's top: the screen's top row when the
            // region is the screen; one short of it `region_set` follows.
            Some(Marked::ReverseIndex) if em.view().cursor().row == 0 => {
                marks.part_rows(em.view().cols());
            }
            Some(Marked::Region { top, bottom }) => {
                let rows = em.view().visible_rows() as i32;
                marks.region_bounded =
                    top > 1 || bottom.is_some_and(|bottom| bottom != 0 && bottom < rows);
                if marks.region_bounded {
                    marks.region_set = true;
                    marks.parted_widths.insert(em.view().cols());
                }
            }
            _ => {}
        }
    }
    printed
}

/// The main buffer's first `count` screen rows, by id: those an SU of
/// `count` sends into the history when its region is at the top. None on
/// the alternate buffer, which keeps no history.
fn rows_su_may_send(em: &VtEmulator, count: usize) -> Vec<RowId> {
    if em.modes().alt_screen {
        return Vec::new();
    }
    let view = em.view();
    let start = view.visible_start();
    let end = start + count.min(view.visible_rows());
    view.rows(start..end).map(|row| row.id).collect()
}

/// After an SU: the lines of the rows `first_rows` (the screen's first
/// before it) that stand in the history now, its newest rows, are the ones
/// it sent. A region below a top margin sent none.
fn mark_su_sent(em: &VtEmulator, first_rows: &[RowId], sent: &mut BTreeSet<LineNo>) {
    let view = em.view();
    let start = view.visible_start();
    let newest = view.rows(start.saturating_sub(first_rows.len())..start);
    sent.extend(
        newest
            .map(|row| row.id)
            .filter(|id| first_rows.contains(id))
            .map(|id| id.line),
    );
}

/// After an ED1 (the cursor stays where it was): with the cursor in the
/// last column, marks the lines xterm's ED1 treats apart from ours — the
/// screen row below the cursor, the line at ring index `y + 1`, and on the
/// last row of a ring that wraps (the alternate buffer, or no scrollback)
/// with no history, the top line.
fn mark_ed1(em: &VtEmulator, scrollback: usize, ed1: &mut BTreeSet<RowId>) {
    let view = em.view();
    let cursor = view.cursor();
    let (cols, rows) = (view.cols(), view.visible_rows());
    if cursor.col + 1 < cols {
        return;
    }
    let start = view.visible_start();
    if cursor.row + 1 < rows {
        ed1.insert(held_id(em, start + cursor.row + 1));
    }
    if cursor.row + 1 < view.held() {
        ed1.insert(held_id(em, cursor.row + 1));
    }
    let wraps = em.modes().alt_screen || scrollback == 0;
    if cursor.row + 1 == rows && start == 0 && wraps {
        ed1.insert(held_id(em, 0));
    }
}

/// Whether a step ends inside a UTF-8 sequence whose held bytes include
/// `0x80`, across steps.
#[derive(Debug, Default)]
struct Utf8Tail {
    held: Vec<u8>,
    needed: usize,
}

impl Utf8Tail {
    fn after(&mut self, bytes: &[u8]) -> bool {
        for &byte in bytes {
            if self.needed > 0 && (0x80..=0xbf).contains(&byte) {
                self.held.push(byte);
                self.needed -= 1;
                if self.needed == 0 {
                    self.held.clear();
                }
                continue;
            }
            self.held.clear();
            self.needed = match byte {
                0xc2..=0xdf => 1,
                0xe0..=0xef => 2,
                0xf0..=0xf4 => 3,
                _ => 0,
            };
            if self.needed > 0 {
                self.held.push(byte);
            }
        }
        self.needed > 0 && self.held.contains(&0x80)
    }
}

/// What we show now, our replies taken.
fn shot(em: &mut VtEmulator) -> Shot {
    let replies = em.take_responses();
    let modes = em.modes();
    let view = em.view();
    let cursor = view.cursor();
    Shot {
        alt: modes.alt_screen,
        history: view.visible_start(),
        lines: view
            .rows(0..view.held())
            .map(|row| line(&row.row))
            .collect(),
        cursor: CursorShown {
            x: cursor.col,
            y: cursor.row,
            hidden: !cursor.visible,
        },
        modes: ModesShown {
            cursor_keys: modes.cursor_keys_app,
            bracketed_paste: modes.bracketed_paste,
            tracking: match modes.mouse.tracking {
                MouseTracking::Off => "none",
                MouseTracking::X10 => "x10",
                MouseTracking::Normal => "vt200",
                MouseTracking::ButtonEvent => "drag",
                MouseTracking::AnyEvent => "any",
            }
            .to_string(),
            focus: modes.focus_reporting,
            encoding: match modes.mouse.encoding {
                MouseEncoding::Default => "DEFAULT",
                MouseEncoding::Sgr => "SGR",
                MouseEncoding::SgrPixels => "SGR_PIXELS",
            }
            .to_string(),
        },
        replies,
    }
}

/// One of our rows as compared.
fn line(row: &Row) -> Line {
    Line {
        wrapped: row.wrapped(),
        cells: row
            .cells()
            .iter()
            .map(|cell| {
                let flags = cell.flags();
                let chars = if cell.has_content() {
                    cell.cluster().collect()
                } else {
                    Vec::new()
                };
                Shown::new(
                    chars,
                    cell.width() as u8,
                    style(
                        cell.fg(),
                        cell.bg(),
                        flags,
                        cell.underline_color(),
                        cell.hyperlink(),
                    ),
                )
            })
            .collect(),
    }
}

fn style(
    fg: TermColor,
    bg: TermColor,
    flags: CellFlags,
    underline_color: Option<TermColor>,
    link: Option<&str>,
) -> Style {
    let bits = [
        flags.bold(),
        flags.faint(),
        flags.italic(),
        flags.contains(CellFlags::BLINK),
        flags.inverse(),
        flags.hidden(),
        flags.strike(),
        flags.contains(CellFlags::OVERLINE),
    ]
    .iter()
    .enumerate()
    .fold(0, |bits, (at, &on)| bits | u8::from(on) << at);
    let underline = match flags.underline_style() {
        UnderlineStyle::None => 0,
        UnderlineStyle::Single => 1,
        UnderlineStyle::Double => 2,
        UnderlineStyle::Curly => 3,
        UnderlineStyle::Dotted => 4,
        UnderlineStyle::Dashed => 5,
    };
    Style {
        fg,
        bg,
        flags: bits,
        underline,
        underline_color: underline_color
            .filter(|&colour| underline != 0 && colour != TermColor::Default),
        link: link.map(str::to_string),
    }
}

/// xterm's colour: its mode (0 default, 1 P16, 2 P256, 3 RGB) and value.
pub(crate) fn xterm_color(mode: i64, value: i64) -> TermColor {
    match mode {
        1 | 2 => TermColor::Indexed((value & 0xff) as u8),
        3 => TermColor::Rgb {
            r: (value >> 16 & 0xff) as u8,
            g: (value >> 8 & 0xff) as u8,
            b: (value & 0xff) as u8,
        },
        _ => TermColor::Default,
    }
}

/// xterm's raw underline colour (`extended.underlineColor`): 0
/// (`CM_DEFAULT`) and −1 are none.
pub(crate) fn xterm_underline_color(raw: i64) -> Option<TermColor> {
    (raw != 0 && raw != -1).then(|| xterm_color(raw >> 24 & 3, raw & 0xff_ffff))
}

//! The classes of a divergence from xterm: why keepdeck-vt may show
//! something else, each with its own predicate. A divergence no predicate
//! explains is unclassified, and a bug.

use std::collections::{BTreeMap, BTreeSet};

use super::{Item, Line, Marks, Shot, Shown, Style};
use crate::width::{self, CLUSTER_CAP};
use crate::{RowId, TermColor};

/// Why an item differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Class {
    /// Widths and clusters as Ink counts them, where xterm 5.5 counts
    /// by its Unicode version and joins only zero-width code points.
    Widths,
    /// Rows a width difference earlier in the output moved: the logical
    /// lines still match.
    Displaced,
    /// An alternate-screen cell xterm keeps past the width and shows again
    /// when it grows; keepdeck-vt cuts alternate lines to the width.
    Reflow,
    Improvement(Improvement),
    Unclassified,
}

/// Where keepdeck-vt differs from xterm on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Improvement {
    /// A cell holds at most 32 code points, a further joiner is dropped:
    /// xterm's cell grows without bound, which the fuzzing's invariants
    /// forbid.
    ClusterCap,
    /// xterm's ED1 in the last column clears the `wrapped` of ring line
    /// `y + 1` (a held line, not the screen row below the cursor) and throws
    /// or wraps to the top line on the last row; keepdeck-vt clears the
    /// screen row below, and never panics.
    Ed1WrapBelowCursor,
    /// With DECAWM off, xterm leaves a wide head whose tail a narrow
    /// character overwrote in the same run; keepdeck-vt blanks it, so no
    /// broken pair ever exists.
    WidePairHygiene,
    /// xterm's decoder loses the character whose UTF-8 sequence a chunk
    /// split after a held `0x80` (`E2 80 | …`: "…", "—", "’" vanish);
    /// keepdeck-vt counts held bytes by their number, so the split decodes.
    Utf8SplitAfter80,
    /// SGR 59 sets xterm's underline colour to −1 through a setter that
    /// keeps only the colour bits, so it reads back (and is drawn) as RGB
    /// white; keepdeck-vt returns to the text's colour, as SGR 59 means.
    Sgr59DefaultUnderline,
    /// xterm sets its alternate buffer's line limit on a resize only while
    /// the buffer holds lines: made shorter while the buffer is not shown,
    /// it keeps lines scrolled off its top, as many as the rows it lost, and
    /// a resize that gives it rows brings them back down. The alternate
    /// buffer has no scrollback, and keepdeck-vt's keeps none.
    AltKeepsNoHistory,
    /// SU on the main buffer with its region at the top sends the rows it
    /// scrolls into the history, as a line feed does; xterm drops them.
    SuToHistory,
    /// A row that comes to stand under another row than the one it wrapped
    /// from (IL, DL, SD, RI, a scroll that keeps no history), or under none
    /// (the alternate screen's first row a scroll moves up), no longer
    /// continues the row above; xterm keeps its wrapped flag, reads the two
    /// lines as one, and its reflow joins them.
    ContinuationCut,
}

impl Class {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Widths => "widths",
            Self::Displaced => "widths·displaced",
            Self::Reflow => "reflow",
            Self::Improvement(Improvement::ClusterCap) => "improvement:cluster-cap",
            Self::Improvement(Improvement::Ed1WrapBelowCursor) => {
                "improvement:ed1-wrap-below-cursor"
            }
            Self::Improvement(Improvement::WidePairHygiene) => "improvement:wide-pair-hygiene",
            Self::Improvement(Improvement::Utf8SplitAfter80) => "improvement:utf8-split-after-80",
            Self::Improvement(Improvement::Sgr59DefaultUnderline) => {
                "improvement:sgr59-default-underline"
            }
            Self::Improvement(Improvement::AltKeepsNoHistory) => "improvement:alt-keeps-no-history",
            Self::Improvement(Improvement::SuToHistory) => "improvement:su-to-history",
            Self::Improvement(Improvement::ContinuationCut) => "improvement:continuation-cut",
            Self::Unclassified => "unclassified",
        }
    }

    /// A class that moves later rows: displacement applies after it.
    fn shifts(self) -> bool {
        matches!(
            self,
            Self::Widths | Self::Improvement(Improvement::Utf8SplitAfter80)
        )
    }
}

/// The two sides at one compared point.
pub(crate) struct Frame<'a> {
    pub(crate) cols: usize,
    pub(crate) scrollback: usize,
    /// Our held rows' ids.
    pub(crate) ids: &'a [RowId],
    pub(crate) ours: &'a Shot,
    pub(crate) theirs: &'a Shot,
    /// xterm's width of every non-ASCII code point.
    pub(crate) widths: &'a BTreeMap<char, u8>,
}

/// Every item that differs at `frame`, with its class and both sides.
pub(crate) fn classify(frame: &Frame<'_>, marks: &mut Marks) -> Vec<(Item, Class, String)> {
    let (ours, theirs) = (frame.ours, frame.theirs);
    let mut found = Vec::new();
    if ours.alt != theirs.alt {
        found.push((
            Item::Buffer,
            Class::Unclassified,
            format!("ours alt {} xterm alt {}", ours.alt, theirs.alt),
        ));
        return found;
    }
    let rules = Rules {
        widths: frame.widths,
    };
    // A width the two sides count apart moved something since the last
    // point that matched.
    let moved = marks.displaced || marks.cursor_moved || !marks.written_moved.is_empty();
    let rows = rows(frame, &rules, marks);
    for (from_end, class, detail) in &rows.diverging {
        found.push((Item::Row(*from_end), *class, detail.clone()));
    }
    if ours.history != theirs.history {
        found.push((
            Item::History,
            unpaired_class(frame, marks),
            format!("ours {} xterm {}", ours.history, theirs.history),
        ));
    }
    if ours.cursor != theirs.cursor {
        let class = match cursor_class(frame, &rows) {
            Class::Unclassified
                if marks.cursor_moved && cursor_moved_along(frame, &rules, marks.drift) =>
            {
                Class::Displaced
            }
            class => class,
        };
        marks.cursor_moved |= class.shifts();
        found.push((
            Item::Cursor,
            class,
            format!("ours {:?} xterm {:?}", ours.cursor, theirs.cursor),
        ));
    } else {
        marks.cursor_moved = false;
    }
    if ours.modes != theirs.modes {
        found.push((
            Item::Modes,
            Class::Unclassified,
            format!("ours {:?} xterm {:?}", ours.modes, theirs.modes),
        ));
    }
    let cpr_only = ours.replies != theirs.replies
        && without_cprs(&ours.replies) == without_cprs(&theirs.replies);
    if ours.replies != theirs.replies {
        let cursor = found
            .iter()
            .find(|found| found.0 == Item::Cursor)
            .map(|found| found.1);
        let class = match cursor {
            Some(class @ (Class::Widths | Class::Displaced)) if cpr_only => class,
            _ => Class::Unclassified,
        };
        found.push((
            Item::Replies,
            class,
            format!(
                "ours {:?} xterm {:?}",
                String::from_utf8_lossy(&ours.replies),
                String::from_utf8_lossy(&theirs.replies)
            ),
        ));
    }
    if found.iter().any(|found| found.1.shifts()) {
        marks.displaced = true;
    }
    // Displacement: the rows, the history length, the cursor and a CPR
    // that still differ are re-read as logical lines.
    let movable = |item: &Item| match item {
        Item::Row(_) | Item::History | Item::Cursor => true,
        Item::Replies => cpr_only,
        Item::Buffer | Item::Modes => false,
    };
    let open = found
        .iter()
        .any(|found| found.1 == Class::Unclassified && movable(&found.0));
    if marks.displaced && open && displaced(frame, &rules, marks) {
        for found in &mut found {
            if found.1 == Class::Unclassified && movable(&found.0) {
                found.1 = Class::Displaced;
            }
        }
    }
    // The two sides scrolled a different number of times: their history
    // rows are read from the top.
    if moved && ours.history != theirs.history {
        for found in &mut found {
            if let (Item::Row(from_end), Class::Unclassified) = (&found.0, found.1) {
                if scrolled_apart(frame, &rules, *from_end) {
                    found.1 = Class::Displaced;
                }
            }
        }
    }
    // xterm's alternate buffer may have brought what it kept back down onto
    // its screen: the class holds where its rows and its cursor show it,
    // standing that many rows lower.
    if ours.alt && marks.alt_brought_back && brought_down(frame, &found).is_some() {
        let kept = Class::Improvement(Improvement::AltKeepsNoHistory);
        let mut cursor_kept = false;
        for found in &mut found {
            let screen_row = matches!(found.0, Item::Row(from_end) if from_end < screen_rows(ours));
            if found.1 == Class::Unclassified && (screen_row || found.0 == Item::Cursor) {
                found.1 = kept;
                cursor_kept |= found.0 == Item::Cursor;
            }
        }
        for found in &mut found {
            if found.0 == Item::Replies && found.1 == Class::Unclassified && cpr_only && cursor_kept
            {
                found.1 = kept;
            }
        }
    }
    // xterm's ED1 left a line's wrapped flag apart, and a width change since
    // rewrapped the lines each side's flags join.
    if marks.ed1_reflowed {
        for found in &mut found {
            if found.1 == Class::Unclassified && movable(&found.0) {
                found.1 = Class::Improvement(Improvement::Ed1WrapBelowCursor);
            }
        }
    }
    // SU sent our history rows xterm's dropped: the history read with them
    // taken out.
    let screen = screen_rows(ours);
    let open_history = |found: &(Item, Class, String)| {
        let history_row = matches!(found.0, Item::Row(from_end) if from_end >= screen);
        found.1 == Class::Unclassified && (history_row || found.0 == Item::History)
    };
    if found.iter().any(open_history) && su_kept(frame, &rules, marks) {
        for found in &mut found {
            if open_history(found) {
                found.1 = Class::Improvement(Improvement::SuToHistory);
            }
        }
    }
    // A row ours parted from the row above, xterm's still continuing it:
    // the row alone, but for the flag the same as xterm's; after a width
    // change, the lines xterm's join and ours keep apart, and what the join
    // moved. The alternate screen's first row parts wherever it stands.
    let cut = Class::Improvement(Improvement::ContinuationCut);
    let reflowed = marks.parted() && marks.moved_reflowed;
    if reflowed {
        let open =
            |found: &(Item, Class, String)| found.1 == Class::Unclassified && movable(&found.0);
        if found.iter().any(open) && joined_apart(frame, &rules, marks) {
            for found in &mut found {
                if open(found) {
                    found.1 = cut;
                }
            }
        }
    }
    for found in &mut found {
        if let (Item::Row(from_end), Class::Unclassified) = (&found.0, found.1) {
            let may_part = (marks.parted() && !reflowed) || alt_first_row(frame, *from_end);
            if may_part && parted_row(frame, *from_end) {
                found.1 = cut;
            }
        }
    }
    let unclassified = found.iter().any(|found| found.1 == Class::Unclassified);
    marks.ed1_shown = !unclassified
        && found
            .iter()
            .any(|found| found.1 == Class::Improvement(Improvement::Ed1WrapBelowCursor));
    if found.is_empty() {
        marks.displaced = false;
        marks.written_moved.clear();
        marks.drift = 0;
        marks.su_sent.clear();
        marks.rows_moved = false;
        marks.moved_reflowed = false;
        marks.region_set = marks.region_bounded;
        marks.parted_widths.clear();
        if marks.region_set {
            marks.parted_widths.insert(frame.cols);
        }
    }
    found
}

/// The screen rows a shot shows.
fn screen_rows(shot: &Shot) -> usize {
    shot.lines.len() - shot.history
}

/// How many rows xterm's alternate buffer brought down onto its screen,
/// when that explains every screen row and the cursor still unclassified:
/// the least `down` for which every cell (and wrapped flag) where such a
/// row of ours differs from xterm's is the one xterm shows `down` rows
/// lower (a blank in default attributes past xterm's screen) — what was
/// written since landed in the same place on both — and the cursor is
/// `down` rows lower on xterm's.
fn brought_down(frame: &Frame<'_>, found: &[(Item, Class, String)]) -> Option<usize> {
    let (ours, theirs) = (frame.ours, frame.theirs);
    let rows = screen_rows(ours);
    if screen_rows(theirs) != rows {
        return None;
    }
    let (our_screen, their_screen) = (&ours.lines[ours.history..], &theirs.lines[theirs.history..]);
    let open: Vec<&Item> = found
        .iter()
        .filter(|found| found.1 == Class::Unclassified)
        .map(|found| &found.0)
        .filter(|item| {
            matches!(item, Item::Row(from_end) if *from_end < rows) || **item == Item::Cursor
        })
        .collect();
    if open.is_empty() {
        return None;
    }
    (1..rows).find(|&down| {
        open.iter().all(|item| match item {
            Item::Row(from_end) => {
                let at = rows - 1 - from_end;
                let (mine, beside, lower) = (
                    &our_screen[at],
                    &their_screen[at],
                    their_screen.get(at + down),
                );
                let wrapped = mine.wrapped == beside.wrapped
                    || mine.wrapped == lower.is_some_and(|lower| lower.wrapped);
                wrapped
                    && mine.cells.iter().enumerate().all(|(col, cell)| {
                        Some(cell) == beside.cells.get(col)
                            || match lower {
                                Some(lower) => Some(cell) == lower.cells.get(col),
                                None => is_plain_blank(cell),
                            }
                    })
            }
            _ => {
                let (ours, theirs) = (ours.cursor, theirs.cursor);
                ours.y + down == theirs.y && (ours.x, ours.hidden) == (theirs.x, theirs.hidden)
            }
        })
    })
}

/// The rows compared: each held line's pair, aligned from the last.
struct Rows {
    /// Per pair from the last: the column from which it is `widths`.
    widths: Vec<Option<usize>>,
    diverging: Vec<(usize, Class, String)>,
}

fn rows(frame: &Frame<'_>, rules: &Rules<'_>, marks: &mut Marks) -> Rows {
    let (ours, theirs) = (&frame.ours.lines, &frame.theirs.lines);
    let count = ours.len().max(theirs.len());
    let pair = |from_end: usize| {
        let at = |lines: &[Line]| (from_end < lines.len()).then(|| lines.len() - 1 - from_end);
        (
            at(ours).map(|index| (&ours[index], frame.ids[index])),
            at(theirs).map(|index| &theirs[index]),
        )
    };
    let mut widths = vec![None; count];
    let mut diverging = Vec::new();
    let (mut above_widths, mut above_utf8) = (None, None);
    // Top to bottom, so a row knows whether the one it continues is tainted.
    for from_end in (0..count).rev() {
        let (ours, theirs) = pair(from_end);
        let continues =
            ours.is_some_and(|(line, _)| line.wrapped) || theirs.is_some_and(|line| line.wrapped);
        let (taint, utf8) = match (ours, theirs) {
            (Some((ours, number)), Some(theirs)) => (
                if continues && above_widths.is_some() {
                    Some(0)
                } else {
                    (0..frame.cols)
                        .find(|&col| {
                            rules.widths_cell(&ours.cells, &theirs.cells, col)
                                && !is_hygiene_cell(&ours.cells, &theirs.cells, col)
                        })
                        .into_iter()
                        .chain(marks.tainted.get(&(frame.ours.alt, number)).copied())
                        .min()
                },
                if continues && above_utf8.is_some() {
                    Some(0)
                } else {
                    marks
                        .utf8
                        .iter()
                        .filter(|mark| mark.0 == number)
                        .map(|mark| mark.1)
                        .min()
                },
            ),
            _ => (None, None),
        };
        widths[from_end] = taint;
        (above_widths, above_utf8) = (taint, utf8);
        let differs = match (ours, theirs) {
            (Some((ours, _)), Some(theirs)) => ours != theirs,
            _ => true,
        };
        if let (Some((_, number)), Some(_)) = (ours, theirs) {
            let key = (frame.ours.alt, number);
            match taint {
                Some(col) if differs => {
                    marks.tainted.insert(key, col);
                }
                _ if !differs => {
                    marks.tainted.remove(&key);
                }
                _ => {}
            }
        }
        if !differs {
            continue;
        }
        let (class, detail) = match (ours, theirs) {
            (Some((ours, number)), Some(theirs)) => (
                match row_class(marks, frame.ours.alt, ours, theirs, number, taint, utf8) {
                    Class::Unclassified
                        if marks
                            .written_moved
                            .get(&(frame.ours.alt, number))
                            .is_some_and(|&drift| {
                                moved_along(rules, &ours.cells, &theirs.cells, drift)
                            }) =>
                    {
                        Class::Displaced
                    }
                    class => class,
                },
                format!(
                    "ours {} xterm {}{}",
                    describe(ours),
                    describe(theirs),
                    first_difference(ours, theirs)
                ),
            ),
            (Some((ours, _)), None) => (
                unpaired_class(frame, marks),
                format!("ours {} xterm none", describe(ours)),
            ),
            (None, Some(theirs)) => (
                unpaired_class(frame, marks),
                format!("ours none xterm {}", describe(theirs)),
            ),
            (None, None) => continue,
        };
        diverging.push((from_end, class, detail));
    }
    Rows { widths, diverging }
}

/// The class of a line one side holds and the other does not, and of the
/// history lengths that differ, before the logical lines are read: xterm's
/// alternate buffer keeping lines (`alt-keeps-no-history`).
fn unpaired_class(frame: &Frame<'_>, marks: &Marks) -> Class {
    if frame.ours.alt && marks.alt_kept && frame.ours.history == 0 && frame.theirs.history > 0 {
        Class::Improvement(Improvement::AltKeepsNoHistory)
    } else {
        Class::Unclassified
    }
}

/// Whether a row pair is one a cursor a width moved explains: explained
/// as it stands, or apart by no more than a move of `drift` columns makes
/// it (see `drifted`).
fn moved_along(rules: &Rules<'_>, ours: &[Shown], theirs: &[Shown], drift: usize) -> bool {
    rules.explained(ours, theirs) || drifted(ours, theirs, drift)
}

/// Whether two cell runs are what one run becomes when what it holds moves
/// by at most `drift` columns: equal once at most `2 * drift` cells are
/// taken out of the two (a move of `k` columns opens `k` cells on one side
/// and pushes `k` off or over on the other). Some drift is needed: cells
/// that nothing printed can have moved are not explained by it.
fn drifted(ours: &[Shown], theirs: &[Shown], drift: usize) -> bool {
    if drift == 0 {
        return false;
    }
    let budget = drift.saturating_mul(2);
    let same = ours.iter().zip(theirs).take_while(|(a, b)| a == b).count();
    let (ours, theirs) = (&ours[same..], &theirs[same..]);
    let same = ours
        .iter()
        .rev()
        .zip(theirs.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (ours, theirs) = (&ours[..ours.len() - same], &theirs[..theirs.len() - same]);
    if ours.len() + theirs.len() <= budget {
        return true;
    }
    if ours.len().abs_diff(theirs.len()) > budget {
        return false;
    }
    // Cells taken out to match `ours[..i]` with `theirs[..j]`, within the
    // band `|i - j| <= budget`; a row at a time.
    let far = usize::MAX / 2;
    let mut row: Vec<usize> = (0..=theirs.len())
        .map(|j| if j <= budget { j } else { far })
        .collect();
    for (i, mine) in ours.iter().enumerate() {
        let i = i + 1;
        let (low, high) = (i.saturating_sub(budget), (i + budget).min(theirs.len()));
        let mut next = vec![far; theirs.len() + 1];
        if low == 0 {
            next[0] = i;
        }
        for j in low.max(1)..=high {
            next[j] = if *mine == theirs[j - 1] {
                row[j - 1]
            } else {
                row[j].min(next[j - 1]) + 1
            };
        }
        row = next;
    }
    row[theirs.len()] <= budget
}

/// Whether the rows the two cursors stand on are a pair a moved cursor
/// explains.
fn cursor_moved_along(frame: &Frame<'_>, rules: &Rules<'_>, drift: usize) -> bool {
    fn row(shot: &Shot) -> Option<&Line> {
        shot.lines.get(shot.history + shot.cursor.y)
    }
    let (ours, theirs) = (frame.ours.cursor, frame.theirs.cursor);
    let within = ours.y != theirs.y || ours.x.abs_diff(theirs.x) <= drift;
    within
        && match (row(frame.ours), row(frame.theirs)) {
            (Some(ours), Some(theirs)) => moved_along(rules, &ours.cells, &theirs.cells, drift),
            _ => false,
        }
}

/// The class of a row pair that differs: every difference must have one,
/// and the first names the row's.
fn row_class(
    marks: &Marks,
    alt: bool,
    ours: &Line,
    theirs: &Line,
    number: RowId,
    taint: Option<usize>,
    utf8: Option<usize>,
) -> Class {
    let from = |start: Option<usize>, col: usize| start.is_some_and(|start| start <= col);
    let mut classes = Vec::new();
    if ours.wrapped != theirs.wrapped {
        classes.push(if from(taint, 0) {
            Class::Widths
        } else if from(utf8, 0) {
            Class::Improvement(Improvement::Utf8SplitAfter80)
        } else if marks.ed1.contains(&number) {
            Class::Improvement(Improvement::Ed1WrapBelowCursor)
        } else {
            Class::Unclassified
        });
    }
    let len = ours.cells.len().max(theirs.cells.len());
    for col in 0..len {
        if ours.cells.get(col) == theirs.cells.get(col) {
            continue;
        }
        classes.push(if is_hygiene_cell(&ours.cells, &theirs.cells, col) {
            Class::Improvement(Improvement::WidePairHygiene)
        } else if from(taint, col) {
            Class::Widths
        } else if from(utf8, col) {
            Class::Improvement(Improvement::Utf8SplitAfter80)
        } else if is_reflow_cell(marks, number, ours, col) {
            Class::Reflow
        } else if is_capped_cell(ours, theirs, col) {
            Class::Improvement(Improvement::ClusterCap)
        } else if marks.sgr59.contains(&(alt, number)) && is_sgr59_cell(ours, theirs, col) {
            Class::Improvement(Improvement::Sgr59DefaultUnderline)
        } else {
            Class::Unclassified
        });
    }
    if classes.contains(&Class::Unclassified) {
        Class::Unclassified
    } else {
        classes.first().copied().unwrap_or(Class::Unclassified)
    }
}

/// `reflow`: a cell at or past the alternate buffer's narrowest width since
/// it was entered (there is none on the main buffer), less the cells its
/// line moved left since, a blank in default attributes on our side.
fn is_reflow_cell(marks: &Marks, number: RowId, ours: &Line, col: usize) -> bool {
    let shift = marks.alt_shift_all + marks.alt_shifts.get(&number).copied().unwrap_or(0);
    marks
        .narrowest
        .is_some_and(|narrowest| col + shift >= narrowest)
        && ours.cells.get(col).is_some_and(is_plain_blank)
}

/// `wide-pair-hygiene`: xterm has half a wide pair at `col`, where ours has
/// a blank — a head with no tail after it, or a tail with no head before —
/// or xterm has blanked the tail of a pair ours holds whole (its print run
/// ended with DECAWM off on the tail of the last column's pair).
fn is_hygiene_cell(ours: &[Shown], theirs: &[Shown], col: usize) -> bool {
    let cell = |col: usize| theirs.get(col);
    let is_head = |col: usize| cell(col).is_some_and(|cell| cell.width == 2);
    let is_tail =
        |cell: Option<&Shown>| cell.is_some_and(|cell| cell.width == 0 && cell.chars.is_empty());
    let orphan = (is_head(col) && !is_tail(cell(col + 1)))
        || (is_tail(cell(col)) && !col.checked_sub(1).is_some_and(is_head));
    let tail_blanked = col
        .checked_sub(1)
        .is_some_and(|head| is_head(head) && ours.get(head) == cell(head))
        && is_tail(ours.get(col))
        && !is_tail(cell(col));
    (orphan && ours.get(col).is_some_and(Shown::is_blank)) || tail_blanked
}

/// `cluster-cap`: xterm's cell holds more than 32 code points, ours its
/// first 32.
fn is_capped_cell(ours: &Line, theirs: &Line, col: usize) -> bool {
    match (ours.cells.get(col), theirs.cells.get(col)) {
        (Some(ours), Some(theirs)) => {
            theirs.chars.len() > CLUSTER_CAP
                && ours.chars == theirs.chars[..CLUSTER_CAP]
                && (ours.width, &ours.style) == (theirs.width, &theirs.style)
        }
        _ => false,
    }
}

/// `sgr59-default-underline`: the cells differ only in the underline
/// colour, xterm's RGB white (SGR 59's −1 cut to its colour bits) where ours
/// has none.
fn is_sgr59_cell(ours: &Line, theirs: &Line, col: usize) -> bool {
    match (ours.cells.get(col), theirs.cells.get(col)) {
        (Some(ours), Some(theirs)) => {
            let white = TermColor::Rgb {
                r: 255,
                g: 255,
                b: 255,
            };
            let reset = Shown {
                style: Style {
                    underline_color: Some(white),
                    ..ours.style.clone()
                },
                ..ours.clone()
            };
            ours.style.underline_color.is_none() && reset == *theirs
        }
        _ => false,
    }
}

/// The cursor is `widths` on a screen row that is `widths` at or before
/// both its columns.
fn cursor_class(frame: &Frame<'_>, rows: &Rows) -> Class {
    let (ours, theirs) = (frame.ours.cursor, frame.theirs.cursor);
    let screen = frame.ours.lines.len() - frame.ours.history;
    if ours.hidden != theirs.hidden || ours.y != theirs.y || ours.y >= screen {
        return Class::Unclassified;
    }
    let from_end = screen - 1 - ours.y;
    match rows.widths.get(from_end) {
        Some(Some(start)) if *start <= ours.x.min(theirs.x) => Class::Widths,
        _ => Class::Unclassified,
    }
}

/// `bytes` without its cursor position reports (`CSI r ; c R`,
/// `CSI ? r ; c R`).
fn without_cprs(bytes: &[u8]) -> Vec<u8> {
    let mut kept = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"\x1b[") {
            let body = &bytes[at + 2..];
            let body_at = usize::from(body.first() == Some(&b'?'));
            let len = body[body_at..]
                .iter()
                .take_while(|&&byte| byte.is_ascii_digit() || byte == b';')
                .count();
            if body.get(body_at + len) == Some(&b'R') {
                at += 2 + body_at + len + 1;
                continue;
            }
        }
        kept.push(bytes[at]);
        at += 1;
    }
    kept
}

/// Displacement: both sides' logical lines, aligned from the last, match
/// pair by pair (or hold a widths or the split cell, or are a moved line
/// within its drift), and the lines one side has more of lie at the top,
/// which the other side's history limit took. A pair is read with its
/// leading blanks cut: a width that moved the cursor moves what it writes
/// along the row. An empty line one side holds and the other does not is
/// passed over, as many as the drift: a line a width wrapped onto a row
/// more scrolls a row more, and a cursor moved by rows (CPL, CUU) then
/// lands beside other lines.
pub(crate) fn displaced(frame: &Frame<'_>, rules: &Rules<'_>, marks: &Marks) -> bool {
    let ours = logical(&frame.ours.lines, Some(frame.ids));
    let theirs = logical(&frame.theirs.lines, None);
    let at_limit = |shot: &Shot| at_limit(shot, frame.scrollback);
    let pairs = |at_ours: usize, at_theirs: usize| {
        let (ours, theirs) = (&ours[at_ours], &theirs[at_theirs]);
        let split = ours
            .numbers
            .iter()
            .any(|number| marks.utf8.iter().any(|mark| mark.0 == *number));
        let drift = ours
            .numbers
            .iter()
            .filter_map(|number| marks.written_moved.get(&(frame.ours.alt, *number)))
            .max();
        // A side's first line that lost its start pairs only as much as it
        // still holds, from the end.
        let (mut mine, mut xterm) = (&ours.cells[..], &theirs.cells[..]);
        if at_theirs == 0 {
            mine = as_held(mine, xterm.len(), lost_start(frame.theirs));
        }
        if at_ours == 0 {
            xterm = as_held(xterm, mine.len(), lost_start(frame.ours));
        }
        split
            || rules.explained(mine, xterm)
            || rules.explained(leading_blanks_cut(mine), leading_blanks_cut(xterm))
            || drift.is_some_and(|&drift| drifted(mine, xterm, drift))
    };
    let empty = |line: &Logical| line.cells.is_empty();
    let mut passes = marks.drift;
    let (mut left_ours, mut left_theirs) = (ours.len(), theirs.len());
    while left_ours > 0 && left_theirs > 0 {
        let (at_ours, at_theirs) = (left_ours - 1, left_theirs - 1);
        if pairs(at_ours, at_theirs) {
            (left_ours, left_theirs) = (at_ours, at_theirs);
        } else if passes > 0 && empty(&ours[at_ours]) {
            (left_ours, passes) = (at_ours, passes - 1);
        } else if passes > 0 && empty(&theirs[at_theirs]) {
            (left_theirs, passes) = (at_theirs, passes - 1);
        } else {
            return false;
        }
    }
    let above = |left: usize, lines: &[Logical]| {
        lines[..left].iter().filter(|line| !empty(line)).count() == 0 && left <= passes
    };
    match (left_ours, left_theirs) {
        (0, 0) => true,
        (left, 0) => at_limit(frame.theirs) || above(left, &ours),
        (0, left) => at_limit(frame.ours) || above(left, &theirs),
        _ => false,
    }
}

/// `su-to-history`: our history holds lines an SU sent, which xterm's SU
/// drops, and with them taken out it is xterm's: line for line from the
/// last, each the same or apart in widths only, xterm's holding more above
/// only where ours is at its limit and evicted them. A row SU sent is a
/// line or a piece of one, which a reflow keeps.
fn su_kept(frame: &Frame<'_>, rules: &Rules<'_>, marks: &Marks) -> bool {
    let (ours, theirs) = (frame.ours, frame.theirs);
    if ours.alt {
        return false;
    }
    let held = logical(&ours.lines[..ours.history], Some(frame.ids));
    let sent = |line: &Logical| su_sent(line, marks);
    let mine: Vec<&Logical> = held.iter().filter(|line| !sent(line)).collect();
    let xterm = logical(&theirs.lines[..theirs.history], None);
    if mine.len() == held.len() || mine.len() > xterm.len() {
        return false;
    }
    let above = xterm.len() - mine.len();
    let ours_first = held.first().is_some_and(|line| !sent(line));
    let paired = mine.iter().enumerate().all(|(at, line)| {
        let (mut mine, mut xterm) = (&line.cells[..], &xterm[above + at].cells[..]);
        if above + at == 0 {
            mine = as_held(mine, xterm.len(), lost_start(theirs));
        }
        if at == 0 && ours_first {
            xterm = as_held(xterm, mine.len(), lost_start(ours));
        }
        rules.explained(mine, xterm)
    });
    paired && (above == 0 || at_limit(ours, frame.scrollback))
}

/// Whether an SU sent our logical line `line` into the history.
fn su_sent(line: &Logical, marks: &Marks) -> bool {
    line.numbers
        .iter()
        .any(|id| marks.su_sent.contains(&id.line))
}

/// Whether `shot`'s first held row continues a line: the line lost its
/// start (scrolled off, erased by ED 3).
fn lost_start(shot: &Shot) -> bool {
    shot.lines.first().is_some_and(|line| line.wrapped)
}

/// What a side whose first line lost its start, `held` cells long, holds
/// of the other side's `line`: its last cells.
fn as_held(line: &[Shown], held: usize, lost_start: bool) -> &[Shown] {
    if lost_start && held < line.len() {
        &line[line.len() - held..]
    } else {
        line
    }
}

/// `continuation-cut` before a width change: row `from_end` is the same on
/// both sides but that xterm's continues the row above and ours does not.
fn parted_row(frame: &Frame<'_>, from_end: usize) -> bool {
    fn line(shot: &Shot, from_end: usize) -> Option<&Line> {
        let at = shot.lines.len().checked_sub(from_end + 1)?;
        Some(&shot.lines[at])
    }
    match (line(frame.ours, from_end), line(frame.theirs, from_end)) {
        (Some(ours), Some(theirs)) => !ours.wrapped && theirs.wrapped && ours.cells == theirs.cells,
        _ => false,
    }
}

/// Whether row `from_end` is the alternate screen's first, under no row of
/// ours. xterm's continues a row there only after a scroll or a DL moved it
/// up, the row it continued gone; ours starts a line there.
fn alt_first_row(frame: &Frame<'_>, from_end: usize) -> bool {
    frame.ours.alt && from_end + 1 == frame.ours.lines.len()
}

/// `continuation-cut` after a width change: xterm's logical lines, from the
/// top, are ours (but the lines an SU sent, which xterm's drops), but that
/// some of xterm's are two or more of ours in a row joined, one at least.
/// Each of ours but the last is followed in xterm's by blanks to the end of
/// a row at a width the screen had since rows could part (an empty line
/// takes one row of blanks at least), then the next; the last is the same
/// or apart in widths only.
fn joined_apart(frame: &Frame<'_>, rules: &Rules<'_>, marks: &Marks) -> bool {
    let ours = logical(&frame.ours.lines, Some(frame.ids));
    let theirs = logical(&frame.theirs.lines, None);
    let mut mine = ours
        .iter()
        .filter(|line| !su_sent(line, marks))
        .map(|line| line.cells.as_slice())
        .peekable();
    let mut joined = false;
    for line in &theirs {
        let whole = line.cells.as_slice();
        let Some(mut cells) = mine.next() else {
            return false;
        };
        let mut at = 0;
        loop {
            let rest = &whole[at..];
            if rest == cells {
                break;
            }
            let next = rest
                .starts_with(cells)
                .then(|| mine.peek().copied())
                .flatten()
                .and_then(|next| {
                    let end = at + cells.len();
                    let start = row_end(whole, at, end, next, &marks.parted_widths)?;
                    Some((start, next))
                });
            match next {
                Some((start, next)) => {
                    mine.next();
                    (at, cells) = (start, next);
                    joined = true;
                }
                None if rules.explained(cells, rest) => break,
                None => return false,
            }
        }
    }
    joined && mine.next().is_none()
}

/// Where `next`, the line after one of ours that runs `at..end` of xterm's
/// joined line `whole`, starts in it: after the blanks that follow, at the
/// end of a row at one of `widths`, the row not empty.
fn row_end(
    whole: &[Shown],
    at: usize,
    end: usize,
    next: &[Shown],
    widths: &BTreeSet<usize>,
) -> Option<usize> {
    let blanks = whole[end..].iter().take_while(|cell| is_plain_blank(cell));
    let last = end + blanks.count();
    let row_ends =
        |start: &usize| *start > at && widths.iter().any(|&width| start.is_multiple_of(width));
    if next.is_empty() {
        return (end..=last).find(row_ends);
    }
    // `next`'s own leading blanks are its own.
    let own = next.iter().take_while(|cell| is_plain_blank(cell)).count();
    last.checked_sub(own)
        .filter(|start| *start >= end && row_ends(start))
}

/// Whether `shot`'s history holds all it can: the alternate buffer keeps
/// none, so what scrolls off it is gone.
fn at_limit(shot: &Shot, scrollback: usize) -> bool {
    shot.alt || shot.history >= scrollback
}

/// Whether row `from_end`, a history row of both sides that scrolled a
/// different number of times with neither history at its limit, matches
/// the other side's row at the same index from the top (or holds a widths
/// cell): both histories start at the same line.
fn scrolled_apart(frame: &Frame<'_>, rules: &Rules<'_>, from_end: usize) -> bool {
    let (ours, theirs) = (frame.ours, frame.theirs);
    if at_limit(ours, frame.scrollback) || at_limit(theirs, frame.scrollback) {
        return false;
    }
    let Some(index) = ours.lines.len().checked_sub(from_end + 1) else {
        return false;
    };
    if index >= ours.history.min(theirs.history) {
        return false;
    }
    let (ours, theirs) = (&ours.lines[index], &theirs.lines[index]);
    ours == theirs || (ours.cells != theirs.cells && rules.explained(&ours.cells, &theirs.cells))
}

/// Whether `cell` is a blank in default attributes.
fn is_plain_blank(cell: &Shown) -> bool {
    cell.is_blank() && cell.style == Style::default()
}

/// `cells` from the first that is not a blank in default attributes: a
/// cursor a width moved writes the same text further along.
fn leading_blanks_cut(cells: &[Shown]) -> &[Shown] {
    let start = cells
        .iter()
        .position(|cell| !is_plain_blank(cell))
        .unwrap_or(cells.len());
    &cells[start..]
}

/// A logical line: its rows' cells joined, and our rows' ids.
struct Logical {
    cells: Vec<Shown>,
    numbers: Vec<RowId>,
}

/// The logical lines of `lines`: rows joined while they continue, without
/// the empty cells a wide character left when it wrapped (one for xterm's;
/// up to the cluster's span less one for ours), without trailing blanks in
/// default attributes; empty lines at the end dropped. `ids` names our
/// rows.
fn logical(lines: &[Line], ids: Option<&[RowId]>) -> Vec<Logical> {
    let mut out: Vec<Logical> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if index == 0 || !line.wrapped {
            out.push(Logical {
                cells: Vec::new(),
                numbers: Vec::new(),
            });
        }
        let mut cells = &line.cells[..];
        let gap = lines
            .get(index + 1)
            .filter(|next| next.wrapped)
            .and_then(|next| next.cells.first())
            .filter(|head| head.width == 2)
            .map_or(0, |head| match ids {
                Some(_) => span(head, cells.len()) - 1,
                None => 1,
            });
        let left = cells
            .iter()
            .rev()
            .take(gap)
            .take_while(|cell| cell.is_blank())
            .count();
        cells = &cells[..cells.len() - left];
        if let Some(last) = out.last_mut() {
            last.cells.extend_from_slice(cells);
            if let Some(ids) = ids {
                last.numbers.push(ids[index]);
            }
        }
    }
    for line in &mut out {
        while line.cells.last().is_some_and(is_plain_blank) {
            line.cells.pop();
        }
    }
    while out.last().is_some_and(|line| line.cells.is_empty()) {
        out.pop();
    }
    out
}

/// The columns our cluster at `head` takes on a row of `cols`.
fn span(head: &Shown, cols: usize) -> usize {
    width::span(&head.chars.iter().collect::<String>(), cols)
}

/// The `widths` rules, over xterm's widths.
pub(crate) struct Rules<'a> {
    pub(crate) widths: &'a BTreeMap<char, u8>,
}

impl Rules<'_> {
    /// xterm's width of `c`, when known.
    pub(super) fn xterm(&self, c: char) -> Option<usize> {
        if c.is_ascii() {
            return Some(usize::from(!c.is_ascii_control()));
        }
        self.widths.get(&c).map(|&width| usize::from(width))
    }

    /// Whether the cells at `col` are a widths cell: on either side,
    /// 1. their widths differ, and a cell's cluster is one Ink and xterm
    ///    measure apart (Ink's span against xterm's width of its first code
    ///    point);
    /// 2. a code point is measured differently by xterm and by Ink alone;
    /// 3. the cluster is grouped differently and the two sides' cluster
    ///    rules (UAX #29 here, xterm's zero-width joins) explain each parting
    ///    code point — read on both cells, or on xterm's alone when ours was
    ///    written over since, or on xterm's cell and the one beside it,
    ///    which UAX #29 reads as one cluster;
    /// 4. ours is padding of a cluster over two columns.
    pub(crate) fn widths_cell(&self, ours: &[Shown], theirs: &[Shown], col: usize) -> bool {
        let (mine, xterm) = (ours.get(col), theirs.get(col));
        if let (Some(mine), Some(xterm)) = (mine, xterm) {
            if mine.width != xterm.width && (self.spans_apart(mine) || self.spans_apart(xterm)) {
                return true;
            }
        }
        let measured_apart = |cell: &Shown| {
            cell.chars.iter().any(|&c| {
                let mut utf8 = [0; 4];
                self.xterm(c)
                    .is_some_and(|width| width != width::ink_width(c.encode_utf8(&mut utf8)))
            })
        };
        if mine.is_some_and(measured_apart) || xterm.is_some_and(measured_apart) {
            return true;
        }
        if let (Some(mine), Some(xterm)) = (mine, xterm) {
            if mine.chars != xterm.chars && self.grouping_explained(ours, col, mine, xterm) {
                return true;
            }
        }
        xterm_split(theirs, col) || is_padding(ours, col)
    }

    /// Whether two cell runs differ only where the classes explain: the
    /// same, or holding a widths cell (which moves what follows it), or
    /// apart only in `wide-pair-hygiene` cells.
    fn explained(&self, ours: &[Shown], theirs: &[Shown]) -> bool {
        let len = ours.len().max(theirs.len());
        ours == theirs
            || (0..len).any(|col| self.widths_cell(ours, theirs, col))
            || (0..len)
                .all(|col| ours.get(col) == theirs.get(col) || is_hygiene_cell(ours, theirs, col))
    }

    /// Whether Ink and xterm give `cell`'s cluster a different number of
    /// columns: Ink's span of the cluster (one or two cells) against xterm's
    /// width of its first code point.
    fn spans_apart(&self, cell: &Shown) -> bool {
        let Some(&first) = cell.chars.first() else {
            return false;
        };
        let cluster: String = cell.chars.iter().collect();
        let ink = width::span(&cluster, 2);
        self.xterm(first).is_some_and(|xterm| xterm != ink)
    }

    /// Rule 3 on xterm's cell alone, when the cells share no first code
    /// point (ours was written over since): it starts with a code point it
    /// gives columns of its own and UAX #29 joins to whatever is before it
    /// (3a), or holds after its first a zero-width one UAX #29 does not join
    /// (3b).
    fn xterm_grouped_apart(&self, cell: &Shown) -> bool {
        let mut scratch = String::new();
        let split_off = cell.chars.first().is_some_and(|&d| {
            self.xterm(d).is_some_and(|width| width != 0)
                && ['a', '\u{1100}', '\u{ac00}']
                    .iter()
                    .any(|&base| width::joins(&mut scratch, [base], d))
        });
        let joined = (1..cell.chars.len()).any(|at| {
            let d = cell.chars[at];
            self.xterm(d) == Some(0)
                && !width::joins(&mut scratch, cell.chars[..at].iter().copied(), d)
        });
        split_off || joined
    }

    /// Rule 3: the two cells hold a common prefix and part after it; ours
    /// holding `d` after it is (a) a UAX #29 join of a code point xterm
    /// gives a cell of its own; xterm holding `d` after it is (b) a
    /// zero-width code point UAX #29 does not join, which ours has in a cell
    /// of its own or dropped as a lone default-ignorable.
    fn grouping_explained(&self, ours: &[Shown], col: usize, mine: &Shown, xterm: &Shown) -> bool {
        let common = mine
            .chars
            .iter()
            .zip(&xterm.chars)
            .take_while(|(a, b)| a == b)
            .count();
        if common == 0 {
            return self.xterm_grouped_apart(xterm);
        }
        let prefix = &mine.chars[..common];
        let mut scratch = String::new();
        let mut joins = |d: char| width::joins(&mut scratch, prefix.iter().copied(), d);
        let ours_part = mine
            .chars
            .get(common)
            .map(|&d| joins(d) && self.xterm(d).is_some_and(|width| width != 0));
        let theirs_part = xterm.chars.get(common).map(|&d| {
            let own_cell = ours[col + 1..]
                .iter()
                .find(|cell| !cell.chars.is_empty())
                .is_some_and(|cell| cell.chars.first() == Some(&d));
            self.xterm(d) == Some(0) && !joins(d) && (own_cell || width::is_default_ignorable(d))
        });
        match (ours_part, theirs_part) {
            (None, None) => false,
            (ours, theirs) => ours.unwrap_or(true) && theirs.unwrap_or(true),
        }
    }
}

/// Rule 3 across xterm's cells: the cluster at `col` and the one right
/// after it, or the one right before it and this one, are one cluster for
/// UAX #29 that xterm gave cells of their own (a ZWJ sequence, jamo).
fn xterm_split(theirs: &[Shown], col: usize) -> bool {
    let joins_next = |at: usize| {
        let Some(cell) = theirs.get(at).filter(|cell| !cell.chars.is_empty()) else {
            return false;
        };
        let next = at + usize::from(cell.width.max(1));
        theirs
            .get(next)
            .and_then(|next| next.chars.first())
            .is_some_and(|&d| width::joins(&mut String::new(), cell.chars.iter().copied(), d))
    };
    let before = (1..=2)
        .filter_map(|back| col.checked_sub(back))
        .find(|&at| {
            theirs
                .get(at)
                .is_some_and(|cell| at + usize::from(cell.width.max(1)) == col)
        });
    joins_next(col) || before.is_some_and(joins_next)
}

/// Rule 4: our cell at `col` is a blank past the second column of a cluster
/// whose span is over two.
fn is_padding(ours: &[Shown], col: usize) -> bool {
    if !ours.get(col).is_some_and(Shown::is_blank) {
        return false;
    }
    (col.saturating_sub(64)..col.saturating_sub(1))
        .rev()
        .find(|&head| ours[head].width == 2)
        .is_some_and(|head| {
            let span = span(&ours[head], ours.len());
            span > 2 && col >= head + 2 && col < head + span
        })
}

/// The first cell that differs, for a report.
fn first_difference(ours: &Line, theirs: &Line) -> String {
    (0..ours.cells.len().max(theirs.cells.len()))
        .find(|&col| ours.cells.get(col) != theirs.cells.get(col))
        .map_or_else(String::new, |col| {
            format!(
                "; at {col} ours {:?} xterm {:?}",
                ours.cells.get(col),
                theirs.cells.get(col)
            )
        })
}

/// A line, short, for a report.
fn describe(line: &Line) -> String {
    let text: String = line
        .cells
        .iter()
        .map(|cell| match cell.chars.first() {
            Some(_) => cell.chars.iter().collect::<String>(),
            None if cell.width == 0 => String::new(),
            None => " ".to_string(),
        })
        .collect();
    format!(
        "{}{:?}",
        if line.wrapped { "wrapped " } else { "" },
        text.trim_end()
    )
}

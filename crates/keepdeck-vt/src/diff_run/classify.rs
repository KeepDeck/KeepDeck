//! The classes of a divergence from xterm: why keepdeck-vt may show
//! something else, each with its own predicate. A divergence no predicate
//! explains is unclassified, and a bug.

use std::collections::BTreeMap;

use super::{Item, Line, Marks, Shot, Shown, Style};
use crate::width::{self, CLUSTER_CAP};
use crate::TermColor;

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
    /// Our first held line's number.
    pub(crate) first: u64,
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
            Class::Unclassified if marks.cursor_moved => Class::Displaced,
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
    // xterm's alternate buffer brought what it kept back down onto its
    // screen: what follows lands apart.
    if ours.alt && marks.alt_brought_back {
        for found in &mut found {
            if found.1 == Class::Unclassified && movable(&found.0) {
                found.1 = Class::Improvement(Improvement::AltKeepsNoHistory);
            }
        }
    }
    if found.is_empty() {
        marks.displaced = false;
        marks.written_moved.clear();
    }
    found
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
            at(ours).map(|index| (&ours[index], frame.first + index as u64)),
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
                                && !is_hygiene_cell(ours, theirs, col)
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
                match row_class(marks, ours, theirs, number, taint, utf8) {
                    Class::Unclassified
                        if marks.written_moved.contains(&(frame.ours.alt, number)) =>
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
/// history lengths that differ: xterm's alternate buffer keeping lines
/// (`alt-keeps-no-history`), or `widths·displaced` while a cursor a width
/// moved, or lines it wrote that still differ, can have wrapped and
/// scrolled a different number of times.
fn unpaired_class(frame: &Frame<'_>, marks: &Marks) -> Class {
    if frame.ours.alt && marks.alt_kept && frame.ours.history == 0 && frame.theirs.history > 0 {
        Class::Improvement(Improvement::AltKeepsNoHistory)
    } else if marks.cursor_moved || !marks.written_moved.is_empty() {
        Class::Displaced
    } else {
        Class::Unclassified
    }
}

/// The class of a row pair that differs: every difference must have one,
/// and the first names the row's.
fn row_class(
    marks: &Marks,
    ours: &Line,
    theirs: &Line,
    number: u64,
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
        classes.push(if is_hygiene_cell(ours, theirs, col) {
            Class::Improvement(Improvement::WidePairHygiene)
        } else if from(taint, col) {
            Class::Widths
        } else if from(utf8, col) {
            Class::Improvement(Improvement::Utf8SplitAfter80)
        } else if is_reflow_cell(marks, ours, col) {
            Class::Reflow
        } else if is_capped_cell(ours, theirs, col) {
            Class::Improvement(Improvement::ClusterCap)
        } else if is_sgr59_cell(ours, theirs, col) {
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
/// it was entered (there is none on the main buffer), a blank in default
/// attributes on our side.
fn is_reflow_cell(marks: &Marks, ours: &Line, col: usize) -> bool {
    marks.narrowest.is_some_and(|narrowest| col >= narrowest)
        && ours
            .cells
            .get(col)
            .is_some_and(|cell| cell.is_blank() && cell.style == Style::default())
}

/// `wide-pair-hygiene`: xterm has a wide head at `col` with no tail after
/// it, where ours has a blank.
fn is_hygiene_cell(ours: &Line, theirs: &Line, col: usize) -> bool {
    let head = theirs.cells.get(col).is_some_and(|cell| cell.width == 2);
    let tail = theirs
        .cells
        .get(col + 1)
        .is_some_and(|cell| cell.width == 0 && cell.chars.is_empty());
    head && !tail && ours.cells.get(col).is_some_and(Shown::is_blank)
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
/// pair by pair (or hold a widths or the split cell), and the lines one side
/// has more of lie at the top, which the other side's history limit took.
/// A pair is read with its leading blanks cut: a width that moved the
/// cursor moves what it writes along the row.
pub(crate) fn displaced(frame: &Frame<'_>, rules: &Rules<'_>, marks: &Marks) -> bool {
    let ours = logical(&frame.ours.lines, Some(frame.first));
    let theirs = logical(&frame.theirs.lines, None);
    let at_limit = |shot: &Shot| at_limit(shot, frame.scrollback);
    let paired = ours.len().min(theirs.len());
    let extra_ok = match ours.len().cmp(&theirs.len()) {
        std::cmp::Ordering::Greater => at_limit(frame.theirs),
        std::cmp::Ordering::Less => at_limit(frame.ours),
        std::cmp::Ordering::Equal => true,
    };
    extra_ok
        && (1..=paired).all(|back| {
            let (ours, theirs) = (&ours[ours.len() - back], &theirs[theirs.len() - back]);
            let split = ours
                .numbers
                .iter()
                .any(|number| marks.utf8.iter().any(|mark| mark.0 == *number));
            let (ours, theirs) = (
                leading_blanks_cut(&ours.cells),
                leading_blanks_cut(&theirs.cells),
            );
            ours == theirs
                || split
                || (0..ours.len().max(theirs.len())).any(|col| rules.widths_cell(ours, theirs, col))
        })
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
    ours == theirs || (0..frame.cols).any(|col| rules.widths_cell(&ours.cells, &theirs.cells, col))
}

/// `cells` from the first that is not a blank in default attributes: a
/// cursor a width moved writes the same text further along.
fn leading_blanks_cut(cells: &[Shown]) -> &[Shown] {
    let start = cells
        .iter()
        .position(|cell| !(cell.is_blank() && cell.style == Style::default()))
        .unwrap_or(cells.len());
    &cells[start..]
}

/// A logical line: its rows' cells joined, and our rows' numbers.
struct Logical {
    cells: Vec<Shown>,
    numbers: Vec<u64>,
}

/// The logical lines of `lines`: rows joined while they continue, without
/// the empty cells a wide character left when it wrapped (one for xterm's;
/// up to the cluster's span less one for ours), without trailing blanks in
/// default attributes; empty lines at the end dropped. `first` numbers our
/// rows.
fn logical(lines: &[Line], first: Option<u64>) -> Vec<Logical> {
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
            .map_or(0, |head| match first {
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
            if let Some(first) = first {
                last.numbers.push(first + index as u64);
            }
        }
    }
    for line in &mut out {
        while line
            .cells
            .last()
            .is_some_and(|cell| cell.is_blank() && cell.style == Style::default())
        {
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
    fn xterm(&self, c: char) -> Option<usize> {
        if c.is_ascii() {
            return Some(usize::from(!c.is_ascii_control()));
        }
        self.widths.get(&c).map(|&width| usize::from(width))
    }

    /// Whether the cells at `col` are a widths cell: on either side,
    /// 1. their widths differ;
    /// 2. a code point is measured differently by xterm and by Ink alone;
    /// 3. the cluster is grouped differently and the two sides' cluster
    ///    rules (UAX #29 here, xterm's zero-width joins) explain each parting
    ///    code point — read on both cells, or on xterm's alone when ours was
    ///    written over since;
    /// 4. ours is padding of a cluster over two columns.
    pub(crate) fn widths_cell(&self, ours: &[Shown], theirs: &[Shown], col: usize) -> bool {
        let (mine, xterm) = (ours.get(col), theirs.get(col));
        if let (Some(mine), Some(xterm)) = (mine, xterm) {
            if mine.width != xterm.width {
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
        is_padding(ours, col)
    }

    /// Whether writing `c` may place what follows differently on the two
    /// sides: xterm and Ink measure it apart, xterm gives it no columns, or
    /// UAX #29 joins it to a cluster before it.
    pub(crate) fn places_apart(&self, c: char) -> bool {
        if c.is_ascii() || c.is_control() {
            return false;
        }
        let mut utf8 = [0; 4];
        let mut scratch = String::new();
        let xterm = self.xterm(c);
        xterm.is_some_and(|width| width != width::ink_width(c.encode_utf8(&mut utf8)))
            || xterm == Some(0)
            || ['a', '\u{1100}', '\u{ac00}']
                .iter()
                .any(|&base| width::joins(&mut scratch, [base], c))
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

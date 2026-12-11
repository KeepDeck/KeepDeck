//! What a step's bytes do that the classes follow, read by a parser of its
//! own beside the emulator's: what reached print (not what an OSC or a DCS
//! carried) and how far it can have moved what follows, the pen's SGR 59,
//! and the sequences after which the replay looks at the screen.

use super::classify::Rules;
use crate::emulator::apply::{
    count, DCH, DECDC, DECSED, DECSTBM, DECSTR, DL, ED, IL, REP, RI, RIS, SD, SGR, SL, SU,
};
use crate::parser::{Action, Flow, Params, Parser};
use crate::width;

/// The parser beside the emulator's, and what it keeps across steps.
pub(super) struct Reader {
    parser: Parser,
    /// xterm's pen holds SGR 59's underline colour, which it reads back as
    /// white: from SGR 59 until SGR 0, SGR 58, DECSTR or RIS.
    sgr59: bool,
    /// The last cluster printed, while nothing but a print followed it:
    /// what is printed next may join it, and REP repeats it (the emulator's
    /// `join`, which every other action ends as xterm's does).
    tail: Vec<char>,
    /// xterm's `precedingJoinState`, read as the width it carries: the
    /// width of the cell a zero-width code point printed next joins, 0 for
    /// none. Every action but a print sets it to 0.
    xterm_join: usize,
}

/// What a step printed.
#[derive(Debug, Default)]
pub(super) struct Printed {
    /// How many columns what was printed can have moved what follows apart
    /// on the two sides: per cluster, how far Ink's span and xterm's
    /// advance over its code points set apart.
    pub(super) drift: usize,
    /// Something was printed while xterm's pen held SGR 59's colour.
    pub(super) under_sgr59: bool,
}

/// A sequence after which the replay looks at the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Marked {
    /// ED 1 or DECSED 1: erase above, the cursor where it was.
    Ed1,
    /// DCH: the cursor's row moved `count` cells left.
    DeleteChars(usize),
    /// SL or DECDC: the region's rows moved `count` cells left.
    ShiftLeft(usize),
    /// SU: the region's rows scrolled up `count` times.
    ScrollUp(usize),
    /// IL, DL or SD: a row may come to stand under another.
    RowsMoved,
    /// RI: at the region's top a row may come to stand under another.
    ReverseIndex,
    /// DECSTBM, its top and bottom as given: a region short of the screen
    /// may stand a row under another as it scrolls. DECSTR and RIS set the
    /// region back to the screen, as `CSI r` does.
    Region { top: i32, bottom: Option<i32> },
}

impl Reader {
    pub(super) fn new() -> Self {
        Self {
            parser: Parser::new(),
            sgr59: false,
            tail: Vec::new(),
            xterm_join: 0,
        }
    }

    /// Reads `bytes` up to the end of the first sequence the replay marks,
    /// or to their end, adding what was printed to `printed`: how many bytes
    /// it read, and the sequence it stopped after.
    pub(super) fn read(
        &mut self,
        bytes: &[u8],
        rules: &Rules<'_>,
        printed: &mut Printed,
    ) -> (usize, Option<Marked>) {
        let Self {
            parser,
            sgr59,
            tail,
            xterm_join,
        } = self;
        let mut marked = None;
        let read = parser.advance(bytes, |action| {
            let prints = matches!(
                action,
                Action::Print(_) | Action::PrintAscii(_) | Action::Csi { ident: REP, .. }
            );
            printed.under_sgr59 |= prints && *sgr59;
            match action {
                Action::Print(chars) => printed.drift += drift(rules, tail, xterm_join, chars),
                // Only the first byte may join what is before it (a
                // prepended mark): ASCII after ASCII never joins.
                Action::PrintAscii(run) => {
                    if let Some((&first, rest)) = run.split_first() {
                        printed.drift += drift(rules, tail, xterm_join, &[char::from(first)]);
                        if let Some(&last) = rest.last() {
                            *tail = vec![char::from(last)];
                            *xterm_join = 1;
                        }
                    }
                }
                Action::Csi { ident: REP, params } => {
                    // xterm repeats the cell its join state names, as wide
                    // as that state says; nothing when it is 0.
                    let span = cluster_span(tail);
                    printed.drift += span.abs_diff(*xterm_join) * count(params.get(0)) as usize;
                    *xterm_join = 0;
                }
                Action::Csi { ident, params } => {
                    *xterm_join = 0;
                    let times = || count(params.get(0)) as usize;
                    match ident {
                        SGR => read_sgr(params, sgr59),
                        DECSTR => {
                            *sgr59 = false;
                            marked = Some(Marked::Region {
                                top: 0,
                                bottom: None,
                            });
                        }
                        ED | DECSED if params.get(0) == 1 => marked = Some(Marked::Ed1),
                        DCH => marked = Some(Marked::DeleteChars(times())),
                        SL | DECDC => marked = Some(Marked::ShiftLeft(times())),
                        SU => marked = Some(Marked::ScrollUp(times())),
                        IL | DL | SD => marked = Some(Marked::RowsMoved),
                        DECSTBM => {
                            marked = Some(Marked::Region {
                                top: params.get(0),
                                bottom: (params.len() >= 2).then(|| params.get(1)),
                            });
                        }
                        _ => {}
                    }
                    tail.clear();
                }
                Action::Esc { ident } => {
                    *xterm_join = 0;
                    tail.clear();
                    match ident {
                        RIS => {
                            *sgr59 = false;
                            marked = Some(Marked::Region {
                                top: 0,
                                bottom: None,
                            });
                        }
                        RI => marked = Some(Marked::ReverseIndex),
                        _ => {}
                    }
                }
                _ => {
                    *xterm_join = 0;
                    tail.clear();
                }
            }
            if marked.is_some() {
                Flow::Stop
            } else {
                Flow::Continue
            }
        });
        (read, marked)
    }
}

/// The drift of printing `run` after the cluster `tail`, with xterm's join
/// state `xterm_join` (see `Reader`), both carried on: per cluster, the most
/// its span and xterm's advance set apart as it took in each code point.
/// Ink groups by UAX #29 from `tail` on and spans a cluster as `width::span`
/// does (none for a default-ignorable alone, which it drops); xterm advances
/// each code point by its width, joins a zero-width one to the cell before
/// when its join state names one, and gives it a column of its own when
/// not.
fn drift(rules: &Rules<'_>, tail: &mut Vec<char>, xterm_join: &mut usize, run: &[char]) -> usize {
    let old = tail.len();
    let before = cluster_span(tail);
    tail.extend_from_slice(run);
    let mut scratch = String::new();
    let mut starts = vec![0];
    for at in old.max(1)..tail.len() {
        let start = *starts.last().expect("a cluster");
        if !width::joins(&mut scratch, tail[start..at].iter().copied(), tail[at]) {
            starts.push(at);
        }
    }
    let ends = starts.iter().skip(1).copied().chain([tail.len()]);
    let mut sum = 0;
    for (start, end) in starts.iter().copied().zip(ends) {
        if end <= old {
            continue;
        }
        // Each code point the cluster takes in counts: a cluster that grows
        // wider and back (❤, VS16, ZWJ) has wrapped as the wider one.
        let mut xterm = 0;
        let mut apart = 0;
        for at in start.max(old)..end {
            xterm += xterm_advance(rules, xterm_join, tail[at]);
            let ink = cluster_span(&tail[start..=at]);
            let ink = if start == 0 {
                ink.saturating_sub(before)
            } else {
                ink
            };
            apart = apart.max(ink.abs_diff(xterm));
        }
        sum += apart;
    }
    let last = *starts.last().expect("a cluster");
    tail.drain(..last);
    sum
}

/// Ink's span of the cluster `cluster`: none for no cluster or a
/// default-ignorable alone.
fn cluster_span(cluster: &[char]) -> usize {
    match cluster {
        [] => 0,
        [alone] if width::is_default_ignorable(*alone) => 0,
        _ => width::span(&cluster.iter().collect::<String>(), usize::MAX),
    }
}

/// How far xterm's cursor moves printing `c`, its join state carried on:
/// xterm's `charProperties` joins a zero-width code point when the state
/// names a cell, and a code point it does not join takes a column at least.
fn xterm_advance(rules: &Rules<'_>, xterm_join: &mut usize, c: char) -> usize {
    let mut utf8 = [0; 4];
    let width = rules
        .xterm(c)
        .unwrap_or_else(|| width::ink_width(c.encode_utf8(&mut utf8)));
    if width == 0 && *xterm_join != 0 {
        return 0;
    }
    *xterm_join = width;
    width.max(1)
}

/// Follows SGR 59 through an SGR's parameters: 59 sets it, 0 and 58 end it,
/// and the colour 38, 48 or 58 carries in parameters of its own (`;5;n`,
/// `;2;r;g;b`) is skipped.
fn read_sgr(params: &Params, sgr59: &mut bool) {
    let mut at = 0;
    while at < params.len() {
        let param = params.get(at);
        match param {
            0 | 58 => *sgr59 = false,
            59 => *sgr59 = true,
            _ => {}
        }
        if matches!(param, 38 | 48 | 58) && params.sub(at).is_empty() {
            at += match params.get(at + 1) {
                5 => 2,
                2 => 4,
                _ => 0,
            };
        }
        at += 1;
    }
}

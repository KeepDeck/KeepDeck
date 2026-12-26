//! The readings kept of every window, and what their journal still lacks.
//!
//! - Kept is what tells anything new ([`worth_keeping`]), for about one and
//!   a half of a window's lengths.
//! - What did not land in the journal stays owed and is tried again, for as
//!   long as it is kept.
//! - One write at a time, and no read beside it. A write has no deadline:
//!   given up on, it could land after a later one and take its lines away.
//! - The journal is written anew only to drop lines: ones too old, or that
//!   no longer read. And only when nothing can be lost by it: it was read; a
//!   good copy of it is kept as it was before the first time; and the peaks
//!   have in their own file all that was handed to them. Until then it is
//!   only added to.
//! - One that is there and could not be read is not taken for an empty one.
//!   It is added to, and read again later.
//! - The peaks hear of nothing before the journal was read: they say since
//!   when a limit is known by the first they hear. What came in meanwhile
//!   goes to them together with what the journal held, so until then nothing
//!   that is not in the journal is dropped.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use keepdeck_fsm::pause::pause;

use crate::domain::reading::LimitWindow;
use crate::domain::series::{alive, prune, worth_keeping, Read};
use crate::domain::slots;

/// A reading as the journal holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub window: LimitWindow,
    pub read: Read,
    /// The pane it came from, for whoever looks into the journal.
    pub pane: Option<String>,
}

/// What the journal held.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Journal {
    pub lines: Vec<Line>,
    /// Some of its lines were no reading.
    pub torn: bool,
}

/// How many old lines may gather in the journal before it is written anew.
const OLD_LINES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Filed {
    No,
    /// In the write under way.
    Sent,
    Yes,
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    read: Read,
    pane: Option<String>,
    filed: Filed,
}

/// Something asked for that can fail: under way, or waiting for its next
/// try after `tries` failures in a row.
#[derive(Clone, Debug, PartialEq)]
enum Try {
    Out { attempt: u64, tries: u32 },
    Failed { attempt: u64, tries: u32 },
}

#[derive(Clone, Debug, PartialEq)]
enum File {
    Unread(Try),
    /// To be read again as soon as no write is under way.
    Due { tries: u32 },
    Read,
}

#[derive(Clone, Debug, PartialEq)]
enum Copy {
    /// Not asked for yet, or due again.
    Lacking { tries: u32 },
    Asked(Try),
    Good,
}

#[derive(Clone, Debug, PartialEq)]
enum Write {
    Idle { tries: u32 },
    Asked { tried: Try, save: Option<Save> },
}

/// What the journal is asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Load,
    /// Keep a checked copy of it as it stands, unless one is kept already.
    Copy,
    Save(Save),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Save {
    Append(Vec<Line>),
    Rewrite(Vec<Line>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    series: BTreeMap<LimitWindow, Vec<Entry>>,
    file: File,
    copy: Copy,
    write: Write,
    /// Lines in the journal that are kept no longer.
    old: usize,
    /// Some lines of the journal are no reading, or were there twice.
    untidy: bool,
    /// The journal's first read has ended, one way or the other.
    begun: bool,
    /// The last portion handed to the peaks, and the last they have settled.
    handed: u64,
    settled: u64,
    /// The next attempt; never used twice.
    next: u64,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            series: BTreeMap::new(),
            file: File::Unread(Try::Out { attempt: 0, tries: 0 }),
            copy: Copy::Lacking { tries: 0 },
            write: Write::Idle { tries: 0 },
            old: 0,
            untidy: false,
            begun: false,
            handed: 0,
            settled: 0,
            next: 1,
        }
    }
}

/// Readings for the peaks, by a number that only grows.
#[derive(Clone, Debug, PartialEq)]
pub struct Portion {
    pub number: u64,
    pub lines: Vec<Line>,
    /// What the readings show to have moved to another meter.
    pub moves: Vec<slots::Move>,
}

impl Kept {
    /// Whether the journal's first read has ended: before it nothing may be
    /// said of any window.
    pub fn begun(&self) -> bool {
        self.begun
    }

    /// The window's readings, in order of time.
    pub fn reads(&self, window: &LimitWindow) -> impl Iterator<Item = Read> + '_ {
        self.series.get(window).into_iter().flatten().map(|entry| entry.read)
    }

    /// Every window by the two ends of its readings, to tell which are one
    /// limit.
    pub fn ends(&self) -> Vec<slots::Kept> {
        let ends = |(window, entries): (&LimitWindow, &Vec<Entry>)| {
            let (first, last) = (entries.first()?.read, entries.last()?.read);
            Some(slots::Kept { window: window.clone(), first, last })
        };
        self.series.iter().filter_map(ends).collect()
    }

    /// Take in what was read of the windows, at `now`. What of it is new goes
    /// to the peaks, once the journal was read.
    pub fn take(&mut self, readings: Vec<Line>, now: i64) -> Option<Portion> {
        let was_read = self.file == File::Read;
        let mut new = Vec::new();
        for line in readings {
            let Line { window, read, pane } = &line;
            // One already too old would be dropped at once, and with no
            // reading left to compare with, taken in again for ever.
            if !alive(read, window.length_ms, now) {
                continue;
            }
            let entries = self.series.entry(window.clone()).or_default();
            if !worth_keeping(entries.last().map(|entry| &entry.read), read) {
                continue;
            }
            entries.push(Entry { read: *read, pane: pane.clone(), filed: Filed::No });
            self.old += match was_read {
                true => drop_old(entries, window.length_ms, now),
                false => drop_old_in_file(entries, window.length_ms, now),
            };
            new.push(line);
        }
        let portion = (was_read && !new.is_empty()).then(|| self.hand(new));
        self.go_on();
        portion
    }

    /// The journal's read ended: with what it holds, or without an answer.
    /// All it held goes to the peaks, with what came in before, and before any
    /// of it is dropped for age; also when that is nothing, for then they know
    /// there is nothing.
    pub fn loaded(&mut self, attempt: u64, journal: Option<Journal>, now: i64) -> Option<Portion> {
        let File::Unread(Try::Out { attempt: awaited, tries }) = self.file else { return None };
        if awaited != attempt {
            return None;
        }
        self.begun = true;
        let Some(journal) = journal else {
            self.file = File::Unread(Try::Failed { attempt: self.attempt(), tries: tries + 1 });
            self.go_on();
            return None;
        };
        self.file = File::Read;
        self.untidy = journal.torn;
        self.old = 0;
        self.merge(journal.lines);
        let lines = self.lines(|_| true);
        // Looked for before any is dropped: once the meter a limit left has
        // no line any more, nothing shows that it moved.
        let moves = slots::moved_among(&self.ends());
        for (window, entries) in &mut self.series {
            self.old += drop_old(entries, window.length_ms, now);
        }
        // Dropped at the start, one old line is enough to write it anew.
        self.untidy |= self.old > 0;
        self.series.retain(|_, entries| !entries.is_empty());
        let portion = Portion { moves, ..self.hand(lines) };
        self.go_on();
        Some(portion)
    }

    /// The journal's lines beside what was taken in before it could be read.
    /// What was appended meanwhile is in both, and so is a line of a write
    /// that failed half way. What of it the journal has is told by the journal
    /// alone.
    fn merge(&mut self, lines: Vec<Line>) {
        for entry in self.series.values_mut().flatten() {
            entry.filed = Filed::No;
        }
        for Line { window, read, pane } in lines {
            self.series.entry(window).or_default().push(Entry { read, pane, filed: Filed::Yes });
        }
        for entries in self.series.values_mut() {
            // The journal's own line first among equals.
            entries.sort_by_key(|entry| (entry.read.at, entry.filed != Filed::Yes));
            let mut in_file = 0;
            entries.dedup_by(|later, earlier| {
                // What came in at the instant of a journal's line is that line,
                // told less exactly.
                let same = match later.filed {
                    Filed::Yes => later.read == earlier.read,
                    Filed::No | Filed::Sent => later.read.at == earlier.read.at,
                };
                in_file += usize::from(same && later.filed == Filed::Yes);
                same
            });
            self.untidy |= in_file > 0;
        }
    }

    pub fn written(&mut self, attempt: u64, landed: bool) {
        let Write::Asked { tried: Try::Out { attempt: awaited, tries }, save } = &self.write else { return };
        if *awaited != attempt {
            return;
        }
        let (tries, rewritten) = (*tries, matches!(save, Some(Save::Rewrite(_))));
        for entry in self.series.values_mut().flatten().filter(|entry| entry.filed == Filed::Sent) {
            entry.filed = if landed { Filed::Yes } else { Filed::No };
        }
        if !landed {
            self.write = Write::Asked { tried: Try::Failed { attempt: self.attempt(), tries: tries + 1 }, save: None };
            return;
        }
        if rewritten {
            self.untidy = false;
            self.old = 0;
        }
        self.write = Write::Idle { tries: 0 };
        self.go_on();
    }

    pub fn copied(&mut self, attempt: u64, good: bool) {
        let Copy::Asked(Try::Out { attempt: awaited, tries }) = self.copy else { return };
        if awaited != attempt {
            return;
        }
        self.copy = match good {
            true => Copy::Good,
            false => Copy::Asked(Try::Failed { attempt: self.attempt(), tries: tries + 1 }),
        };
        self.go_on();
    }

    /// The peaks have in their own file all that was handed to them up to
    /// this portion.
    pub fn settled(&mut self, portion: u64) {
        self.settled = self.settled.max(portion);
        self.go_on();
    }

    /// The pause of the attempt named is over.
    pub fn time_over(&mut self, attempt: u64) {
        let failed = |tried: &Try| match tried {
            Try::Failed { attempt: of, tries } if *of == attempt => Some(*tries),
            _ => None,
        };
        if let File::Unread(tried) = &self.file {
            if let Some(tries) = failed(tried) {
                self.file = File::Due { tries };
            }
        }
        if let Copy::Asked(tried) = &self.copy {
            if let Some(tries) = failed(tried) {
                self.copy = Copy::Lacking { tries };
            }
        }
        if let Write::Asked { tried, .. } = &self.write {
            if let Some(tries) = failed(tried) {
                self.write = Write::Idle { tries };
            }
        }
        self.go_on();
    }

    /// What is asked of the journal now, each with its attempt.
    pub fn asks(&self) -> Vec<(u64, Ask)> {
        let out = |tried: &Try, ask: Ask| match tried {
            Try::Out { attempt, .. } => Some((*attempt, ask)),
            Try::Failed { .. } => None,
        };
        let load = match &self.file {
            File::Unread(tried) => out(tried, Ask::Load),
            File::Due { .. } | File::Read => None,
        };
        let copy = match &self.copy {
            Copy::Asked(tried) => out(tried, Ask::Copy),
            Copy::Lacking { .. } | Copy::Good => None,
        };
        let write = match &self.write {
            Write::Asked { tried, save: Some(save) } => out(tried, Ask::Save(save.clone())),
            Write::Asked { save: None, .. } | Write::Idle { .. } => None,
        };
        [load, copy, write].into_iter().flatten().collect()
    }

    /// The pauses running, each with the attempt [`Kept::time_over`] is to
    /// hear of.
    pub fn times(&self) -> Vec<(u64, Duration)> {
        let failed = |tried: &Try| match tried {
            Try::Failed { attempt, tries } => Some((*attempt, pause(*tries))),
            Try::Out { .. } => None,
        };
        let load = match &self.file {
            File::Unread(tried) => failed(tried),
            File::Due { .. } | File::Read => None,
        };
        let copy = match &self.copy {
            Copy::Asked(tried) => failed(tried),
            Copy::Lacking { .. } | Copy::Good => None,
        };
        let write = match &self.write {
            Write::Asked { tried, .. } => failed(tried),
            Write::Idle { .. } => None,
        };
        [load, copy, write].into_iter().flatten().collect()
    }

    fn writing(&self) -> bool {
        matches!(self.write, Write::Asked { tried: Try::Out { .. }, .. })
    }

    fn attempt(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    fn hand(&mut self, lines: Vec<Line>) -> Portion {
        self.handed += 1;
        Portion { number: self.handed, lines, moves: Vec::new() }
    }

    /// A portion for moves alone. None before the journal was read: the
    /// peaks hear of nothing then.
    pub fn hand_moves(&mut self) -> Option<Portion> {
        let portion = (self.file == File::Read).then(|| self.hand(Vec::new()));
        self.go_on();
        portion
    }

    /// Ask for what is due and may be asked for now.
    fn go_on(&mut self) {
        // No read beside a write: it would find a line half there.
        if let (File::Due { tries }, false) = (&self.file, self.writing()) {
            let tries = *tries;
            self.file = File::Unread(Try::Out { attempt: self.attempt(), tries });
        }
        let reading = matches!(self.file, File::Unread(Try::Out { .. }));
        let copying = matches!(self.copy, Copy::Asked(Try::Out { .. }));
        let Write::Idle { tries } = self.write else { return };
        // The copy is of the file as it stands: nothing is written into it
        // meanwhile.
        if reading || copying {
            return;
        }
        let anew = self.file == File::Read && (self.untidy || self.old >= OLD_LINES) && self.settled == self.handed;
        let save = match self.copy {
            Copy::Good if anew => Some(Save::Rewrite(self.lines(|_| true))),
            Copy::Lacking { tries } if anew => {
                self.copy = Copy::Asked(Try::Out { attempt: self.attempt(), tries });
                return;
            }
            _ => {
                let owed = self.lines(|entry| entry.filed == Filed::No);
                (!owed.is_empty()).then_some(Save::Append(owed))
            }
        };
        let Some(save) = save else { return };
        for entry in self.series.values_mut().flatten().filter(|entry| entry.filed == Filed::No) {
            entry.filed = Filed::Sent;
        }
        self.write = Write::Asked { tried: Try::Out { attempt: self.attempt(), tries }, save: Some(save) };
    }

    fn lines(&self, which: impl Fn(&Entry) -> bool) -> Vec<Line> {
        self.series
            .iter()
            .flat_map(|(window, entries)| entries.iter().map(move |entry| (window, entry)))
            .filter(|(_, entry)| which(entry))
            .map(|(window, entry)| Line { window: window.clone(), read: entry.read, pane: entry.pane.clone() })
            .collect()
    }
}

/// Drop of what the journal has what is kept no longer, and answer how many
/// lines that is.
fn drop_old_in_file(entries: &mut Vec<Entry>, length_ms: Option<i64>, now: i64) -> usize {
    let before = entries.len();
    entries.retain(|entry| entry.filed != Filed::Yes || alive(&entry.read, length_ms, now));
    before - entries.len()
}

/// Drop what is kept no longer, and answer how many lines that leaves in the
/// journal for nothing.
fn drop_old(entries: &mut Vec<Entry>, length_ms: Option<i64>, now: i64) -> usize {
    let in_file = |entries: &[Entry]| entries.iter().filter(|entry| entry.filed != Filed::No).count();
    let before = in_file(entries);
    prune(entries, |entry| &entry.read, length_ms, now);
    before - in_file(entries)
}

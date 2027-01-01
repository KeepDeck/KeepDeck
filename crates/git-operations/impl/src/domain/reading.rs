//! Hand a comparison to an agent in parts of a bounded size. A part holds
//! the changed lines and a few around them, never a silent cut: it says
//! where a long line stopped, and the next part goes on from that byte.
//! A comparison is laid out once. A part costs what it holds, however far
//! into the file it starts.
use super::review::Pane;
use super::wire::{GitComparison, GitContent, GitFileVersion, GitLineEdit, GitName};
use serde::Serialize;
use std::mem::size_of;
use std::ops::Range;

const CONTEXT: usize = 3;
/// A longer unchanged line ends the context. It can be read on request.
const WIDE: usize = 512;
const BLOCKS: usize = 64;
/// The most that a block's coordinates and keys take in JSON.
const FRAME: usize = 112;
/// Git allows a path whose escapes alone would fill an answer.
const NAME: usize = 4096;
const UNFINISHED: &str = "\n\\ No newline at end of file\n";

/// Where a part starts: a line of a run, where that line begins in the text
/// of its side, and the byte in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    run: usize,
    line: usize,
    start: usize,
    byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Blocks,
    /// The lines were not matched. One block covers all between the equal
    /// start and the equal end of the two sides.
    Coarse,
    Same,
    /// A side has no text to compare. Its kind says why.
    NotText,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Block {
    pub before: [usize; 2],
    pub after: [usize; 2],
    /// Where in its line the text starts, in UTF-8 bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    /// The last line goes on in the next part.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    pub text: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Passage {
    pub lines: [usize; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    pub text: String,
}

/// A path as an agent sees it: whole, or its start and its full length.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Name {
    path: GitName,
    #[serde(rename = "pathCut", skip_serializing_if = "Option::is_none")]
    cut: Option<usize>,
}

impl From<&GitName> for Name {
    fn from(name: &GitName) -> Self {
        let mut room = NAME;
        let mut fits = |cost: usize| {
            let left = room.checked_sub(cost);
            room = left.unwrap_or(0);
            left.is_some()
        };
        let path = match name {
            GitName::Text(text) => {
                GitName::Text(text.chars().take_while(|&c| fits(cost(c))).collect())
            }
            GitName::Raw { bytes } => GitName::Raw {
                // Up to three digits and a comma.
                bytes: bytes.iter().copied().take_while(|_| fits(4)).collect(),
            },
        };
        let cut = (path != *name).then(|| name.bytes().len());
        Self { path, cut }
    }
}

/// A side without its text.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Facts {
    #[serde(flatten)]
    name: Name,
    mode: Option<u32>,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lines: Option<usize>,
}

impl GitFileVersion {
    fn facts(&self) -> Facts {
        let (kind, size, lines) = match &self.content {
            GitContent::Text { text } => (
                "text",
                Some(text.len() as u64),
                Some(text.split_inclusive('\n').count()),
            ),
            GitContent::Binary { size } => ("binary", Some(*size), None),
            GitContent::TooLarge { size } => ("tooLarge", Some(*size), None),
            GitContent::Symlink => ("symlink", None, None),
            GitContent::Gitlink => ("gitlink", None, None),
        };
        Facts {
            name: Name::from(&self.path),
            mode: self.mode,
            kind,
            size,
            lines,
        }
    }
}

/// Lines of one kind that follow each other in a block.
struct Run {
    block: u32,
    sign: Option<char>,
    before: u32,
    after: u32,
    count: u32,
    /// Where the first line begins in the text it is read from.
    start: u32,
}

/// One comparison, ready to be read from any place without a second look at
/// the lines before it. It owns its text, so what it gives never changes.
pub struct Reading {
    before: Option<GitFileVersion>,
    after: Option<GitFileVersion>,
    outcome: Outcome,
    runs: Vec<Run>,
}

fn text(side: Option<&GitFileVersion>) -> Option<&str> {
    match side.map(|file| &file.content) {
        None => Some(""),
        Some(GitContent::Text { text }) => Some(text),
        Some(_) => None,
    }
}

impl Reading {
    pub fn new(pair: GitComparison) -> Self {
        let GitComparison {
            before,
            after,
            edits,
            ..
        } = pair;
        let (outcome, runs) = match (text(before.as_ref()), text(after.as_ref())) {
            (Some(a), Some(b)) if a == b => (Outcome::Same, Vec::new()),
            (Some(a), Some(b)) => {
                let a: Vec<_> = a.split_inclusive('\n').collect();
                let b: Vec<_> = b.split_inclusive('\n').collect();
                match edits {
                    Some(edits) => (Outcome::Blocks, runs(&edits, &a, &b)),
                    None => (Outcome::Coarse, runs(&[between(&a, &b)], &a, &b)),
                }
            }
            _ => (Outcome::NotText, Vec::new()),
        };
        Self {
            before,
            after,
            outcome,
            runs,
        }
    }

    /// The bytes it keeps in memory.
    pub fn size(&self) -> usize {
        let text = |side: &Option<GitFileVersion>| match side.as_ref().map(|file| &file.content) {
            Some(GitContent::Text { text }) => text.capacity(),
            _ => 0,
        };
        size_of::<Self>()
            + text(&self.before)
            + text(&self.after)
            + self.runs.capacity() * size_of::<Run>()
    }

    pub fn before(&self) -> Option<Facts> {
        self.before.as_ref().map(GitFileVersion::facts)
    }

    pub fn after(&self) -> Option<Facts> {
        self.after.as_ref().map(GitFileVersion::facts)
    }

    /// The changed blocks from `at`, or from the first one, in at most
    /// `room` bytes of JSON.
    pub fn blocks(&self, at: Option<At>, room: usize) -> (Outcome, Vec<Block>, Option<At>) {
        let sides = [&self.before, &self.after].map(|side| text(side.as_ref()).unwrap_or(""));
        let (blocks, next) = part(sides, &self.runs, at, room);
        (self.outcome, blocks, next)
    }

    /// Exact text of `range` on one side, from `at` or from its start. The
    /// end can lie past the last line, the start cannot.
    pub fn passage(
        &self,
        side: Pane,
        range: Range<u32>,
        at: Option<At>,
        room: usize,
    ) -> Option<(Passage, Option<At>)> {
        let text = text(match side {
            Pane::Before => self.before.as_ref(),
            Pane::After => self.after.as_ref(),
        })?;
        let start = match at {
            Some(_) => 0,
            None => {
                let skipped = text.split_inclusive('\n').take(range.start as usize);
                skipped.map(str::len).sum::<usize>()
            }
        };
        let run = Run {
            block: 0,
            sign: None,
            before: range.start,
            after: range.start,
            count: range.end.checked_sub(range.start)?,
            start: start as u32,
        };
        let (mut blocks, next) = part([text; 2], &[run], at, room);
        let block = blocks.pop()?;
        let passage = Passage {
            lines: block.before,
            offset: block.offset,
            cut: block.cut,
            text: block.text,
        };
        Some((passage, next))
    }
}

/// The one replacement that turns `a` into `b`, less their equal ends.
fn between(a: &[&str], b: &[&str]) -> GitLineEdit {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    let end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    GitLineEdit {
        before: start as u32,
        removed: (a.len() - end) as u32,
        after: start as u32,
        added: (b.len() - end) as u32,
    }
}

fn near<'a>(lines: impl Iterator<Item = &'a &'a str>) -> usize {
    lines
        .take(CONTEXT)
        .take_while(|line| line.len() <= WIDE)
        .count()
}

fn bytes(lines: &[&str]) -> usize {
    lines.iter().map(|line| line.len()).sum()
}

fn runs(edits: &[GitLineEdit], a: &[&str], b: &[&str]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut block = 0;
    // The next line of both sides, and where it begins in their texts.
    let (mut x, mut y) = (0, 0);
    let (mut old, mut new) = (0, 0);
    let mut push = |block, sign, before: usize, after: usize, count: usize, start: usize| {
        if count > 0 {
            runs.push(Run {
                block,
                sign: Some(sign),
                before: before as u32,
                after: after as u32,
                count: count as u32,
                start: start as u32,
            });
        }
    };
    for (i, edit) in edits.iter().enumerate() {
        let [before, removed, after, added] =
            [edit.before, edit.removed, edit.after, edit.added].map(|n| n as usize);
        let gap = &a[x..before];
        let lead = near(gap.iter().rev());
        let tail = if i == 0 { 0 } else { near(gap.iter()) };
        let end = old + bytes(gap);
        if i > 0 && tail + lead >= gap.len() {
            push(block, ' ', x, y, gap.len(), old);
        } else {
            push(block, ' ', x, y, tail, old);
            block += 1;
            let start = end - bytes(&gap[gap.len() - lead..]);
            push(block, ' ', before - lead, after - lead, lead, start);
        }
        new += end - old;
        push(block, '-', before, after, removed, end);
        push(block, '+', before + removed, after, added, new);
        (x, y) = (before + removed, after + added);
        old = end + bytes(&a[before..x]);
        new += bytes(&b[after..y]);
    }
    push(block, ' ', x, y, near(a[x..].iter()), old);
    runs.shrink_to_fit();
    runs
}

/// Lines of `runs` from `at`. Only the text it hands over is looked at.
fn part(
    [before, after]: [&str; 2],
    runs: &[Run],
    at: Option<At>,
    mut room: usize,
) -> (Vec<Block>, Option<At>) {
    let mut blocks: Vec<Block> = Vec::new();
    let mut open = None;
    let first = at.map_or(0, |at| at.run);
    for (n, run) in runs.iter().enumerate().skip(first) {
        let text = if run.sign == Some('+') { after } else { before };
        let mut here = at.filter(|at| at.run == n).unwrap_or(At {
            run: n,
            line: 0,
            start: run.start as usize,
            byte: 0,
        });
        while here.line < run.count as usize {
            let rest = &text[here.start + here.byte..];
            if rest.is_empty() && here.byte == 0 {
                break;
            }
            let old = run.before as usize + if run.sign == Some('+') { 0 } else { here.line };
            let new = run.after as usize + if run.sign == Some('-') { 0 } else { here.line };
            let fresh = open != Some(run.block);
            let frame = if fresh { FRAME } else { 0 } + usize::from(run.sign.is_some());
            let (taken, used, ended) = fit(rest, room.saturating_sub(frame));
            let mark = if ended && run.sign.is_some() && !rest[..taken].ends_with('\n') {
                UNFINISHED
            } else {
                ""
            };
            let cost = frame + used + mark.chars().map(cost).sum::<usize>();
            let whole = ended && (mark.is_empty() || cost <= room);
            // Only a line too long for a part of its own is ever divided.
            let full = !whole || cost > room || (fresh && blocks.len() == BLOCKS);
            if !blocks.is_empty() && full {
                return (blocks, Some(here));
            }
            if fresh {
                open = Some(run.block);
                blocks.push(Block {
                    before: [old; 2],
                    after: [new; 2],
                    offset: (here.byte > 0).then_some(here.byte),
                    cut: false,
                    text: String::new(),
                });
            }
            if let Some(block) = blocks.last_mut() {
                block.text.extend(run.sign);
                block.text.push_str(&rest[..taken]);
                if run.sign != Some('+') {
                    block.before[1] = old + 1;
                }
                if run.sign != Some('-') {
                    block.after[1] = new + 1;
                }
                if whole {
                    block.text.push_str(mark);
                } else {
                    block.cut = true;
                    here.byte += taken;
                    return (blocks, Some(here));
                }
            }
            room = room.saturating_sub(cost);
            here.start += here.byte + taken;
            here.byte = 0;
            here.line += 1;
        }
    }
    (blocks, None)
}

/// How much of the first line of `text` fits, in its own bytes and in those
/// of its JSON, and whether that is all of it. The first character always
/// fits, so every part moves on.
fn fit(text: &str, room: usize) -> (usize, usize, bool) {
    let mut used = 0;
    for (i, c) in text.char_indices() {
        if i > 0 && used + cost(c) > room {
            return (i, used, false);
        }
        used += cost(c);
        if c == '\n' {
            return (i + 1, used, true);
        }
    }
    (text.len(), used, true)
}

/// Bytes of one character inside a JSON string.
pub(super) fn cost(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        '\0'..='\u{1f}' => 6,
        _ => c.len_utf8(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn file(content: GitContent) -> Option<GitFileVersion> {
        Some(GitFileVersion {
            path: GitName::Text("sample".into()),
            mode: None,
            oid: None,
            content,
        })
    }

    fn pair(before: Option<&str>, after: Option<&str>) -> GitComparison {
        let side = |text: Option<&str>| file(GitContent::Text { text: text?.into() });
        GitComparison::new(
            String::new(),
            String::new(),
            side(before),
            side(after),
            || true,
        )
    }

    /// Read to the end as an agent does, from the parts and the old side only.
    fn rebuild(pair: &Reading, before: &str, room: usize) -> (String, usize) {
        let mut sides = [BTreeMap::<usize, String>::new(), BTreeMap::new()];
        let (mut removed, mut added) = (BTreeSet::new(), BTreeSet::new());
        let mut at = None;
        let mut parts = 0;
        loop {
            let (_, blocks, next) = pair.blocks(at, room);
            assert!(serde_json::to_string(&blocks).unwrap().len() <= room + 2);
            parts += 1;
            for block in &blocks {
                let mut xy = [block.before[0], block.after[0]];
                let mut offset = block.offset.unwrap_or(0);
                let mut last: Vec<(usize, usize)> = Vec::new();
                for line in block.text.split_inclusive('\n') {
                    if line.starts_with('\\') {
                        for (n, line) in last.drain(..) {
                            assert_eq!(sides[n].get_mut(&line).unwrap().pop(), Some('\n'));
                        }
                        continue;
                    }
                    last.clear();
                    let (sign, text) = line.split_at(1);
                    for (n, other) in ["+", "-"].into_iter().enumerate() {
                        if sign != other {
                            let line = sides[n].entry(xy[n]).or_default();
                            assert_eq!(line.len(), offset);
                            line.push_str(text);
                            last.push((n, xy[n]));
                            xy[n] += 1;
                        }
                    }
                    match sign {
                        "-" => {
                            removed.insert(xy[0] - 1);
                        }
                        "+" => {
                            added.insert(xy[1] - 1);
                        }
                        _ => assert_eq!(sign, " "),
                    }
                    offset = 0;
                }
                assert_eq!(xy, [block.before[1], block.after[1]]);
            }
            assert_eq!(
                blocks.iter().filter(|b| b.cut).count(),
                usize::from(blocks.last().unwrap().cut)
            );
            match next {
                Some(next) => at = Some(next),
                None => break,
            }
        }
        let old: Vec<_> = before.split_inclusive('\n').collect();
        for (n, line) in &sides[0] {
            assert_eq!(line, old[*n]);
        }
        let mut kept = (0..old.len())
            .filter(|n| !removed.contains(n))
            .map(|n| old[n]);
        let mut after = String::new();
        for n in 0.. {
            if added.contains(&n) {
                after.push_str(&sides[1][&n]);
            } else if let Some(line) = kept.next() {
                after.push_str(line);
            } else {
                break;
            }
        }
        (after, parts)
    }

    #[test]
    fn parts_rebuild_the_other_side_byte_for_byte() {
        let long = "\u{1f600}é\"\\\t\u{1}x".repeat(400);
        let many: String = (0..900).map(|n| format!("line {n}\r\n")).collect();
        let edited = many
            .replace("line 7\r", "seven\r")
            .replace("line 13\r\n", "")
            + "end";
        let replaced: String = (0..900).map(|n| format!("other {n}\n")).collect();
        let shuffled = |s: &str| format!("one\n{}last", s.repeat(3000));
        for (before, after, outcome, one) in [
            (Some("a\nb\nc\n"), Some("a\nx\nc\n"), Outcome::Blocks, true),
            (Some("a\nb"), Some("a\nb\n"), Outcome::Blocks, true),
            (Some("a\nb\n"), Some("a\nb"), Outcome::Blocks, true),
            (None, Some("new"), Outcome::Blocks, true),
            (Some(many.as_str()), None, Outcome::Blocks, false),
            (Some(&many), Some(&edited), Outcome::Blocks, true),
            (Some(&many), Some(&replaced), Outcome::Blocks, false),
            (
                Some("a\nb\n"),
                Some(&format!("a\n{long}\nb\n")),
                Outcome::Blocks,
                false,
            ),
            (
                Some(&long),
                Some(&format!("{long}!")),
                Outcome::Blocks,
                false,
            ),
            (
                Some(&shuffled("a\nb\nc\n")),
                Some(&shuffled("c\nb\na\n")),
                Outcome::Coarse,
                false,
            ),
        ] {
            let pair = Reading::new(pair(before, after));
            assert_eq!(pair.blocks(None, 1024).0, outcome);
            let (text, parts) = rebuild(&pair, before.unwrap_or(""), 1024);
            assert_eq!(text, after.unwrap_or(""));
            assert_eq!(parts == 1, one);
        }
    }

    #[test]
    fn no_blocks_never_pass_for_no_change() {
        let read = |mut pair: GitComparison| {
            pair.edits = None;
            let (outcome, blocks, next) = Reading::new(pair).blocks(None, 1024);
            assert!(next.is_none());
            (
                outcome,
                blocks.into_iter().map(|b| b.text).collect::<String>(),
            )
        };
        let same = pair(Some("a\n"), Some("a\n"));
        assert_eq!(read(same), (Outcome::Same, "".into()));
        let mut lost = pair(Some("a\n"), Some("b\n"));
        assert_eq!(read(lost.clone()), (Outcome::Coarse, "-a\n+b\n".into()));
        lost.after = file(GitContent::TooLarge { size: 9 });
        assert_eq!(read(lost), (Outcome::NotText, "".into()));
    }

    #[test]
    fn a_passage_reads_the_exact_lines_and_only_existing_ones() {
        let long = "й".repeat(3000);
        let text = format!("a\r\n{long}\nend");
        let pair = Reading::new(pair(None, Some(&text)));
        let (mut at, mut read, mut offsets) = (None, String::new(), vec![]);
        loop {
            let (part, next) = pair.passage(Pane::After, 1..9, at, 1024).unwrap();
            offsets.push(part.offset.unwrap_or(0));
            assert_eq!(part.lines[0], if read.len() > long.len() { 2 } else { 1 });
            read += &part.text;
            let Some(next) = next else { break };
            at = Some(next);
        }
        assert_eq!(read, format!("{long}\nend"));
        assert_eq!(offsets[..3], [0, 912, 1824]);
        for range in [3..4, 1..1, Range { start: 2, end: 1 }] {
            assert!(pair.passage(Pane::After, range, None, 1024).is_none());
        }
        assert!(pair.passage(Pane::Before, 0..1, None, 1024).is_none());
    }
}

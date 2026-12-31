//! Hand a comparison to an agent in parts of a bounded size. A part holds
//! the changed lines and a few around them, never a silent cut: it says
//! where a long line stopped, and the next part goes on from that byte.
use super::review::Pane;
use super::wire::{GitComparison, GitContent, GitFileVersion, GitLineEdit, GitName};
use serde::Serialize;
use std::ops::Range;

const CONTEXT: usize = 3;
/// A longer unchanged line ends the context. It can be read on request.
const WIDE: usize = 512;
const BLOCKS: usize = 64;
/// The most that a block's coordinates and keys take in JSON.
const FRAME: usize = 112;
const UNFINISHED: &str = "\n\\ No newline at end of file\n";

/// The first line of a part, and the byte in it, counted over the whole read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct At {
    row: usize,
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

/// A side without its text.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Facts<'a> {
    path: &'a GitName,
    mode: Option<u32>,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lines: Option<usize>,
}

impl GitFileVersion {
    pub fn facts(&self) -> Facts<'_> {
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
            path: &self.path,
            mode: self.mode,
            kind,
            size,
            lines,
        }
    }
}

/// Lines of one kind that follow each other in a block.
struct Run {
    block: usize,
    sign: Option<char>,
    before: usize,
    after: usize,
    count: usize,
}

struct Row<'a> {
    block: usize,
    sign: Option<char>,
    before: usize,
    after: usize,
    line: &'a str,
}

fn lines(side: Option<&GitFileVersion>) -> Option<Vec<&str>> {
    match side.map(|file| &file.content) {
        None => Some(Vec::new()),
        Some(GitContent::Text { text }) => Some(text.split_inclusive('\n').collect()),
        Some(_) => None,
    }
}

impl GitComparison {
    /// The changed blocks from `at`, in at most `room` bytes of JSON.
    /// The same comparison always continues from the same line.
    pub fn blocks(&self, at: At, room: usize) -> (Outcome, Vec<Block>, Option<At>) {
        let (Some(a), Some(b)) = (lines(self.before.as_ref()), lines(self.after.as_ref())) else {
            return (Outcome::NotText, Vec::new(), None);
        };
        if a == b {
            return (Outcome::Same, Vec::new(), None);
        }
        let whole;
        let (outcome, edits) = match &self.edits {
            Some(edits) => (Outcome::Blocks, edits.as_slice()),
            None => {
                whole = [between(&a, &b)];
                (Outcome::Coarse, whole.as_slice())
            }
        };
        let runs = runs(edits, &a);
        let rows = runs.iter().flat_map(|run| {
            let (a, b) = (&a, &b);
            (0..run.count).map(move |i| {
                let before = run.before + if run.sign == Some('+') { 0 } else { i };
                let after = run.after + if run.sign == Some('-') { 0 } else { i };
                Row {
                    block: run.block,
                    sign: run.sign,
                    before,
                    after,
                    line: if run.sign == Some('+') {
                        b[after]
                    } else {
                        a[before]
                    },
                }
            })
        });
        let (blocks, next) = part(rows, at, room);
        (outcome, blocks, next)
    }

    /// Exact text of `range` on one side, from `at`. The end can lie past
    /// the last line, the start cannot.
    pub fn passage(
        &self,
        side: Pane,
        range: Range<usize>,
        at: At,
        room: usize,
    ) -> Option<(Passage, Option<At>)> {
        let file = match side {
            Pane::Before => self.before.as_ref(),
            Pane::After => self.after.as_ref(),
        };
        let all = lines(file)?;
        let chosen = all.get(range.start..range.end.min(all.len()))?;
        let rows = chosen.iter().enumerate().map(|(i, line)| Row {
            block: 0,
            sign: None,
            before: range.start + i,
            after: range.start + i,
            line,
        });
        let (mut blocks, next) = part(rows, at, room);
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

fn runs(edits: &[GitLineEdit], a: &[&str]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut block = 0;
    let (mut x, mut y) = (0, 0);
    let mut push = |block, sign, before, after, count| {
        if count > 0 {
            runs.push(Run {
                block,
                sign: Some(sign),
                before,
                after,
                count,
            });
        }
    };
    for (i, edit) in edits.iter().enumerate() {
        let [before, removed, after, added] =
            [edit.before, edit.removed, edit.after, edit.added].map(|n| n as usize);
        let gap = &a[x..before];
        let lead = near(gap.iter().rev());
        let tail = if i == 0 { 0 } else { near(gap.iter()) };
        if i > 0 && tail + lead >= gap.len() {
            push(block, ' ', x, y, gap.len());
        } else {
            push(block, ' ', x, y, tail);
            block += 1;
            push(block, ' ', before - lead, after - lead, lead);
        }
        push(block, '-', before, after, removed);
        push(block, '+', before + removed, after, added);
        (x, y) = (before + removed, after + added);
    }
    push(block, ' ', x, y, near(a[x..].iter()));
    runs
}

fn part<'a>(
    rows: impl Iterator<Item = Row<'a>>,
    at: At,
    mut room: usize,
) -> (Vec<Block>, Option<At>) {
    let mut blocks: Vec<Block> = Vec::new();
    let mut open = None;
    for (n, row) in rows.enumerate().skip(at.row) {
        let byte = if n == at.row { at.byte } else { 0 };
        let rest = &row.line[byte..];
        let fresh = open != Some(row.block);
        let mark = if row.sign.is_some() && !row.line.ends_with('\n') {
            UNFINISHED
        } else {
            ""
        };
        let frame = if fresh { FRAME } else { 0 } + usize::from(row.sign.is_some());
        let (taken, used) = fit(rest, room.saturating_sub(frame));
        let cost = frame + used + mark.chars().map(cost).sum::<usize>();
        let whole = taken == rest.len() && cost <= room;
        // Only a line too long for a part of its own is ever divided.
        if !blocks.is_empty() && (!whole || (fresh && blocks.len() == BLOCKS)) {
            return (blocks, Some(At { row: n, byte }));
        }
        if fresh {
            open = Some(row.block);
            blocks.push(Block {
                before: [row.before; 2],
                after: [row.after; 2],
                offset: (byte > 0).then_some(byte),
                cut: false,
                text: String::new(),
            });
        }
        if let Some(block) = blocks.last_mut() {
            block.text.extend(row.sign);
            block.text.push_str(&rest[..taken]);
            if row.sign != Some('+') {
                block.before[1] = row.before + 1;
            }
            if row.sign != Some('-') {
                block.after[1] = row.after + 1;
            }
            if whole {
                block.text.push_str(mark);
            } else {
                block.cut = true;
                return (
                    blocks,
                    Some(At {
                        row: n,
                        byte: byte + taken,
                    }),
                );
            }
        }
        room = room.saturating_sub(cost);
    }
    (blocks, None)
}

/// How much of `text` fits, in its own bytes and in those of its JSON.
/// The first character always fits, so every part moves on.
fn fit(text: &str, room: usize) -> (usize, usize) {
    let mut used = 0;
    for (i, c) in text.char_indices() {
        if i > 0 && used + cost(c) > room {
            return (i, used);
        }
        used += cost(c);
    }
    (text.len(), used)
}

/// Bytes of one character inside a JSON string.
fn cost(c: char) -> usize {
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
    fn rebuild(pair: &GitComparison, before: &str, room: usize) -> (String, usize) {
        let mut sides = [BTreeMap::<usize, String>::new(), BTreeMap::new()];
        let (mut removed, mut added) = (BTreeSet::new(), BTreeSet::new());
        let mut at = At::default();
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
                Some(next) => at = next,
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
            let pair = pair(before, after);
            assert_eq!(pair.blocks(At::default(), 1024).0, outcome);
            let (text, parts) = rebuild(&pair, before.unwrap_or(""), 1024);
            assert_eq!(text, after.unwrap_or(""));
            assert_eq!(parts == 1, one);
        }
    }

    #[test]
    fn no_blocks_never_pass_for_no_change() {
        let mut same = pair(Some("a\n"), Some("a\n"));
        same.edits = None;
        assert_eq!(
            same.blocks(At::default(), 1024),
            (Outcome::Same, vec![], None)
        );
        let mut lost = pair(Some("a\n"), Some("b\n"));
        lost.edits = None;
        assert_eq!(lost.blocks(At::default(), 1024).1[0].text, "-a\n+b\n");
        lost.after = file(GitContent::TooLarge { size: 9 });
        assert_eq!(
            lost.blocks(At::default(), 1024),
            (Outcome::NotText, vec![], None)
        );
    }

    #[test]
    fn a_passage_reads_the_exact_lines_and_only_existing_ones() {
        let long = "й".repeat(3000);
        let text = format!("a\r\n{long}\nend");
        let pair = pair(None, Some(&text));
        let (mut at, mut read, mut offsets) = (At::default(), String::new(), vec![]);
        loop {
            let (part, next) = pair.passage(Pane::After, 1..9, at, 1024).unwrap();
            offsets.push(part.offset.unwrap_or(0));
            assert_eq!(part.lines[0], if read.len() > long.len() { 2 } else { 1 });
            read += &part.text;
            let Some(next) = next else { break };
            at = next;
        }
        assert_eq!(read, format!("{long}\nend"));
        assert_eq!(offsets[..3], [0, 912, 1824]);
        for range in [3..4, 1..1, 2..1] {
            assert!(pair
                .passage(Pane::After, range, At::default(), 1024)
                .is_none());
        }
        assert!(pair
            .passage(Pane::Before, 0..1, At::default(), 1024)
            .is_none());
    }
}

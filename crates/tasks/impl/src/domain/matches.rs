//! What a person's search finds over the whole board, every team's and the
//! closed tasks too: each task once, with the found words marked in its
//! title and in one snippet of its text.
//! A number names its task, first. Codes and data only; the page orders the
//! sections.

mod palette;

use std::collections::BTreeMap;
use std::ops::Range;

use serde::Serialize;
use ts_rs::TS;

use super::board::Board;
use super::model::TASK_KEY_PREFIX;
use super::read::Matched;
pub use palette::{palette_matches, PaletteRange};
pub(super) use palette::PaletteIndex;

/// How much of a snippet stands before its first found word, in characters:
/// little, so that the word is in sight in a narrow row.
const SNIPPET_LEAD: usize = 15;
/// How long a snippet is, in characters.
const SNIPPET_LENGTH: usize = 160;

/// A run of a text, found by the search or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct MatchPiece {
    pub text: String,
    pub hit: bool,
}

/// The words around the first one found in a task's brief or a comment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Snippet {
    pub from: Matched,
    pub pieces: Vec<MatchPiece>,
}

/// A task a person's search found, by its key: the page holds the rest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Match {
    pub id: String,
    /// The palette checks that this key still names the task it found.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub uid: Option<String>,
    /// The search is this task's number.
    pub number: bool,
    /// Its whole title; empty when no word of it was found.
    pub title: Vec<MatchPiece>,
    /// None when nothing was found outside its title.
    pub snippet: Option<Snippet>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Matches {
    pub hits: Vec<Match>,
    /// The store had more than the search reads: `hits` are the best of them,
    /// and any count of them is a minimum.
    pub more: bool,
    /// Position of the next palette page in this snapshot, absent for store searches.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next: Option<usize>,
}

/// A saved text with what the search found in it, in bytes, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marked {
    pub text: String,
    pub marks: Vec<Range<usize>>,
}

/// A document the store found: a task's own, its title apart, or a comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundText {
    pub uid: String,
    /// The comment, by its number; none for the task itself.
    pub comment: Option<i64>,
    /// The title as it was saved; none for a comment.
    pub title: Option<Marked>,
    pub text: Marked,
}

/// The tasks of `found`, in the store's ranking, and the one `query` names by
/// its number before them. The search reads what was saved: a task no longer
/// on the board is passed over, and so is a title renamed since.
pub fn matches(board: &Board, query: &str, found: &[FoundText]) -> Vec<Match> {
    let mut hits: Vec<Match> = Vec::new();
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    if let Some(task) = numbered_key(query).and_then(|key| board.find(&key)) {
        places.insert(&task.uid, 0);
        hits.push(Match { id: task.id.clone(), uid: None, number: true, title: Vec::new(), snippet: None });
    }
    for document in found {
        let Some(task) = board.by_uid(&document.uid) else { continue };
        let title = document.title.as_ref().filter(|title| !title.marks.is_empty() && title.text == task.title);
        let snippet = snippet_of(document);
        if title.is_none() && snippet.is_none() {
            continue;
        }
        let place = *places.entry(&task.uid).or_insert_with(|| {
            hits.push(Match { id: task.id.clone(), uid: None, number: false, title: Vec::new(), snippet: None });
            hits.len() - 1
        });
        let hit = &mut hits[place];
        if let Some(title) = title {
            hit.title = pieces(&title.text, &title.marks, 0..title.text.len());
        }
        hit.snippet = hit.snippet.take().or(snippet);
    }
    hits
}

/// The task `query` names: `task-1050`, or its number alone.
fn numbered_key(query: &str) -> Option<String> {
    let query = query.trim();
    let number = match query.split_at_checked(TASK_KEY_PREFIX.len()) {
        Some((prefix, number)) if prefix.eq_ignore_ascii_case(TASK_KEY_PREFIX) => number,
        _ => query,
    };
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(format!("{TASK_KEY_PREFIX}{number}"))
}

fn snippet_of(document: &FoundText) -> Option<Snippet> {
    let Marked { text, marks } = &document.text;
    let from = document.comment.map_or(Matched::Brief, |n| Matched::Comment { n });
    Some(snippet(text, marks.first()?, from, |window| pieces(text, marks, window)))
}

fn snippet(text: &str, first: &Range<usize>, from: Matched, marked: impl FnOnce(Range<usize>) -> Vec<MatchPiece>) -> Snippet {
    let window = window_of(text, first);
    let mut cut = marked(window.clone());
    if window.start > 0 {
        extend(&mut cut, 0, "…");
    }
    if window.end < text.len() {
        let end = cut.len();
        extend(&mut cut, end, "…");
    }
    Snippet { from, pieces: cut }
}

/// `sign` before the first of `pieces` (`at` 0) or after the last: with the
/// plain text there, or as a piece of its own beside a found word.
fn extend(pieces: &mut Vec<MatchPiece>, at: usize, sign: &str) {
    let beside = if at == 0 { pieces.first_mut() } else { pieces.last_mut() };
    match beside {
        Some(piece) if !piece.hit && at == 0 => piece.text.insert_str(0, sign),
        Some(piece) if !piece.hit => piece.text.push_str(sign),
        _ => pieces.insert(at, MatchPiece { text: sign.into(), hit: false }),
    }
}

/// The part of `text` a snippet shows around `first`: cut between words, and
/// inside one only when it is longer than the snippet has room for.
fn window_of(text: &str, first: &Range<usize>) -> Range<usize> {
    let lead = text[..first.start].char_indices().rev().nth(SNIPPET_LEAD - 1).map_or(0, |(at, _)| at);
    let start = if lead == 0 {
        0
    } else {
        text[lead..first.start].char_indices().find(|(_, c)| c.is_whitespace()).map_or(lead, |(at, c)| lead + at + c.len_utf8())
    };
    let room = text[start..].char_indices().nth(SNIPPET_LENGTH).map_or(text.len(), |(at, _)| start + at).max(first.end);
    let end = if room == text.len() { room } else { text[first.end..room].rfind(char::is_whitespace).map_or(room, |at| first.end + at) };
    start..end
}

/// `range` of a marked text as runs, found and not, in order.
fn pieces(text: &str, marks: &[Range<usize>], range: Range<usize>) -> Vec<MatchPiece> {
    let mut runs = Vec::new();
    let mut run = |from: usize, to: usize, hit: bool| {
        if from < to {
            runs.push(MatchPiece { text: text[from..to].to_string(), hit });
        }
    };
    let mut at = range.start;
    for mark in marks {
        let (from, to) = (mark.start.clamp(at, range.end), mark.end.clamp(at, range.end));
        run(at, from, false);
        run(from, to, true);
        at = to;
    }
    run(at, range.end, false);
    runs
}

#[cfg(test)]
mod tests {
    use super::super::model::{Task, TaskStatus};
    use super::super::support::{board, in_status, task};
    use super::*;

    /// `text` with what stands in `[` `]` found.
    fn marked(text: &str) -> Marked {
        let mut found = Marked { text: String::new(), marks: Vec::new() };
        let mut open = 0;
        for c in text.chars() {
            match c {
                '[' => open = found.text.len(),
                ']' => found.marks.push(open..found.text.len()),
                c => found.text.push(c),
            }
        }
        found
    }

    /// `pieces` written the same way.
    fn shown(pieces: &[MatchPiece]) -> String {
        pieces.iter().map(|piece| if piece.hit { format!("[{}]", piece.text) } else { piece.text.clone() }).collect()
    }

    fn own(id: &str, title: &str, body: &str) -> FoundText {
        FoundText { uid: format!("uid-{id}"), comment: None, title: Some(marked(title)), text: marked(body) }
    }

    fn comment(id: &str, n: i64, body: &str) -> FoundText {
        FoundText { uid: format!("uid-{id}"), comment: Some(n), title: None, text: marked(body) }
    }

    fn titled(id: &str, title: &str) -> Task {
        Task { title: title.into(), ..task(id) }
    }

    /// The hits as (key, number, title, where, snippet).
    fn told(hits: &[Match]) -> Vec<(&str, bool, String, Option<Matched>, String)> {
        hits.iter()
            .map(|hit| {
                let snippet = hit.snippet.as_ref();
                (hit.id.as_str(), hit.number, shown(&hit.title), snippet.map(|s| s.from), snippet.map(|s| shown(&s.pieces)).unwrap_or_default())
            })
            .collect()
    }

    #[test]
    fn a_task_is_one_hit_where_its_best_document_stands_with_its_title_and_its_best_text() {
        let b = board(vec![titled("task-1", "Build the parser"), Task { team_id: Some("team-2".into()), ..in_status("task-2", TaskStatus::Done) }], vec![]);
        let found = [comment("task-1", 3, "the [parser] waits"), comment("task-2", 1, "a [parser]"), own("task-1", "Build the [parser]", "A [parser] of tokens"), comment("task-9", 1, "[parser]")];
        assert_eq!(
            told(&matches(&b, "parser", &found)),
            [
                ("task-1", false, "Build the [parser]".to_string(), Some(Matched::Comment { n: 3 }), "the [parser] waits".to_string()),
                // Another team's, and closed.
                ("task-2", false, String::new(), Some(Matched::Comment { n: 1 }), "a [parser]".to_string()),
            ],
            "a task gone from the board is passed over"
        );
    }

    #[test]
    fn a_match_in_the_title_alone_has_no_snippet_until_a_comment_has_one() {
        let b = board(vec![titled("task-1", "Parser")], vec![]);
        let title = own("task-1", "[Parser]", "Tokens first");
        assert_eq!(told(&matches(&b, "parser", std::slice::from_ref(&title))), [("task-1", false, "[Parser]".to_string(), None, String::new())]);
        let both = matches(&b, "parser", &[title, comment("task-1", 2, "a [parser]")]);
        assert_eq!(told(&both), [("task-1", false, "[Parser]".to_string(), Some(Matched::Comment { n: 2 }), "a [parser]".to_string())]);
    }

    #[test]
    fn a_title_renamed_since_it_was_saved_marks_nothing() {
        let b = board(vec![titled("task-1", "Lexer")], vec![]);
        assert_eq!(told(&matches(&b, "parser", &[own("task-1", "[Parser]", "the [parser]")])), [("task-1", false, String::new(), Some(Matched::Brief), "the [parser]".to_string())]);
        assert!(matches(&b, "parser", &[own("task-1", "[Parser]", "")]).is_empty(), "nothing of it left to show");
    }

    #[test]
    fn a_number_names_its_task_first_with_its_words_marked_too() {
        let b = board(vec![titled("task-12", "Lexer"), titled("task-1050", "After 1050")], vec![]);
        let found = [comment("task-12", 1, "see [1050]"), own("task-1050", "After [1050]", "")];
        let named = [("task-1050", true, "After [1050]".to_string(), None, String::new()), ("task-12", false, String::new(), Some(Matched::Comment { n: 1 }), "see [1050]".to_string())];
        for query in ["1050", "task-1050", " Task-1050 "] {
            let hits = matches(&b, query, &found);
            assert_eq!(told(&hits), named, "{query}");
            assert!(hits.iter().all(|hit| serde_json::to_value(hit).unwrap().get("uid").is_none()), "the board search keeps its wire format");
        }
        // Not saved yet: found by its number.
        assert_eq!(told(&matches(&b, "12", &[])), [("task-12", true, String::new(), None, String::new())]);
        for words in ["9", "task-", "", "12 parsers", "task-12x", "задача-12"] {
            assert!(matches(&b, words, &[]).is_empty(), "{words:?} names no task");
        }
    }

    #[test]
    fn a_snippet_marks_the_found_words_alone_and_leaves_the_text_s_own_brackets() {
        let b = board(vec![task("task-1")], vec![]);
        let text = "- [ ] read [x](url)";
        let from = text.find("read").unwrap();
        let mark = from..from + 4;
        let found = FoundText { uid: "uid-task-1".into(), comment: Some(1), title: None, text: Marked { text: text.into(), marks: vec![mark] } };
        let hits = matches(&b, "read", &[found]);
        let pieces = &hits[0].snippet.as_ref().unwrap().pieces;
        let piece = |text: &str, hit| MatchPiece { text: text.into(), hit };
        assert_eq!(pieces, &[piece("- [ ] ", false), piece("read", true), piece(" [x](url)", false)]);
    }

    #[test]
    fn a_long_text_is_cut_between_words_around_the_first_found() {
        let b = board(vec![task("task-1")], vec![]);
        let cut = |text: &str| told(&matches(&b, "q", &[comment("task-1", 1, text)])).remove(0).4;
        let long = format!("{}[цель] {}[цель]", "слово ".repeat(30), "слово ".repeat(60));
        let shown = cut(&long);
        assert!(shown.starts_with("…слово ") && shown.ends_with("слово…"), "{shown}");
        assert_eq!(shown.matches("[цель]").count(), 1, "what is past its length is left out");
        assert!(shown.chars().count() <= SNIPPET_LENGTH + "……[]".chars().count(), "{shown}");
        // Text with no space to cut at is cut where the room ends.
        let solid = cut(&format!("{}[q]{}", "x".repeat(300), "y".repeat(300)));
        assert_eq!(solid.chars().count(), SNIPPET_LENGTH + "……[]".chars().count());
        assert_eq!(cut("[q]"), "[q]");
    }
}

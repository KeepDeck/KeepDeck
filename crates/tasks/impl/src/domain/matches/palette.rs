//! The palette searches the live tasks, including comments. Each word may
//! be in a different field, even in a different comment of the same task.

use std::collections::BTreeMap;
use std::ops::Range;
mod index;
pub(in crate::domain) use index::PaletteIndex;

use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use ts_rs::TS;

use super::{numbered_key, pieces, snippet, Board, Match, MatchPiece, Matches};
use crate::domain::model::Task;
use crate::domain::read::Matched;

const PAGE: usize = 64;

/// The page uses the cursor only with the same query, scope and snapshot.
#[derive(Debug, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct PaletteRange {
    #[serde(default)]
    pub start: usize,
    #[ts(optional)]
    pub team_id: Option<String>,
    #[ts(optional)]
    pub role: Option<String>,
}

impl PaletteRange {
    fn includes(&self, task: &Task) -> bool {
        self.team_id.as_ref().is_none_or(|id| task.team_id.as_ref() == Some(id))
            && self.role.as_ref().is_none_or(|role| task.assignee.as_ref() == Some(role))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Title,
    Row,
    Text,
}

/// Visit exact number, exact title, other visible fields, then text. The cursor identifies
/// the first unreturned hit by pass and reverse position, so later pages
/// need neither a sort nor a replay of earlier matches.
pub fn palette_matches(board: &Board, query: &str, teams: &BTreeMap<String, String>, range: &PaletteRange) -> Matches {
    let mut found = Matches { hits: Vec::new(), more: false, next: None };
    let words = query.split_whitespace().map(|word| RegexBuilder::new(&regex::escape(word)).case_insensitive(true).build());
    let Ok(words) = words.collect::<Result<Vec<_>, _>>() else { return found };
    if words.is_empty() { return found; }
    let terms = query.split_whitespace().zip(&words).map(|(word, pattern)| index::Term::new(word, pattern, teams)).collect::<Vec<_>>();
    let exact = numbered_key(query).and_then(|key| board.find(&key)).filter(|task| range.includes(task));
    if let Some(task) = exact.filter(|_| range.start == 0) {
        found.hits.push(hit(task, &words, true, None));
    }
    let tasks = board.tasks();
    let n = tasks.len();
    let title = index::title_key(query);
    for (pass, kind) in [Pass::Title, Pass::Row, Pass::Text].into_iter().enumerate() {
        let base = pass * n;
        let deep = kind == Pass::Text;
        let skip = range.start.saturating_sub(base + 1);
        let end = n.saturating_sub(skip);
        for at in (0..end.div_ceil(index::WIDTH)).rev() {
            let from = at * index::WIDTH;
            let block = &tasks[from..n.min(from + index::WIDTH)];
            let mut candidates = match kind {
                Pass::Title => board.palette.titles(at, block, &title),
                Pass::Row => board.palette.candidates(at, block, &terms, false) & !board.palette.titles(at, block, &title),
                Pass::Text => board.palette.candidates(at, block, &terms, true),
            };
            while candidates != 0 {
                let i = (u128::BITS - 1 - candidates.leading_zeros()) as usize;
                candidates ^= 1u128 << i;
                let task = &block[i];
                if from + i >= end || exact.is_some_and(|one| one.uid == task.uid) || !range.includes(task) { continue; }
                let team = task.team_id.as_deref().map(|id| teams.get(id).map_or(id, String::as_str)).unwrap_or_default();
                if let Some(item) = matching(task, team, &words, deep) {
                    if found.hits.len() == PAGE {
                        found.more = true;
                        found.next = Some(base + n - (from + i));
                        return found;
                    }
                    found.hits.push(item);
                }
            }
        }
    }
    found
}

fn matching(task: &Task, team: &str, words: &[Regex], deep: bool) -> Option<Match> {
    let mut source = None;
    for word in words {
        if word.is_match(&task.id) || word.is_match(&task.title) || word.is_match(team)
            || task.assignee.as_ref().is_some_and(|role| word.is_match(role)) || task.labels.iter().any(|label| word.is_match(label))
        {
            continue;
        }
        if !deep { return None; }
        let brief = std::iter::once((task.body.as_str(), Matched::Brief));
        let comments = task.comments.iter().rev().map(|c| (c.body.as_str(), Matched::Comment { n: c.n as i64 }));
        let place = brief.chain(comments).find_map(|(text, from)| word.find(text).map(|m| (text, from, m.range())))?;
        source.get_or_insert(place);
    }
    if deep != source.is_some() { return None; }
    let context = source.map(|(text, from, first)| snippet(text, &first, from, |window| marked(text, window, words)));
    Some(hit(task, words, false, context))
}

fn hit(task: &Task, words: &[Regex], number: bool, snippet: Option<super::Snippet>) -> Match {
    // Only mark a task once all words matched, and only inside the window
    // that will be sent to the page.
    let title = marked(&task.title, 0..task.title.len(), words);
    Match { id: task.id.clone(), uid: Some(task.uid.clone()), number, title, snippet }
}

fn marked(text: &str, window: Range<usize>, words: &[Regex]) -> Vec<MatchPiece> {
    let text = &text[window];
    let mut marks: Vec<_> = words.iter().flat_map(|word| word.find_iter(text).map(|m| m.range())).collect();
    if marks.is_empty() {
        return Vec::new();
    }
    marks.sort_unstable_by_key(|mark| mark.start);
    pieces(text, &marks, 0..text.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use crate::domain::model::TaskComment;
    use crate::domain::support::task;

    #[test]
    fn fragments_can_span_the_row_brief_and_separate_comments_of_one_task() {
        let mut item = task("task-3513");
        item.uid = "uid-replacement".into();
        item.title = "Поиск C++".into();
        item.body = "Discovery".into();
        item.labels = vec!["feature".into()];
        item.assignee = Some("analyst-1".into());
        let comment = |n, body: &str| TaskComment { n, author_team_id: Some("team-1".into()), at: 0, body: body.into(), from: "lead".into() };
        item.comments = vec![comment(1, "Сообщение"), comment(2, "добавлено")];
        let board = Board::new(3514, vec![Arc::new(item), Arc::new(task("task-8"))], vec![]);
        let mut teams = BTreeMap::from([("team-1".into(), "Palette".into())]);
        let query = "351 ИСК c++ lett LYST eat общ добав cov";
        let result = palette_matches(&board, query, &teams, &PaletteRange::default());
        let [hit] = result.hits.as_slice() else { panic!("{result:?}") };
        assert_eq!(hit.id, "task-3513");
        assert_eq!(serde_json::to_value(hit).unwrap()["uid"], "uid-replacement");
        assert!(!hit.number);
        assert_eq!(hit.title.iter().filter(|p| p.hit).map(|p| p.text.as_str()).collect::<Vec<_>>(), ["иск", "C++"]);
        let snippet = hit.snippet.as_ref().unwrap();
        assert_eq!(snippet.from, Matched::Comment { n: 1 });
        assert_eq!(snippet.pieces[1], MatchPiece { text: "общ".into(), hit: true });
        assert!(palette_matches(&board, "351 task-8", &teams, &PaletteRange::default()).hits.is_empty());
        teams.insert("team-1".into(), "Deck".into());
        assert!(palette_matches(&board, query, &teams, &PaletteRange::default()).hits.is_empty());
    }

    #[test]
    fn search_follows_the_snapshot_when_a_comment_is_edited_or_a_task_is_added() {
        let mut item = task("task-1");
        item.comments.push(TaskComment { n: 1, at: 1, from: "lead".into(), author_team_id: None, body: "Изменение ς ſK".into() });
        let original = Board::new(2, vec![Arc::new(item.clone())], vec![]);
        let find = |board: &Board, text: &str| palette_matches(board, text, &BTreeMap::new(), &PaletteRange::default()).hits.len();
        assert_eq!(find(&original, "МЕН Σ SK"), 1);
        let mut edited = original.clone();
        item.comments[0].body = "replacement".into();
        edited.replace_task(Arc::new(item));
        assert_eq!(find(&edited, "МЕН"), 0);
        assert_eq!(find(&edited, "place"), 1);
        assert_eq!(find(&original, "place"), 0);
        edited.add(Arc::new(Task { title: "another replacement".into(), ..task("task-2") }));
        assert_eq!(find(&edited, "place"), 2);
    }

    #[test]
    fn team_and_role_filter_before_paging_and_a_page_can_continue_in_comments() {
        let mut tasks = Vec::new();
        for n in 1..=200 {
            let mut item = task(&format!("task-{n}"));
            if n > 100 { item.team_id = Some("team-2".into()); }
            item.assignee = Some(if n == 1 { "other" } else { "lead" }.into());
            if n <= 40 {
                item.comments.push(TaskComment { n: 1, at: 0, author_team_id: None, from: "lead".into(), body: "match".into() });
            } else {
                item.title = "match".into();
            }
            tasks.push(Arc::new(item));
        }
        let board = Board::new(201, tasks, vec![]);
        let mut range = PaletteRange { team_id: Some("team-1".into()), role: Some("lead".into()), start: 0 };
        let search = |range: &PaletteRange| palette_matches(&board, "match", &BTreeMap::new(), range);
        let first = search(&range);
        assert_eq!(first.hits.len(), PAGE);
        assert!(first.hits[59].snippet.is_none());
        assert!(first.hits[60].snippet.is_some());
        range.start = first.next.unwrap();
        let second = search(&range);
        assert!(!second.more);
        let all: Vec<_> = first.hits.iter().chain(&second.hits).map(|hit| hit.id.clone()).collect();
        assert!(all.into_iter().eq((2..=100).rev().map(|n| format!("task-{n}"))));
    }

    #[test]
    fn exact_titles_precede_newer_fragments_across_pages_but_follow_the_number() {
        let mut tasks = vec![Arc::new(Task { title: "Wallet".into(), ..task("task-1") })];
        tasks.extend((2..=65).map(|n| Arc::new(Task { title: format!("Fix wallet {n}"), ..task(&format!("task-{n}")) })));
        tasks.push(Arc::new(Task { title: "1".into(), ..task("task-66") }));
        let board = Board::new(67, tasks, vec![]);
        let teams = BTreeMap::new();
        let first = palette_matches(&board, " wallet ", &teams, &PaletteRange::default());
        assert_eq!(first.hits.len(), PAGE);
        assert_eq!(first.hits[0].id, "task-1");
        assert!(!first.hits[0].number);
        let second = palette_matches(&board, " wallet ", &teams, &PaletteRange { start: first.next.unwrap(), ..Default::default() });
        let ids = first.hits.iter().chain(&second.hits).map(|hit| hit.id.clone());
        assert!(ids.eq(std::iter::once("task-1".to_string()).chain((2..=65).rev().map(|n| format!("task-{n}")))));
        assert!(!second.more);

        let numbered = palette_matches(&board, "1", &teams, &PaletteRange::default());
        assert_eq!(numbered.hits[0].id, "task-1");
        assert!(numbered.hits[0].number);
        assert_eq!(numbered.hits[1].id, "task-66");
        assert!(!numbered.hits[1].number);
    }

    #[test]
    fn equal_titles_can_span_pages_and_a_rename_only_changes_the_new_snapshot() {
        let tasks = (1..=65).map(|n| Arc::new(Task { title: "Кошелёк".into(), ..task(&format!("task-{n}")) })).collect();
        let board = Board::new(66, tasks, vec![]);
        let page = |board: &Board, start| palette_matches(board, "КОШЕЛЁК", &BTreeMap::new(), &PaletteRange { start, ..Default::default() });
        let first = page(&board, 0);
        let mut edited = board.clone();
        let mut row = (**board.tasks().last().unwrap()).clone();
        row.title = "Изменить кошелёк".into();
        edited.replace_task(Arc::new(row));
        for (snapshot, next, last) in [(&board, first.next.unwrap(), "task-1"), (&edited, page(&edited, 0).next.unwrap(), "task-65")] {
            let tail = page(snapshot, next);
            assert_eq!(tail.hits.len(), 1);
            assert_eq!(tail.hits[0].id, last);
            assert!(!tail.more);
        }
    }

    #[test]
    fn an_exact_number_beats_even_a_thousand_newer_partial_matches() {
        let mut tasks = vec![Arc::new(task("task-1"))];
        tasks.extend((10000..11000).map(|n| Arc::new(task(&format!("task-{n}")))));
        let board = Board::new(11000, tasks, vec![]);
        let mut range = PaletteRange::default();
        let mut ids = Vec::new();
        loop {
            let result = palette_matches(&board, " TASK-1 ", &BTreeMap::new(), &range);
            assert!(result.hits.len() <= PAGE);
            assert_eq!(result.hits[0].number, ids.is_empty());
            ids.extend(result.hits.into_iter().map(|hit| hit.id));
            assert_eq!(result.more, result.next.is_some());
            let Some(next) = result.next else { break };
            assert!(next > range.start);
            range.start = next;
        }
        let expected = std::iter::once("task-1".to_string()).chain((10000..11000).rev().map(|n| format!("task-{n}")));
        assert!(ids.into_iter().eq(expected));
    }
}

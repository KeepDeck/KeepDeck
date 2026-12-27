//! The palette searches the live tasks, including comments. Each word may
//! be in a different field, even in a different comment of the same task.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use regex::{Regex, RegexBuilder};

use super::{numbered_key, pieces, snippet, Match, MatchPiece, Matches};
use crate::domain::model::Task;
use crate::domain::read::Matched;

/// Exact number first, then matches visible on the row, then those that
/// need a snippet. Within each group the newest task comes first.
pub fn palette_matches(tasks: &[Arc<Task>], query: &str, teams: &BTreeMap<String, String>) -> Matches {
    let mut found = Matches { hits: Vec::new(), more: false };
    // Literal Unicode case folding keeps byte offsets in the original text.
    let words = query.split_whitespace().map(|word| RegexBuilder::new(&regex::escape(word)).case_insensitive(true).build());
    let Ok(words) = words.collect::<Result<Vec<_>, _>>() else { return found };
    if words.is_empty() {
        return found;
    }
    let key = numbered_key(query);
    for task in tasks.iter().rev() {
        let team = task.team_id.as_deref().map(|id| teams.get(id).map_or(id, String::as_str)).unwrap_or_default();
        if let Some(hit) = matching(task, team, &words, key.as_ref() == Some(&task.id)) {
            found.hits.push(hit);
        }
    }
    found.hits.sort_by_key(|hit| (!hit.number, hit.snippet.is_some()));
    found
}

fn matching(task: &Task, team: &str, words: &[Regex], number: bool) -> Option<Match> {
    let mut source = None;
    for word in words {
        if word.is_match(&task.id) || word.is_match(&task.title) || word.is_match(team)
            || task.assignee.as_ref().is_some_and(|role| word.is_match(role)) || task.labels.iter().any(|label| word.is_match(label))
        {
            continue;
        }
        let brief = std::iter::once((task.body.as_str(), Matched::Brief));
        let comments = task.comments.iter().rev().map(|c| (c.body.as_str(), Matched::Comment { n: c.n as i64 }));
        let place = brief.chain(comments).find_map(|(text, from)| word.find(text).map(|m| (text, from, m.range())))?;
        source.get_or_insert(place);
    }
    // Only mark a task once all words matched, and only inside the window
    // that will be sent to the page.
    let title = marked(&task.title, 0..task.title.len(), words);
    let snippet = source.map(|(text, from, first)| snippet(text, &first, from, |window| marked(text, window, words)));
    Some(Match { id: task.id.clone(), uid: Some(task.uid.clone()), number, title, snippet })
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
        let tasks = [Arc::new(item), Arc::new(task("task-8"))];
        let mut teams = BTreeMap::from([("team-1".into(), "Palette".into())]);
        let query = "351 ИСК c++ lett LYST eat общ добав cov";
        let result = palette_matches(&tasks, query, &teams);
        let [hit] = result.hits.as_slice() else { panic!("{result:?}") };
        assert_eq!(hit.id, "task-3513");
        assert_eq!(serde_json::to_value(hit).unwrap()["uid"], "uid-replacement");
        assert!(!hit.number);
        assert_eq!(hit.title.iter().filter(|p| p.hit).map(|p| p.text.as_str()).collect::<Vec<_>>(), ["иск", "C++"]);
        let snippet = hit.snippet.as_ref().unwrap();
        assert_eq!(snippet.from, Matched::Comment { n: 1 });
        assert_eq!(snippet.pieces[1], MatchPiece { text: "общ".into(), hit: true });
        assert!(palette_matches(&tasks, "351 task-8", &teams).hits.is_empty());
        teams.insert("team-1".into(), "Deck".into());
        assert!(palette_matches(&tasks, query, &teams).hits.is_empty());
    }

    #[test]
    fn an_exact_number_beats_even_a_thousand_newer_partial_matches() {
        let mut tasks = vec![Arc::new(task("task-1"))];
        tasks.extend((10000..11000).map(|n| Arc::new(task(&format!("task-{n}")))));
        let result = palette_matches(&tasks, " TASK-1 ", &BTreeMap::new());
        assert_eq!(result.hits.len(), tasks.len());
        assert!(!result.more);
        assert!(result.hits[0].number);
        assert_eq!(result.hits[0].id, "task-1");
        assert_eq!(result.hits[1].id, "task-10999");
    }
}

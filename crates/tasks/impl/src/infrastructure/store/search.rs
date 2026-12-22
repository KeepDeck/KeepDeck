//! Full-text search over the tasks (title and brief) and their comments.
//!
//! The ONE place the store speaks SQL by hand: an FTS5 table is a virtual
//! table Diesel's DSL does not describe (it is filtered out of
//! `schema.rs`). Every statement binds its values; nothing is spliced in.
//! Covered by its own tests, since the compiler does not check these.

use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};

use super::error::Result;
use super::model::{MarkedHit, MarkedText, SearchHit};
use super::schema::{fts_docs, tasks};

/// Between a task's title, always one line, and its brief in its document.
const TITLE_END: char = '\n';

/// The task's own document — its title and brief as they are now.
pub fn index_task(conn: &mut SqliteConnection, uid: &str, title: &str, body: &str) -> Result<()> {
    let text = format!("{title}{TITLE_END}{body}");
    let doc: Option<i64> = fts_docs::table
        .filter(fts_docs::uid.eq(uid))
        .filter(fts_docs::n.is_null())
        .select(fts_docs::doc)
        .first(conn)
        .optional()?;
    match doc {
        Some(doc) => {
            diesel::sql_query("UPDATE search SET text = ? WHERE rowid = ?")
                .bind::<Text, _>(text)
                .bind::<BigInt, _>(doc)
                .execute(conn)?;
        }
        None => add(conn, uid, None, &text)?,
    }
    Ok(())
}

/// A comment, once — comments are never edited.
pub fn index_comment(conn: &mut SqliteConnection, uid: &str, n: i64, body: &str) -> Result<()> {
    add(conn, uid, Some(n), body)
}

fn add(conn: &mut SqliteConnection, uid: &str, n: Option<i64>, text: &str) -> Result<()> {
    let doc: i64 = diesel::insert_into(fts_docs::table)
        .values((fts_docs::uid.eq(uid), fts_docs::n.eq(n)))
        .returning(fts_docs::doc)
        .get_result(conn)?;
    diesel::sql_query("INSERT INTO search(rowid, text) VALUES (?, ?)")
        .bind::<BigInt, _>(doc)
        .bind::<Text, _>(text)
        .execute(conn)?;
    Ok(())
}

/// Every document of a task, by key.
pub fn forget_task(conn: &mut SqliteConnection, uid: &str) -> Result<()> {
    diesel::sql_query("DELETE FROM search WHERE rowid IN (SELECT doc FROM fts_docs WHERE uid = ?)")
        .bind::<Text, _>(uid)
        .execute(conn)?;
    diesel::delete(fts_docs::table.filter(fts_docs::uid.eq(uid))).execute(conn)?;
    Ok(())
}

/// Every document of a board's tasks — in two statements, whatever its size.
pub fn forget_board(conn: &mut SqliteConnection, board: &str) -> Result<()> {
    diesel::sql_query(
        "DELETE FROM search WHERE rowid IN
           (SELECT doc FROM fts_docs WHERE uid IN (SELECT uid FROM tasks WHERE board = ?))",
    )
    .bind::<Text, _>(board)
    .execute(conn)?;
    let on_board = tasks::table.filter(tasks::board.eq(board)).select(tasks::uid);
    diesel::delete(fts_docs::table.filter(fts_docs::uid.eq_any(on_board))).execute(conn)?;
    Ok(())
}

#[derive(QueryableByName)]
struct Hit {
    #[diesel(sql_type = Text)]
    uid: String,
    #[diesel(sql_type = Text)]
    board: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    n: Option<i64>,
    #[diesel(sql_type = Text)]
    snippet: String,
}

/// Tasks and comments matching `query`, best first; `boards` narrows to
/// those boards (empty: all).
pub fn search(conn: &mut SqliteConnection, query: &str, boards: &[String], limit: i64) -> Result<Vec<SearchHit>> {
    let fts = fts_query(query);
    if fts.is_empty() || limit <= 0 {
        return Ok(Vec::new());
    }
    // Ranked by FTS5, then narrowed to the boards asked for: the narrowing
    // is a join, so it costs nothing extra.
    let placeholders = vec!["?"; boards.len()].join(", ");
    let narrow = if boards.is_empty() { String::new() } else { format!("AND t.board IN ({placeholders})") };
    let sql = format!(
        "SELECT d.uid AS uid, t.board AS board, d.n AS n, snippet(search, 0, '[', ']', '…', 12) AS snippet
         FROM search s JOIN fts_docs d ON d.doc = s.rowid JOIN tasks t ON t.uid = d.uid
         WHERE search MATCH ? {narrow}
         ORDER BY rank LIMIT ?"
    );
    let mut q = diesel::sql_query(sql).into_boxed::<diesel::sqlite::Sqlite>().bind::<Text, _>(fts);
    for board in boards {
        q = q.bind::<Text, _>(board.clone());
    }
    let hits: Vec<Hit> = q.bind::<BigInt, _>(limit).load(conn)?;
    Ok(hits.into_iter().map(|h| SearchHit { uid: h.uid, board: h.board, comment: h.n, snippet: h.snippet }).collect())
}

/// What `highlight` writes around a found word: control characters no one
/// types. One already in a text is dropped with them.
const MARK_FROM: char = '\u{2}';
const MARK_TO: char = '\u{3}';

#[derive(QueryableByName)]
struct Highlighted {
    #[diesel(sql_type = Text)]
    uid: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    n: Option<i64>,
    #[diesel(sql_type = Text)]
    text: String,
}

/// Tasks and comments of `board` matching `query`, best first, each with its
/// whole text and the found words in it. It costs time with every hit, under
/// the store's lock: `limit` is what bounds it.
pub fn search_marked(conn: &mut SqliteConnection, query: &str, board: &str, limit: i64) -> Result<Vec<MarkedHit>> {
    let fts = fts_query(query);
    if fts.is_empty() || limit <= 0 {
        return Ok(Vec::new());
    }
    let hits: Vec<Highlighted> = diesel::sql_query(
        "SELECT d.uid AS uid, d.n AS n, highlight(search, 0, ?, ?) AS text
         FROM search s JOIN fts_docs d ON d.doc = s.rowid JOIN tasks t ON t.uid = d.uid
         WHERE search MATCH ? AND t.board = ?
         ORDER BY rank LIMIT ?",
    )
    .bind::<Text, _>(MARK_FROM.to_string())
    .bind::<Text, _>(MARK_TO.to_string())
    .bind::<Text, _>(fts)
    .bind::<Text, _>(board)
    .bind::<BigInt, _>(limit)
    .load(conn)?;
    Ok(hits
        .into_iter()
        .map(|hit| {
            let whole = marked(&hit.text);
            let (title, text) = if hit.n.is_none() { split_title(whole) } else { (None, whole) };
            MarkedHit { uid: hit.uid, comment: hit.n, title, text }
        })
        .collect())
}

/// A highlighted text without its marks' characters, and where they stood.
fn marked(highlighted: &str) -> MarkedText {
    let mut text = String::with_capacity(highlighted.len());
    let mut marks = Vec::new();
    let mut from = None;
    for c in highlighted.chars() {
        match c {
            MARK_FROM => from = Some(text.len()),
            MARK_TO => marks.extend(from.take().map(|from| from..text.len())),
            c => text.push(c),
        }
    }
    MarkedText { text, marks }
}

/// A task's document as its title and its brief; words found across the
/// title's end are marked in both.
fn split_title(whole: MarkedText) -> (Option<MarkedText>, MarkedText) {
    let end = whole.text.find(TITLE_END).unwrap_or(whole.text.len());
    let part = |from: usize, to: usize| MarkedText {
        text: whole.text[from..to].to_string(),
        marks: whole.marks.iter().map(|mark| mark.start.clamp(from, to) - from..mark.end.clamp(from, to) - from).filter(|mark| !mark.is_empty()).collect(),
    };
    let body = (end + TITLE_END.len_utf8()).min(whole.text.len());
    (Some(part(0, end)), part(body, whole.text.len()))
}

/// A person's words as an FTS5 query: each word a quoted term (so `-`, `:`
/// and quotes in it are text, not syntax), all of them required, the last
/// one a prefix so a word being typed already matches.
pub fn fts_query(query: &str) -> String {
    let words: Vec<String> = query.split_whitespace().map(|word| word.replace('"', "\"\"")).collect();
    let last = words.len().saturating_sub(1);
    words
        .iter()
        .enumerate()
        .map(|(i, word)| if i == last { format!("\"{word}\"*") } else { format!("\"{word}\"") })
        .collect::<Vec<_>>()
        .join(" ")
}

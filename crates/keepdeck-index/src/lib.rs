//! The session-search index ([F8] global browser): a DISPOSABLE projection
//! of the agents' own stores into SQLite + FTS5, so search-as-you-type over
//! thousands of sessions never touches a plugin.
//!
//! Disposable is the design's load-bearing property: truth stays in the
//! agent stores (and KeepDeck's journal); this file only holds derived
//! data. A schema change bumps [`SCHEMA_VERSION`] and the index is deleted
//! and rebuilt by the next scan. Sharing a store is a key change within
//! the same schema. Preserve previously indexed text even when offline.

mod merge;
pub use merge::StoreMerge;

use rusqlite::{params, Connection, OpenFlags};
use std::path::Path;

/// Bump on ANY schema change — the opener wipes and recreates. Also the
/// lever for content-derivation fixes (e.g. title heuristics): stamped rows
/// never refresh while their file is unchanged, a rebuild re-derives all.
pub const SCHEMA_VERSION: i64 = 6;

/// One indexed session (an upsert row). `content` is the extracted
/// searchable text (user+assistant turns), plugin-provided.
#[derive(Debug, Clone)]
pub struct IndexRow {
    pub agent: String,
    pub session_id: String,
    /// Opaque per-plugin ref (usually the transcript path) — the diff key.
    pub reference: String,
    pub cwd: String,
    pub title: Option<String>,
    /// The transcript file, when the plugin knows one — carried explicitly
    /// so consumers never have to guess it from the ref's shape.
    pub transcript_path: Option<String>,
    pub mtime: i64,
    pub size: i64,
    pub content: String,
}

/// A session's new place in its store, carried over without a re-read
/// ([`SessionIndex::carry`]).
#[derive(Debug, Clone)]
pub struct CarriedRef {
    pub agent: String,
    pub session_id: String,
    pub reference: String,
    pub transcript_path: Option<String>,
    pub mtime: i64,
    pub size: i64,
}

/// A stored ref + change stamp — what incremental scans diff against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedRef {
    pub reference: String,
    pub mtime: i64,
    pub size: i64,
}

/// One search hit, newest-first within equal rank.
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub agent: String,
    pub session_id: String,
    pub reference: String,
    pub cwd: String,
    pub title: Option<String>,
    pub transcript_path: Option<String>,
    pub mtime: i64,
    /// The piece of the text around the match, when content matched, each
    /// match between [`HIT_OPEN`] and [`HIT_CLOSE`].
    pub snippet: Option<String>,
}

/// What stands before and after a match in a piece of a session's text: two
/// characters no text a person reads has, so the text's own brackets are
/// never taken for them. The page's `snippetParts` reads them back.
pub const HIT_OPEN: char = '\u{2}';
pub const HIT_CLOSE: char = '\u{3}';

/// A session whose text names something, asked about by its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub agent: String,
    pub session_id: String,
    /// Where it is read, its title and when it last moved, as a lookup of
    /// its key answers.
    pub reference: String,
    pub title: Option<String>,
    pub mtime: i64,
    /// The text around the match, marked as [`SearchHit::snippet`] is.
    pub piece: String,
}

/// How much agent work one directory holds: its sessions, and the newest
/// of them — a project list's raw material, before any folder is known to
/// be part of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderActivity {
    pub cwd: String,
    pub sessions: i64,
    /// The newest session's last activity — the store's stamp, as `mtime`.
    pub last_mtime: i64,
}

/// Directory-based membership, carried IN the query itself: the sessions
/// browser's top block asks for the project's folders (`Only`), the
/// bottom block asks for everything but them (`Except`). Exact paths both
/// ways — the project-directory rule lives in the webview's domain; to
/// this crate a folder is an opaque cwd string.
#[derive(Debug, Clone)]
pub enum FolderScope {
    Only(Vec<String>),
    Except(Vec<String>),
}

impl FolderScope {
    fn dirs(&self) -> &[String] {
        match self {
            FolderScope::Only(dirs) | FolderScope::Except(dirs) => dirs,
        }
    }

    fn is_except(&self) -> bool {
        matches!(self, FolderScope::Except(_))
    }
}

/// Bind values with their numbers issued AT ADD TIME. Positional
/// arithmetic — "this clause numbers itself three past the agent" —
/// cannot survive, because no call site computes a number at all:
/// adding a value RETURNS the placeholder it owns, and the SQL text
/// is assembled from those returns. The values vector is in
/// allocation order by construction, which is exactly the order
/// `params_from_iter` binds them to `?1..?N`.
struct Params {
    values: Vec<rusqlite::types::Value>,
    next: usize,
}

impl Params {
    fn new() -> Self {
        Params {
            values: Vec::new(),
            next: 1,
        }
    }

    /// Bind one value; the placeholder it owns comes back.
    fn add(&mut self, v: rusqlite::types::Value) -> String {
        let place = format!("?{}", self.next);
        self.next += 1;
        self.values.push(v);
        place
    }
}

/// The filter binds, allocated ONCE and rendered per arm: one
/// placeholder for the agent, one per folder, SHARED by both arms of
/// the core — "allocate once, render twice", the property the old
/// pre-core SQL had by reusing one number across its arms. A second
/// allocation per arm would be semantically identical and silently
/// twice the binds; the plan makes the sharing structural, and the
/// crate's direct witness test pins it. `render` re-qualifies the
/// columns per arm (`prefix` empty for the title arm, `s.` for the
/// FTS arm) — the PLACES never change between renders, only the
/// column names around them.
struct FilterPlan {
    agent_place: Option<String>,
    folder_places: Vec<String>,
    /// `Some("IN" | "NOT IN")` when a folder clause exists; the
    /// operator moves with Only/Except, the ALLOCATION does not.
    folder_op: Option<&'static str>,
    /// `Only` with NO folders matches nothing — unreachable from a
    /// real project (its own folder is always in the set), and
    /// `1=0` keeps that honest if a caller ever sends it. `Except`
    /// with no folders excludes nothing: no clause, no values.
    only_empty: bool,
}

impl FilterPlan {
    fn allocate(
        params: &mut Params,
        agent: Option<&str>,
        folders: Option<&FolderScope>,
    ) -> Self {
        let agent_place =
            agent.map(|a| params.add(rusqlite::types::Value::Text(a.to_string())));
        let mut folder_places = Vec::new();
        let mut folder_op = None;
        let mut only_empty = false;
        if let Some(scope) = folders {
            let dirs = scope.dirs();
            if dirs.is_empty() {
                only_empty = !scope.is_except();
            } else {
                folder_places = dirs
                    .iter()
                    .map(|d| params.add(rusqlite::types::Value::Text(d.clone())))
                    .collect();
                folder_op = Some(if scope.is_except() {
                    "NOT IN"
                } else {
                    "IN"
                });
            }
        }
        FilterPlan {
            agent_place,
            folder_places,
            folder_op,
            only_empty,
        }
    }

    /// The clauses for one arm, columns qualified by `prefix`.
    fn render(&self, prefix: &str) -> String {
        let mut out = String::new();
        if let Some(place) = &self.agent_place {
            out.push_str(&format!(" AND {prefix}agent = {place}"));
        }
        if let Some(op) = self.folder_op {
            out.push_str(&format!(
                " AND {prefix}cwd {op} ({})",
                self.folder_places.join(", ")
            ));
        } else if self.only_empty {
            out.push_str(" AND 1=0");
        }
        out
    }
}

pub struct SessionIndex {
    conn: Connection,
}

/// `text` as one phrase of the MATCH grammar: its words, side by side.
/// Quoted, whatever is in it is text and never query syntax.
fn phrase(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// The GLOB of a lower-cased text, a space at each end, that has `token` as
/// it is written and as a whole word: a MATCH splits both at the hyphen, and
/// so takes "Task 1" for `task-1`.
fn as_written(token: &str) -> String {
    let edge = "[^a-z0-9_-]";
    let literal: String = token
        .to_ascii_lowercase()
        .chars()
        .map(|c| if matches!(c, '*' | '?' | '[') { format!("[{c}]") } else { c.to_string() })
        .collect();
    format!("*{edge}{literal}{edge}*")
}

/// One answer to a targeted (agent, session_id) lookup — the journal row's
/// join key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupKind {
    /// The exact row: its read handle (the plugin's opaque ref), title,
    /// the store's last-activity stamp, and the transcript file the
    /// plugin declared — what a fork copies when the journal never
    /// learned it.
    Hit {
        reference: String,
        title: Option<String>,
        mtime: i64,
        transcript_path: Option<String>,
    },
    /// The id exists under DIFFERENT agent(s) than asked — the signature
    /// of a journal record whose agent attribution is wrong.
    Foreign { agents: Vec<String> },
    /// No row under any agent carries the id.
    Absent,
}

/// A keyed lookup answer: the question it answers rides WITH the answer,
/// so belonging never depends on order or count. The key is the ASKED
/// one — in the `Foreign` branch deliberately NOT the agent that was
/// found (that is the branch's whole point).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyedAnswer {
    pub agent: String,
    pub session_id: String,
    pub kind: LookupKind,
}

impl SessionIndex {
    /// Open (or create) the index at `path`. A version mismatch or an
    /// unreadable file wipes and recreates — disposable by contract.
    pub fn open(path: &Path) -> Result<Self, String> {
        match Self::try_open(path) {
            Ok(index) => Ok(index),
            Err(_) => {
                let _ = std::fs::remove_file(path);
                Self::try_open(path)
            }
        }
    }

    fn try_open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if version != SCHEMA_VERSION {
            conn.execute_batch(
                "DROP TABLE IF EXISTS sessions; DROP TABLE IF EXISTS fts;",
            )
            .map_err(|e| e.to_string())?;
            conn.execute_batch(&format!(
                "CREATE TABLE sessions (
                    agent TEXT NOT NULL,
                    session_id TEXT NOT NULL,
                    ref TEXT NOT NULL,
                    cwd TEXT NOT NULL,
                    title TEXT,
                    transcript_path TEXT,
                    mtime INTEGER NOT NULL,
                    size INTEGER NOT NULL,
                    PRIMARY KEY (agent, session_id)
                );
                CREATE INDEX sessions_by_ref ON sessions(agent, ref);
                CREATE INDEX sessions_by_sid ON sessions(session_id);
                CREATE VIRTUAL TABLE fts USING fts5(
                    content, agent UNINDEXED, session_id UNINDEXED
                );
                PRAGMA user_version = {SCHEMA_VERSION};"
            ))
            .map_err(|e| e.to_string())?;
        }
        Ok(Self { conn })
    }

    /// Every stored ref of `agent` — the incremental scan's diff base.
    pub fn refs(&self, agent: &str) -> Result<Vec<IndexedRef>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT ref, mtime, size FROM sessions WHERE agent = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![agent], |r| {
                Ok(IndexedRef { reference: r.get(0)?, mtime: r.get(1)?, size: r.get(2)? })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    /// Every directory sessions ran in, newest first, with how many ran
    /// there. A full pass over `sessions`: no index on `cwd` — the schema is
    /// the index's version, and one screen's list is not worth a rebuild.
    pub fn folder_activity(&self) -> Result<Vec<FolderActivity>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT cwd, COUNT(*), MAX(mtime) FROM sessions
                 GROUP BY cwd ORDER BY MAX(mtime) DESC, cwd",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(FolderActivity { cwd: r.get(0)?, sessions: r.get(1)?, last_mtime: r.get(2)? })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    /// Insert-or-replace sessions with their searchable content.
    pub fn upsert(&mut self, rows: &[IndexRow]) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        Self::write_rows(&tx, rows).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn write_rows(tx: &Connection, rows: &[IndexRow]) -> rusqlite::Result<()> {
        for row in rows {
            tx.execute(
                "DELETE FROM fts WHERE agent = ?1 AND session_id = ?2",
                params![row.agent, row.session_id],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO sessions
                 (agent, session_id, ref, cwd, title, transcript_path, mtime, size)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    row.agent,
                    row.session_id,
                    row.reference,
                    row.cwd,
                    row.title,
                    row.transcript_path,
                    row.mtime,
                    row.size
                ],
            )?;
            tx.execute(
                "INSERT INTO fts (content, agent, session_id) VALUES (?1, ?2, ?3)",
                params![row.content, row.agent, row.session_id],
            )?;
        }
        Ok(())
    }

    /// Move indexed sessions to a new ref without reading them again: the
    /// same session, now stored where the plugin cannot read it (codex
    /// compresses old rollouts, task-417). Only where it is and its stamp
    /// change; its cwd, title and searchable text stay what was read before.
    /// Answers, per row, whether the session was indexed: a miss changes
    /// nothing, and the caller decides what an unread newcomer gets.
    pub fn carry(&mut self, rows: &[CarriedRef]) -> Result<Vec<bool>, String> {
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        let mut indexed = Vec::with_capacity(rows.len());
        for row in rows {
            let moved = tx
                .execute(
                    "UPDATE sessions SET ref = ?3, transcript_path = ?4, mtime = ?5, size = ?6
                     WHERE agent = ?1 AND session_id = ?2",
                    params![
                        row.agent,
                        row.session_id,
                        row.reference,
                        row.transcript_path,
                        row.mtime,
                        row.size
                    ],
                )
                .map_err(|e| e.to_string())?;
            indexed.push(moved > 0);
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(indexed)
    }

    /// Drop sessions of `agent` whose ref is NOT in `live` — gone from the
    /// store (deleted/GC'd by the CLI). Returns the (agent, session_id)
    /// keys it dropped: the caller's caches hold per-key answers that a
    /// disappearance INVALIDATES, and this is the only place that knows
    /// which keys those are.
    pub fn prune(
        &mut self,
        agent: &str,
        live: &[String],
    ) -> Result<Vec<(String, String)>, String> {
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        let stored: Vec<(String, String)> = {
            let mut stmt = tx
                .prepare("SELECT session_id, ref FROM sessions WHERE agent = ?1")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![agent], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
        };
        let live: std::collections::HashSet<&str> =
            live.iter().map(String::as_str).collect();
        let mut dropped: Vec<(String, String)> = Vec::new();
        for (session_id, reference) in stored {
            if live.contains(reference.as_str()) {
                continue;
            }
            tx.execute(
                "DELETE FROM sessions WHERE agent = ?1 AND session_id = ?2",
                params![agent, session_id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM fts WHERE agent = ?1 AND session_id = ?2",
                params![agent, session_id],
            )
            .map_err(|e| e.to_string())?;
            // The dropped KEY, for the callers' per-key caches: an
            // (agent, id) answer that says "hit" is stale from this
            // moment, and only this place learned it.
            dropped.push((agent.to_string(), session_id));
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(dropped)
    }

    /// How many sessions match — the "shown X of N" denominator. Same
    /// matching as [`search`] (agent filter, folder scope, FTS ∪
    /// title-LIKE), no paging: the counter and the page come from ONE
    /// membership core, or the count would describe a different set.
    pub fn search_total(
        &self,
        query: &str,
        agent: Option<&str>,
        folders: Option<&FolderScope>,
    ) -> Result<i64, String> {
        let q = query.trim();
        let mut params = Params::new();
        let sql = if q.is_empty() {
            // The empty query's membership is "every session" — a
            // different matching, shared by both wrappers as ONE
            // branch: no arms, no dedup, nothing to union.
            Self::empty_count_sql(&mut params, agent, folders)
        } else {
            Self::count_over_core_sql(&mut params, q, agent, folders)
        };
        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        stmt.query_row(rusqlite::params_from_iter(params.values), |r| r.get(0))
            .map_err(|e| e.to_string())
    }

    fn match_terms(q: &str) -> (String, String) {
        let fts_query = q
            .split_whitespace()
            .map(|term| format!("{}*", phrase(term)))
            .collect::<Vec<_>>()
            .join(" ");
        let like = format!("%{}%", q.replace('%', "\\%").replace('_', "\\_"));
        (fts_query, like)
    }

    /// The ONE membership core: which sessions a non-empty query
    /// admits — content-FTS ∪ title-LIKE — deduped to a single row
    /// per session, with the arm that found it (MAX keeps the content
    /// arm when both did). The counter wraps THIS in COUNT(*); the
    /// page joins sessions onto it and orders. The arm flag is a
    /// LITERAL constant inside each arm — never "snippet IS NOT
    /// NULL", which would make SQLite compute the snippet just to
    /// test it, and the price this shape exists to remove would
    /// quietly return. The dedup lives here, once: raw UNION ALL
    /// below, GROUP BY at this level.
    fn membership_core_sql(
        params: &mut Params,
        q: &str,
        agent: Option<&str>,
        folders: Option<&FolderScope>,
    ) -> String {
        let (fts_query, like) = Self::match_terms(q);
        // The user types fragments, not query syntax; quoting kills
        // injection into the MATCH grammar.
        let fts_place = params.add(rusqlite::types::Value::Text(fts_query));
        let like_place = params.add(rusqlite::types::Value::Text(like));
        // One plan, both arms: the filters are allocated ONCE and
        // rendered with each arm's column prefixes — a content hit in
        // a foreign folder is as foreign as a title one, and the two
        // arms share the very same placeholders.
        let plan = FilterPlan::allocate(params, agent, folders);
        format!(
            "SELECT agent, session_id, MAX(matched_content) AS matched_content FROM (
                SELECT s.agent AS agent, s.session_id AS session_id, 1 AS matched_content
                FROM fts JOIN sessions s
                  ON s.agent = fts.agent AND s.session_id = fts.session_id
                WHERE fts MATCH {fts_place}{fts}
                UNION ALL
                SELECT agent, session_id, 0 AS matched_content FROM sessions
                WHERE title LIKE {like_place} ESCAPE '\\'{like}
             ) GROUP BY agent, session_id",
            fts = plan.render("s."),
            like = plan.render(""),
        )
    }

    /// The empty query's counter: membership is "every session under
    /// the filters" — a different matching, shared by both wrappers
    /// as ONE branch. Not residual duplication.
    fn empty_count_sql(
        params: &mut Params,
        agent: Option<&str>,
        folders: Option<&FolderScope>,
    ) -> String {
        let plan = FilterPlan::allocate(params, agent, folders);
        format!(
            "SELECT COUNT(*) FROM sessions WHERE 1=1{}",
            plan.render("")
        )
    }

    /// The empty query's page, over the same membership as its
    /// counter. Limit/offset bind FIRST so the statement's shape
    /// matches the core page's (page windows after the filters).
    ///
    /// Recency is the whole order here and rightly so — with no query
    /// there is nothing to be relevant TO. The primary key closes the
    /// ties for the same reason it does on the core page: a paged read
    /// over an open order can show one session twice and another never.
    fn empty_page_sql(
        params: &mut Params,
        limit: usize,
        offset: usize,
        agent: Option<&str>,
        folders: Option<&FolderScope>,
    ) -> String {
        let limit_place = params.add(rusqlite::types::Value::Integer(limit as i64));
        let offset_place = params.add(rusqlite::types::Value::Integer(offset as i64));
        let plan = FilterPlan::allocate(params, agent, folders);
        format!(
            "SELECT agent, session_id, ref, cwd, title, transcript_path, mtime
             FROM sessions WHERE 1=1{}
             ORDER BY mtime DESC, agent, session_id
             LIMIT {limit_place} OFFSET {offset_place}",
            plan.render("")
        )
    }

    /// The counter over the core: the whole of the count's own SQL —
    /// one COUNT around the ONE membership. This is the core's hand,
    /// not the wrapper's: search_total's body assembles no SQL text
    /// of its own.
    fn count_over_core_sql(
        params: &mut Params,
        q: &str,
        agent: Option<&str>,
        folders: Option<&FolderScope>,
    ) -> String {
        format!(
            "SELECT COUNT(*) FROM ({})",
            Self::membership_core_sql(params, q, agent, folders)
        )
    }

    /// The page over the core: the session columns joined onto the
    /// membership keys, ordered, cut — and deliberately SNIPPET-LESS:
    /// the snippet arrives by the top-up, after this cut, so the
    /// never-paged counter never pays for it.
    ///
    /// ORDER IS RELEVANCE, THEN RECENCY. Recency alone was the whole of
    /// it, and on a real index that buries the obvious answer: searching a
    /// session's exact title returned it 102nd of 138, because the words
    /// of that title also occur in the TEXT of a hundred newer sessions
    /// and nothing distinguished the two kinds of hit.
    ///
    /// Three tiers, no rows added or dropped — membership is the core's
    /// and does not move, so the counter still describes this same set:
    /// the title IS the query, then the title CONTAINS it, then recency
    /// as before. The last is what people fall back to when nothing is
    /// more relevant than anything else.
    ///
    /// The equality tier is case-SENSITIVE where the containment tier is
    /// not (SQLite folds ASCII for LIKE and nothing else) — an asymmetry
    /// worth naming rather than hiding behind LOWER(), which would fold
    /// the Latin half of a Cyrillic title and pretend that was a rule.
    ///
    /// The final key is the primary key, not decoration: LIMIT/OFFSET
    /// over an order that leaves ties open may answer two identical
    /// queries differently, which a paged reader turns into one session
    /// shown twice and another never shown at all.
    fn page_over_core_sql(
        params: &mut Params,
        q: &str,
        limit: usize,
        offset: usize,
        agent: Option<&str>,
        folders: Option<&FolderScope>,
    ) -> String {
        let core = Self::membership_core_sql(params, q, agent, folders);
        let (_, like) = Self::match_terms(q);
        let exact_place = params.add(rusqlite::types::Value::Text(q.to_string()));
        let like_place = params.add(rusqlite::types::Value::Text(like));
        let limit_place = params.add(rusqlite::types::Value::Integer(limit as i64));
        let offset_place = params.add(rusqlite::types::Value::Integer(offset as i64));
        format!(
            "SELECT s.agent, s.session_id, s.ref, s.cwd, s.title,
                    s.transcript_path, s.mtime, k.matched_content
             FROM ({core}) k
             JOIN sessions s
               ON s.agent = k.agent AND s.session_id = k.session_id
             ORDER BY (s.title = {exact_place}) DESC,
                      (s.title LIKE {like_place} ESCAPE '\\') DESC,
                      s.mtime DESC, s.agent, s.session_id
             LIMIT {limit_place} OFFSET {offset_place}"
        )
    }

    /// The piece of each session of `keys` around what `fts_query`
    /// matches in it; a session it matches nothing in has none. A
    /// batched FTS MATCH over the keys alone — for a page's snippets,
    /// AFTER the cutoff, over its content-found keys. It carries no
    /// agent or folder conditions — the keys are the filter — and the
    /// MATCH is load-bearing: a piece may only be computed for a row
    /// the content actually matched, which is also what makes a
    /// title-found row's NULL honest.
    ///
    /// CHUNKED at the ENGINE'S OWN variable limit, read at runtime:
    /// each key binds two values beside the MATCH's one, and SQLite
    /// caps statement parameters (32766 on the bundled build). The
    /// old pre-core page never bound per-key — consolidation
    /// introduced the dependency on page width, and this is its
    /// bound. The chunk size is the engine's constraint, not a
    /// budget: no number here exists for tests.
    ///
    /// `also` is a GLOB the matched text must hold too (`as_written`).
    fn pieces(
        &self,
        fts_query: &str,
        keys: &[(String, String)],
        also: Option<&str>,
    ) -> Result<Vec<(String, String, String)>, String> {
        let var_limit =
            self.conn
                .limit(rusqlite::limits::Limit::SQLITE_LIMIT_VARIABLE_NUMBER)
                .ok()
                .and_then(|limit| usize::try_from(limit).ok())
                .unwrap_or(0);
        // Two binds per key plus the MATCH's and the GLOB's; a limit below
        // that degrades to one key per ask rather than dividing by zero.
        let chunk = var_limit.saturating_sub(2) / 2;
        let chunk = chunk.max(1);
        let mut out = Vec::new();
        for group in keys.chunks(chunk) {
            let mut params = Params::new();
            let match_place = params.add(rusqlite::types::Value::Text(fts_query.to_string()));
            let also = also.map_or_else(String::new, |glob| {
                let place = params.add(rusqlite::types::Value::Text(glob.to_string()));
                format!("AND (' ' || lower(content) || ' ') GLOB {place}")
            });
            let pairs: Vec<String> = group
                .iter()
                .map(|(agent, session_id)| {
                    let a = params.add(rusqlite::types::Value::Text(agent.clone()));
                    let s = params.add(rusqlite::types::Value::Text(session_id.clone()));
                    format!("({a}, {s})")
                })
                .collect();
            let sql = format!(
                "SELECT agent, session_id, snippet(fts, 0, '{HIT_OPEN}', '{HIT_CLOSE}', '…', 12) FROM fts
                 WHERE fts MATCH {match_place}
                   AND (agent, session_id) IN (VALUES {}) {also}",
                pairs.join(", ")
            );
            let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(params.values), |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .map_err(|e| e.to_string())?;
            out.extend(rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Search titles + content, one page at a time. An empty query lists
    /// everything newest-first (the browser's initial view); `offset` pages
    /// through the FULL match set (no cap — paging replaced the old
    /// truncation); `agent` narrows to one CLI's sessions (the spawn-dialog
    /// picker); `folders` carries directory membership INTO the query (the
    /// top block's `Only`, the bottom's `Except`) so pages arrive already
    /// sorted by block and nothing is fetched to be thrown away. Content
    /// matches carry a snippet — fetched for the PAGE's content-found rows
    /// only, after the cutoff; the counter never enters the top-up.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        offset: usize,
        agent: Option<&str>,
        folders: Option<&FolderScope>,
    ) -> Result<Vec<SearchHit>, String> {
        let q = query.trim();
        let mut params = Params::new();
        let (sql, core_query) = if q.is_empty() {
            (
                Self::empty_page_sql(&mut params, limit, offset, agent, folders),
                None,
            )
        } else {
            (
                Self::page_over_core_sql(&mut params, q, limit, offset, agent, folders),
                Some(q),
            )
        };
        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        // The core page carries the arm flag as its 8th column; the
        // empty-membership page has none (every row is title-arm by
        // definition — no snippet, no top-up).
        let flagged = stmt.column_count() == 8;
        let mut rows: Vec<(SearchHit, i64)> = stmt
            .query_map(rusqlite::params_from_iter(params.values), |r| {
                Ok((
                    SearchHit {
                        agent: r.get(0)?,
                        session_id: r.get(1)?,
                        reference: r.get(2)?,
                        cwd: r.get(3)?,
                        title: r.get(4)?,
                        transcript_path: r.get(5)?,
                        mtime: r.get(6)?,
                        snippet: None,
                    },
                    if flagged { r.get(7)? } else { 0 },
                ))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        if let Some(core_query) = core_query {
            // Only the page's content-found rows enter the top-up — a
            // title-found row's NULL is decided by the arm flag, not
            // by a failed fetch.
            let keys: Vec<(String, String)> = rows
                .iter()
                .filter(|(_, matched_content)| *matched_content == 1)
                .map(|(hit, _)| (hit.agent.clone(), hit.session_id.clone()))
                .collect();
            if !keys.is_empty() {
                let snippets = self.pieces(&Self::match_terms(core_query).0, &keys, None)?;
                let by_key: std::collections::HashMap<(String, String), String> =
                    snippets.into_iter().map(|(a, s, snip)| ((a, s), snip)).collect();
                for (hit, _) in rows.iter_mut() {
                    if let Some(snip) = by_key.get(&(hit.agent.clone(), hit.session_id.clone())) {
                        hit.snippet = Some(snip.clone());
                    }
                }
            }
        }
        Ok(rows.into_iter().map(|(hit, _)| hit).collect())
    }

    /// Which of the sessions `keys` name `token` in their text, each with
    /// the piece around it. The token is a whole one, as a task's key is:
    /// as it is written, in any case, and no part of a longer one, so
    /// `task-1` is found in none of `task-12`, `subtask-1` and "Task 1".
    /// In no order: the asker has one of its own.
    pub fn mentions(&self, token: &str, keys: &[(String, String)]) -> Result<Vec<Mention>, String> {
        // An empty phrase is no MATCH query at all, and names nothing.
        if token.trim().is_empty() {
            return Ok(Vec::new());
        }
        let mut found: std::collections::HashMap<(String, String), String> =
            self.pieces(&phrase(token), keys, Some(&as_written(token)))?.into_iter().map(|(agent, id, piece)| ((agent, id), piece)).collect();
        let named: Vec<(String, String)> = found.keys().cloned().collect();
        Ok(self
            .lookup(&named)?
            .into_iter()
            .filter_map(|KeyedAnswer { agent, session_id, kind }| {
                let LookupKind::Hit { reference, title, mtime, .. } = kind else { return None };
                let key = (agent, session_id);
                let piece = found.remove(&key)?;
                Some(Mention { agent: key.0, session_id: key.1, reference, title, mtime, piece })
            })
            .collect())
    }

    /// Answer each (agent, session_id) key EXACTLY — the journal join's
    /// targeted ask. One query restricted to the requested ids (never an
    /// enumeration of the table); an id found under other agents is the
    /// `Foreign` kind, the recorded-ownership-is-wrong signature. Every
    /// answer CARRIES ITS OWN KEY — belonging never depends on order or
    /// count, and duplicates are rejected by contract (one question, one
    /// truth; a by-key consumer must never face two).
    ///
    /// LOAD-BEARING FORM: the seek is by `session_id` ALONE (over the
    /// `sessions_by_sid` secondary index), never by the primary
    /// (agent, session_id) pair — a corrupted record's agent is exactly
    /// the field that is WRONG, so a primary-pair seek would never see
    /// the true holder and `Foreign` could never fire. That rewrite
    /// looks like an optimization and fails QUIETLY in the hit paths;
    /// the Foreign assertions in this crate's tests are what makes it
    /// loud. The index is not an accelerator for this query — it is
    /// what keeps the only correct query form off a full table scan.
    pub fn lookup(&self, keys: &[(String, String)]) -> Result<Vec<KeyedAnswer>, String> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        // One key, one question: duplicates would be two answers for one
        // by-key consumer fold. The error names the caller, not the data.
        {
            use std::collections::HashSet;
            let mut seen = HashSet::with_capacity(keys.len());
            for (agent, session_id) in keys {
                if !seen.insert((agent.as_str(), session_id.as_str())) {
                    return Err(format!("duplicate lookup key: ({agent}, {session_id})"));
                }
            }
        }
        // One IN over the DISTINCT ids — a key set spans agents (one
        // project's journal holds several CLIs' rows), so the pair
        // can't be sought in a single statement. See the doc comment:
        // seeking by session_id alone is the Foreign branch's
        // correctness condition, not a batching convenience.
        let mut ids: Vec<&str> = Vec::with_capacity(keys.len());
        for (_, session_id) in keys {
            if !ids.contains(&session_id.as_str()) {
                ids.push(session_id);
            }
        }
        let placeholders = ids
            .iter()
            .enumerate()
            .map(|(i, _)| format!("?{}", i + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT agent, session_id, ref, title, mtime, transcript_path FROM sessions
             WHERE session_id IN ({placeholders})"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(ids.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        // Both views of the answer: the exact (agent, id) row, already the
        // hit it answers, and which agents hold an id at all.
        use std::collections::HashMap;
        let mut exact: HashMap<(&str, &str), LookupKind> = HashMap::new();
        let mut holders: HashMap<&str, Vec<&str>> = HashMap::new();
        for (agent, session_id, reference, title, mtime, transcript_path) in &rows {
            exact.insert(
                (agent.as_str(), session_id.as_str()),
                LookupKind::Hit {
                    reference: reference.clone(),
                    title: title.clone(),
                    mtime: *mtime,
                    transcript_path: transcript_path.clone(),
                },
            );
            holders.entry(session_id.as_str()).or_default().push(agent.as_str());
        }
        Ok(keys
            .iter()
            .map(|(agent, session_id)| {
                // Taken, not copied: the keys were refused above if any
                // repeated, so no later key asks for this hit again.
                let kind = match exact.remove(&(agent.as_str(), session_id.as_str())) {
                    Some(hit) => hit,
                    None => match holders.get(session_id.as_str()) {
                        // The requester's own agent, if present, was matched by
                        // the exact arm above; whatever remains is foreign.
                        Some(agents) => LookupKind::Foreign {
                            agents: agents.iter().map(|a| a.to_string()).collect(),
                        },
                        None => LookupKind::Absent,
                    },
                };
                // The key rides WITH its answer — the asked pair, not the
                // found one (Foreign's whole point).
                KeyedAnswer {
                    agent: agent.clone(),
                    session_id: session_id.clone(),
                    kind,
                }
            })
            .collect())
    }
}

/// How much of an answer one query may pass through.
///
/// The last read primitive the host handed plugin code without a limit: the
/// result was materialized whole, serialized whole, and parsed whole on the
/// other side, so a query that selected too much put four copies of it in
/// memory at once — two in this process, two in the webview.
///
/// Counted in EFFECTIVE bytes, not the payload alone. A query answering
/// three hundred thousand rows of one short cell each carries a third of a
/// megabyte and would pass any payload budget, while costing tens of
/// megabytes of objects on the other side. The per-row and per-cell
/// additions are what make one number bound the real cost instead of the
/// visible one.
const READ_BUDGET_BYTES: usize = 8 * 1024 * 1024;
const ROW_OVERHEAD_BYTES: usize = 64;
const CELL_OVERHEAD_BYTES: usize = 32;

/// What one read produced, and whether it is all of it.
///
/// Deliberately serde-free, like every type in these crates: the wire shape
/// belongs to the Tauri layer that owns the wire. The cost is one small
/// mapping there; the alternative is a serialization dependency in a crate
/// whose job is SQLite.
pub struct SqlRead {
    pub rows: Vec<Vec<Option<String>>>,
    /// The budget cut the answer short — the caller has fewer rows than the
    /// query would have produced, and owes its own reader that news.
    pub short: bool,
    /// Effective bytes the answer was CHARGED — the same measure the budget
    /// spends, which is not the same as the length of what crosses the wire.
    /// A blob is charged its real size and carried as a six-byte
    /// placeholder: charging the placeholder would let a gigabyte through a
    /// ceiling meant to stop it.
    pub payload_bytes: usize,
}

/// A read-only, containment-checked query against an AGENT's own SQLite
/// store (the `sqliteReadonly` capability's backend). Parameters are
/// positional strings; the single statement must be a SELECT.
///
/// Stops at [`READ_BUDGET_BYTES`] rather than materializing whatever the
/// query asks for. The stop is STREAMING — rusqlite hands rows out one at a
/// time, and dropping the iterator closes the statement — so an oversized
/// answer is never assembled, merely never finished.
///
/// Nor is an oversized ROW. Each row is weighed through `get_ref`, which
/// borrows SQLite's memory instead of copying it, so a text or blob cell
/// larger than the whole budget is measured and refused without ever being
/// allocated on this side. Weighing after materializing would have let a
/// single gigabyte cell through the ceiling on its way to being counted.
/// (SQLite still holds the value in its own C memory for the length of the
/// row; that allocation is not ours to make or to keep.)
///
/// A row that would CROSS the budget is left out rather than half-included,
/// so `rows` always holds whole rows. If the very first one crosses it, the
/// answer is empty and short, which says exactly what happened: this query
/// cannot be read at all, and the cure is to select narrower columns.
///
/// An error mid-iteration fails the WHOLE call. Partial rows with an error
/// beside them would be a third state for every caller to handle, and the
/// only honest thing to do with a store that broke under the read is to
/// refuse.
pub fn query_readonly(
    db_path: &Path,
    sql: &str,
    params_in: &[String],
) -> Result<SqlRead, String> {
    if !sql.trim_start().to_ascii_lowercase().starts_with("select") {
        return Err("only a single SELECT is allowed".into());
    }
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())?;
    conn.busy_timeout(std::time::Duration::from_millis(1500))
        .map_err(|e| e.to_string())?;
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let cols = stmt.column_count();
    let mut rows = stmt
        .query(rusqlite::params_from_iter(params_in.iter()))
        .map_err(|e| e.to_string())?;

    let mut out: Vec<Vec<Option<String>>> = Vec::new();
    let mut payload_bytes = 0usize;
    let mut short = false;
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        // FIRST PASS: what this row COSTS, without allocating any of it.
        // `get_ref` borrows SQLite's own memory — text and blob hand over
        // their length with no copy — and the borrow is valid until the
        // next step, which is to say exactly as long as this row.
        let mut weight = ROW_OVERHEAD_BYTES;
        for i in 0..cols {
            let cell = row.get_ref(i).map_err(|e| e.to_string())?;
            weight += CELL_OVERHEAD_BYTES
                + match cell {
                    rusqlite::types::ValueRef::Null => 0,
                    // Formatted to be measured, and formatted again below to
                    // be kept. Scalars are bounded and tiny; an estimate here
                    // (i64's worst case is 20 bytes, f64's is over 300 —
                    // Rust's Display never uses an exponent) would refuse
                    // queries that fit, and would make `payload_bytes` a
                    // guess rather than a measurement.
                    rusqlite::types::ValueRef::Integer(n) => n.to_string().len(),
                    rusqlite::types::ValueRef::Real(f) => f.to_string().len(),
                    // The two that can be gigabytes — and the only reason
                    // this pass exists. A blob is weighed by what it IS,
                    // not by the `<blob>` placeholder it is carried as:
                    // charging six bytes for it would leave the hole this
                    // pass was written to close. So an oversized blob is
                    // refused rather than swapped for a placeholder — the
                    // same treatment oversized text already gets.
                    rusqlite::types::ValueRef::Text(b)
                    | rusqlite::types::ValueRef::Blob(b) => b.len(),
                };
        }
        if payload_bytes + weight > READ_BUDGET_BYTES {
            short = true;
            break;
        }

        // SECOND PASS: now that the row is known to fit, materialize it —
        // from `get_ref` again rather than `get`, and for a reason beyond
        // symmetry. `get::<Option<Value>>` PANICS on text that is not
        // valid UTF-8: the unwind starts inside rusqlite's own conversion
        // and travels out through this function, past the `Result` that
        // exists to carry exactly this news, and on into whatever called
        // the Tauri command. Reading the bytes ourselves turns that into
        // the refusal it should always have been.
        let mut cells = Vec::with_capacity(cols);
        for i in 0..cols {
            let cell = row.get_ref(i).map_err(|e| e.to_string())?;
            cells.push(match cell {
                rusqlite::types::ValueRef::Null => None,
                rusqlite::types::ValueRef::Integer(n) => Some(n.to_string()),
                rusqlite::types::ValueRef::Real(f) => Some(f.to_string()),
                rusqlite::types::ValueRef::Text(b) => Some(
                    String::from_utf8(b.to_vec())
                        .map_err(|e| format!("column {i} is not valid UTF-8: {e}"))?,
                ),
                // Carried as a placeholder — it was WEIGHED as itself.
                rusqlite::types::ValueRef::Blob(_) => Some(String::from("<blob>")),
            });
        }
        payload_bytes += weight;
        out.push(cells);
    }
    Ok(SqlRead {
        rows: out,
        short,
        payload_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(agent: &str, id: &str, mtime: i64, content: &str) -> IndexRow {
        IndexRow {
            agent: agent.into(),
            session_id: id.into(),
            reference: format!("/store/{id}"),
            cwd: "/repo".into(),
            title: Some(format!("title {id}")),
            transcript_path: Some(format!("/store/{id}")),
            mtime,
            size: 10,
            content: content.into(),
        }
    }

    #[test]
    fn merge_preserves_the_union_and_backs_up_both_versions_before_rekeying() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("i.sqlite");
        let mut index = SessionIndex::open(&file).unwrap();
        index.upsert(&[
            row("base", "a", 1, "same"),
            row("second", "a", 1, "same"),
            row("base", "b", 2, "left"),
            row("second", "c", 3, "right"),
            row("base", "d", 4, "old"),
            row("second", "d", 4, "stale"),
            row("other", "a", 5, "same"),
        ]).unwrap();
        assert_eq!(index.merge_store("base", "second", &[]).unwrap(),
                   StoreMerge::Conflicts(vec!["d".into()]));
        assert_eq!(index.search_total("", None, None).unwrap(), 7);
        let StoreMerge::Merged(copy) = index.merge_store(
            "base", "second", &[row("base", "d", 4, "fresh")],
        ).unwrap() else { panic!("expected backup") };
        drop(index);
        let mut index = SessionIndex::open(&file).unwrap();
        assert_eq!(index.merge_store("base", "second", &[]).unwrap(), StoreMerge::Unchanged);
        assert!(index.refs("second").unwrap().is_empty());
        assert_eq!(index.search_total("", None, None).unwrap(), 5);
        assert_eq!(index.search_total("same", None, None).unwrap(), 2);
        for term in ["same", "left", "right", "fresh"] {
            assert_eq!(index.search_total(term, Some("base"), None).unwrap(), 1);
            assert!(index.search(term, 1, 1, Some("base"), None).unwrap().is_empty());
        }
        let backup = SessionIndex::open(&copy).unwrap();
        assert_eq!(backup.search_total("", None, None).unwrap(), 7);
        assert_eq!(backup.search_total("old", Some("base"), None).unwrap(), 1);
        assert_eq!(backup.search_total("stale", Some("second"), None).unwrap(), 1);
    }

    #[test]
    fn failed_merge_rolls_back_both_tables() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index.upsert(&[row("second", "a", 1, "recover")]).unwrap();
        index.conn.execute_batch("CREATE TEMP TRIGGER fail BEFORE UPDATE ON sessions
            BEGIN SELECT RAISE(ABORT,'interrupted'); END").unwrap();
        assert!(index.merge_store("base", "second", &[]).unwrap_err().contains("interrupted"));
        assert_eq!(index.search_total("recover", Some("second"), None).unwrap(), 1);
        index.conn.execute_batch("DROP TRIGGER fail").unwrap();
        assert!(matches!(index.merge_store("base", "second", &[]).unwrap(), StoreMerge::Merged(_)));
        assert_eq!(index.search_total("recover", Some("base"), None).unwrap(), 1);
    }

    #[test]
    fn carry_moves_a_session_to_its_new_ref_and_keeps_what_was_read() {
        // codex compressed the rollout (task-417): same session, new file,
        // nothing readable in it — what the index read before must stay.
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index.upsert(&[row("codex", "s1", 5, "remembered words")]).unwrap();
        let carried = |id: &str, mtime: i64, size: i64| CarriedRef {
            agent: "codex".into(),
            session_id: id.into(),
            reference: format!("/store/{id}.zst"),
            transcript_path: Some(format!("/store/{id}.zst")),
            mtime,
            size,
        };
        let indexed = index.carry(&[carried("s1", 5, 3), carried("never", 1, 1)]).unwrap();
        // A session the index never held is a miss, and gains no row here.
        assert_eq!(indexed, vec![true, false]);
        assert_eq!(
            index.refs("codex").unwrap(),
            vec![IndexedRef { reference: "/store/s1.zst".into(), mtime: 5, size: 3 }]
        );
        let hits = index.search("remembered", 10, 0, None, None).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title.as_deref(), Some("title s1"));
        assert_eq!(hits[0].cwd, "/repo");
        assert_eq!(hits[0].reference, "/store/s1.zst");
        assert_eq!(hits[0].transcript_path.as_deref(), Some("/store/s1.zst"));
    }

    #[test]
    fn folder_activity_counts_each_directory_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let at = |agent: &str, id: &str, cwd: &str, mtime: i64| {
            let mut r = row(agent, id, mtime, "x");
            r.cwd = cwd.into();
            r
        };
        index
            .upsert(&[
                at("claude", "a", "/old", 5),
                at("codex", "b", "/new", 30),
                at("claude", "c", "/new", 10),
                at("kimi", "d", "/mid", 20),
            ])
            .unwrap();
        let folders = index.folder_activity().unwrap();
        assert_eq!(
            folders,
            vec![
                FolderActivity { cwd: "/new".into(), sessions: 2, last_mtime: 30 },
                FolderActivity { cwd: "/mid".into(), sessions: 1, last_mtime: 20 },
                FolderActivity { cwd: "/old".into(), sessions: 1, last_mtime: 5 },
            ]
        );
        let empty = SessionIndex::open(&dir.path().join("e.sqlite")).unwrap();
        assert!(empty.folder_activity().unwrap().is_empty());
    }

    #[test]
    fn double_matching_sessions_do_not_underfill_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        // Every session matches the query in BOTH title and content.
        let rows: Vec<IndexRow> = (0..6)
            .map(|i| {
                let mut r = row("claude", &format!("s{i}"), i, "shared token here");
                r.title = Some("shared token".into());
                r
            })
            .collect();
        index.upsert(&rows).unwrap();
        let hits = index.search("shared", 5, 0, None, None).unwrap();
        assert_eq!(hits.len(), 5); // not ~limit/2
    }

    #[test]
    fn offset_pages_walk_the_full_match_set_without_gaps_or_repeats() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let rows: Vec<IndexRow> = (0..7)
            .map(|i| {
                // Double-matching rows: the dedup must happen BEFORE paging,
                // or page boundaries would drop/duplicate sessions.
                let mut r = row("claude", &format!("s{i}"), i, "paged token");
                r.title = Some("paged".into());
                r
            })
            .collect();
        index.upsert(&rows).unwrap();

        let walk = |query: &str| {
            let mut seen = Vec::new();
            let mut offset = 0;
            loop {
                let page = index.search(query, 3, offset, None, None).unwrap();
                if page.is_empty() {
                    break;
                }
                offset += page.len();
                seen.extend(page.into_iter().map(|h| h.session_id));
            }
            seen
        };
        let newest_first: Vec<String> = (0..7).rev().map(|i| format!("s{i}")).collect();
        assert_eq!(walk("paged"), newest_first);
        assert_eq!(walk(""), newest_first);
    }

    #[test]
    fn lookup_answers_each_key_exactly_in_input_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index
            .upsert(&[
                row("claude", "a", 1, "x"),
                row("kimi", "kimi-9", 2, "y"),
                row("codex", "c", 3, "z"),
            ])
            .unwrap();

        // A mixed batch across agents: a hit, the misattributed id (the
        // journal said claude; the index holds it under kimi), an unknown
        // id. Each answer names ITS OWN asked key; duplicates are the
        // caller's contract violation, not served.
        let answers = index
            .lookup(&[
                ("claude".into(), "a".into()),
                ("claude".into(), "kimi-9".into()),
                ("claude".into(), "nope".into()),
            ])
            .unwrap();
        let keyed = |agent: &str, id: &str, kind: LookupKind| KeyedAnswer {
            agent: agent.into(),
            session_id: id.into(),
            kind,
        };
        assert_eq!(
            answers,
            vec![
                keyed(
                    "claude",
                    "a",
                    LookupKind::Hit {
                        reference: "/store/a".into(),
                        title: Some("title a".into()),
                        mtime: 1,
                        transcript_path: Some("/store/a".into()),
                    },
                ),
                keyed(
                    "claude",
                    "kimi-9",
                    LookupKind::Foreign {
                        agents: vec!["kimi".into()],
                    },
                ),
                keyed("claude", "nope", LookupKind::Absent),
            ],
        );
        // The foreign arm must not fire for a key whose OWN agent holds the
        // row: same id, right agent — a plain hit, not a self-accusation.
        assert_eq!(
            index.lookup(&[("kimi".into(), "kimi-9".into())]).unwrap(),
            vec![keyed(
                "kimi",
                "kimi-9",
                LookupKind::Hit {
                    reference: "/store/kimi-9".into(),
                    title: Some("title kimi-9".into()),
                    mtime: 2,
                    transcript_path: Some("/store/kimi-9".into()),
                },
            )],
        );
        // Same id under TWO agents: the other one is named, both orders.
        index
            .upsert(&[row("opencode", "kimi-9", 4, "w")])
            .unwrap();
        assert_eq!(
            index.lookup(&[("claude".into(), "kimi-9".into())]).unwrap(),
            vec![keyed(
                "claude",
                "kimi-9",
                LookupKind::Foreign {
                    agents: vec!["kimi".into(), "opencode".into()],
                },
            )],
        );
        assert_eq!(
            index.lookup(&[("kimi".into(), "kimi-9".into())]).unwrap(),
            vec![keyed(
                "kimi",
                "kimi-9",
                LookupKind::Hit {
                    reference: "/store/kimi-9".into(),
                    title: Some("title kimi-9".into()),
                    mtime: 2,
                    transcript_path: Some("/store/kimi-9".into()),
                },
            )],
        );
    }

    #[test]
    fn lookup_of_no_keys_asks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        assert_eq!(index.lookup(&[]).unwrap(), Vec::<KeyedAnswer>::new());
    }

    #[test]
    fn lookup_leaves_sessions_the_ask_never_named_alone() {
        // The ask is keyed, not an enumeration: rows whose ids were not in
        // the batch contribute nothing to the answer, whatever their agent.
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index
            .upsert(&[row("claude", "a", 1, "x"), row("codex", "b", 2, "y")])
            .unwrap();
        let answers = index.lookup(&[("claude".into(), "a".into())]).unwrap();
        assert_eq!(answers.len(), 1);
        assert_eq!(
            answers[0],
            KeyedAnswer {
                agent: "claude".into(),
                session_id: "a".into(),
                kind: LookupKind::Hit {
                    reference: "/store/a".into(),
                    title: Some("title a".into()),
                    mtime: 1,
                    transcript_path: Some("/store/a".into()),
                },
            },
        );
    }

    #[test]
    fn folder_scope_splits_the_store_both_ways_on_both_query_paths() {
        // Membership rides IN the query: Only picks the project's exact
        // folders, Except is its complement — on the empty-query path AND
        // the FTS/title path alike, and the totals agree with the pages.
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let mut in_project = row("claude", "a", 3, "the auth bug lives here");
        in_project.cwd = "/wt/kd-x-1".into();
        let mut other_project = row("claude", "b", 2, "the auth bug lives here");
        other_project.cwd = "/wt/kd-x-2".into();
        let mut global = row("codex", "c", 1, "unrelated work");
        global.cwd = "/elsewhere".into();
        index.upsert(&[in_project, other_project, global]).unwrap();

        let scope = FolderScope::Only(vec!["/wt/kd-x-1".into(), "/gone".into()]);
        let top = index.search("", 10, 0, None, Some(&scope)).unwrap();
        assert_eq!(
            top.iter().map(|h| h.session_id.as_str()).collect::<Vec<_>>(),
            ["a"],
        );
        // The content path honors the same scope — a content hit in a
        // foreign folder is as foreign as a title one.
        let top_hit = index.search("auth", 10, 0, None, Some(&scope)).unwrap();
        assert_eq!(
            top_hit.iter().map(|h| h.session_id.as_str()).collect::<Vec<_>>(),
            ["a"],
        );
        assert_eq!(index.search_total("", None, Some(&scope)).unwrap(), 1);
        assert_eq!(index.search_total("auth", None, Some(&scope)).unwrap(), 1);

        let bottom = FolderScope::Except(vec!["/wt/kd-x-1".into(), "/gone".into()]);
        let rest = index.search("", 10, 0, None, Some(&bottom)).unwrap();
        assert_eq!(
            rest.iter().map(|h| h.session_id.as_str()).collect::<Vec<_>>(),
            ["b", "c"],
        );
        let rest_hit = index.search("auth", 10, 0, None, Some(&bottom)).unwrap();
        assert_eq!(
            rest_hit.iter().map(|h| h.session_id.as_str()).collect::<Vec<_>>(),
            ["b"],
        );
        assert_eq!(index.search_total("auth", None, Some(&bottom)).unwrap(), 1);
    }

    #[test]
    fn folder_scope_membership_is_exact_and_edges_are_honest() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let mut r = row("claude", "s1", 1, "x");
        r.cwd = "/wt/kd-KeepDeck-12".into();
        index.upsert(&[r]).unwrap();

        // Exact paths, not stems: the sibling does not match.
        let stem = FolderScope::Only(vec!["/wt/kd-KeepDeck-1".into()]);
        assert_eq!(index.search("", 10, 0, None, Some(&stem)).unwrap().len(), 0);

        // Except with NO folders excludes nothing — the global block's
        // degenerate case. Only with NO folders matches nothing (a real
        // project always carries its own folder; kept honest anyway).
        let no_except = FolderScope::Except(vec![]);
        assert_eq!(index.search_total("", None, Some(&no_except)).unwrap(), 1);
        let no_only = FolderScope::Only(vec![]);
        assert_eq!(index.search_total("", None, Some(&no_only)).unwrap(), 0);
    }

    #[test]
    fn folder_scope_composes_with_the_agent_filter() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let mut mine = row("claude", "a", 2, "token");
        mine.cwd = "/mine".into();
        let mut foreign_agent = row("kimi", "b", 1, "token");
        foreign_agent.cwd = "/mine".into();
        index.upsert(&[mine, foreign_agent]).unwrap();

        let scope = FolderScope::Only(vec!["/mine".into()]);
        let hits = index
            .search("token", 10, 0, Some("claude"), Some(&scope))
            .unwrap();
        assert_eq!(
            hits.iter().map(|h| h.session_id.as_str()).collect::<Vec<_>>(),
            ["a"],
        );
        assert_eq!(
            index.search_total("token", Some("claude"), Some(&scope)).unwrap(),
            1,
        );
    }

    #[test]
    fn lookup_hit_carries_the_declared_transcript_path_not_the_ref() {
        // The ref is the plugin's opaque read handle; the transcript path
        // is a separate declaration — a fork copies the file it names, so
        // the answer must not pass one off as the other, nor invent one.
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let mut declared = row("kimi", "k", 1, "x");
        declared.reference = "kimi-handle:k".into();
        declared.transcript_path = Some("/store/k/wire.jsonl".into());
        let mut undeclared = row("opencode", "o", 2, "y");
        undeclared.transcript_path = None;
        index.upsert(&[declared, undeclared]).unwrap();
        let answers = index
            .lookup(&[("kimi".into(), "k".into()), ("opencode".into(), "o".into())])
            .unwrap();
        let paths: Vec<_> = answers
            .iter()
            .map(|a| match &a.kind {
                LookupKind::Hit { reference, transcript_path, .. } => {
                    (reference.as_str(), transcript_path.as_deref())
                }
                other => panic!("expected a hit, got {other:?}"),
            })
            .collect();
        assert_eq!(
            paths,
            vec![
                ("kimi-handle:k", Some("/store/k/wire.jsonl")),
                ("/store/o", None),
            ],
        );
    }

    #[test]
    fn lookup_answers_carry_their_own_keys_in_any_order() {
        // INVARIANT: an answer belongs to its question by KEY, never by
        // position. A batch asked in one order and (conceptually) served
        // in another must never cross wires — and the ANSWER type itself
        // must make crossing impossible by carrying the key it answers.
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let mut known = row("claude", "k1", 3, "x");
        known.cwd = "/a".into();
        let mut other = row("codex", "k2", 2, "y");
        other.cwd = "/b".into();
        index.upsert(&[known, other]).unwrap();

        let answers = index
            .lookup(&[
                ("claude".into(), "k1".into()),
                ("codex".into(), "k2".into()),
            ])
            .unwrap();
        // Every variant names the key it answers — hit, foreign, absent
        // alike; absence by key, not by position.
        assert_eq!(answers[0].agent, "claude");
        assert_eq!(answers[0].session_id, "k1");
        assert_eq!(answers[1].agent, "codex");
        assert_eq!(answers[1].session_id, "k2");
        // The foreign branch answers by the ASKED agent, not the found
        // one — the wrong-attribution signature.
        let foreign = index
            .lookup(&[("claude".into(), "k2".into())])
            .unwrap();
        assert_eq!(foreign[0].agent, "claude");
        assert_eq!(foreign[0].session_id, "k2");
    }

    #[test]
    fn lookup_rejects_duplicate_keys() {
        // The contract forbids asking one key twice: with keyed answers,
        // a duplicate would be two truths for one question, and the
        // consumer's by-key fold would silently overwrite. Dedup by the
        // caller is no substitute — the error names the caller.
        let dir = tempfile::tempdir().unwrap();
        let index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let result = index.lookup(&[
            ("claude".into(), "a".into()),
            ("claude".into(), "a".into()),
        ]);
        assert!(result.is_err());
    }

    #[test]
    fn agent_filter_narrows_search_and_total() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index
            .upsert(&[
                row("claude", "a", 3, "shared themes"),
                row("codex", "b", 2, "shared themes"),
                row("claude", "c", 1, "unrelated"),
            ])
            .unwrap();

        let all = index.search("", 10, 0, Some("claude"), None).unwrap();
        assert_eq!(
            all.iter().map(|h| h.session_id.as_str()).collect::<Vec<_>>(),
            ["a", "c"],
        );
        let hits = index.search("shared", 10, 0, Some("claude"), None).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session_id, "a");
        // Title-only matches obey the filter too (the LIKE arm).
        let title = index.search("title b", 10, 0, Some("claude"), None).unwrap();
        assert!(title.is_empty());

        assert_eq!(index.search_total("", None, None).unwrap(), 3);
        assert_eq!(index.search_total("", Some("claude"), None).unwrap(), 2);
        assert_eq!(index.search_total("shared", None, None).unwrap(), 2);
        assert_eq!(index.search_total("shared", Some("codex"), None).unwrap(), 1);
    }

    #[test]
    fn total_counts_double_matching_sessions_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let mut r = row("claude", "s1", 1, "shared token");
        r.title = Some("shared".into());
        index.upsert(&[r]).unwrap();
        assert_eq!(index.search_total("shared", None, None).unwrap(), 1);
    }

    /// The sessions `token` is found in, in the order of their keys.
    fn mentioning(index: &SessionIndex, token: &str, keys: &[(String, String)]) -> Vec<Mention> {
        let mut found = index.mentions(token, keys).unwrap();
        found.sort_by(|a, b| (&a.agent, &a.session_id).cmp(&(&b.agent, &b.session_id)));
        found
    }

    fn keys(ids: &[&str]) -> Vec<(String, String)> {
        ids.iter().map(|id| ("claude".to_string(), id.to_string())).collect()
    }

    #[test]
    fn a_token_is_found_whole_wherever_it_stands_in_the_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index
            .upsert(&[
                row("claude", "plain", 1, "start task-1230 now"),
                row("claude", "ends", 2, "it was all about task-1230."),
                row("claude", "bracketed", 3, "the fix [task-1230] is in"),
                row("claude", "longer", 4, "task-12301 is another"),
                row("claude", "inside", 5, "the subtask-1230 is no task"),
                row("claude", "apart", 6, "task 7 took 1230 ms"),
            ])
            .unwrap();
        let asked = keys(&["plain", "ends", "bracketed", "longer", "inside", "apart"]);
        let found = mentioning(&index, "task-1230", &asked);
        let named: Vec<&str> = found.iter().map(|one| one.session_id.as_str()).collect();
        assert_eq!(named, ["bracketed", "ends", "plain"]);
        assert_eq!(found[0].piece, "the fix [\u{2}task-1230\u{3}] is in", "the text's own brackets stay its own");
        assert_eq!(
            found[2],
            Mention {
                agent: "claude".into(),
                session_id: "plain".into(),
                reference: "/store/plain".into(),
                title: Some("title plain".into()),
                mtime: 1,
                piece: "start \u{2}task-1230\u{3} now".into(),
            }
        );
    }

    #[test]
    fn a_token_is_found_as_it_is_written_and_not_by_its_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index
            .upsert(&[
                row("claude", "plan", 1, "Task 1: write the plan"),
                row("claude", "plan-and-another", 2, "Task 1: write the plan, by task-12 and task-1_old"),
                row("claude", "both", 3, "Task 1 of the plan is task-1"),
                row("claude", "shouted", 4, "TASK-1"),
                row("claude", "odd", 5, "a*b"),
                row("claude", "not-odd", 6, "a-b"),
            ])
            .unwrap();
        let asked = keys(&["plan", "plan-and-another", "both", "shouted", "odd", "not-odd"]);
        let named = |token| mentioning(&index, token, &asked).into_iter().map(|one| one.session_id).collect::<Vec<_>>();
        assert_eq!(named("task-1"), ["both", "shouted"]);
        assert_eq!(named("a*b"), ["odd"], "what a GLOB reads as its own is text here");
    }

    #[test]
    fn a_token_is_looked_for_in_the_sessions_asked_about_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index.upsert(&[row("claude", "ours", 1, "task-1"), row("claude", "theirs", 2, "task-1"), row("codex", "ours", 3, "task-1")]).unwrap();
        let found = mentioning(&index, "task-1", &keys(&["ours", "never-indexed"]));
        assert_eq!(found.iter().map(|one| (one.agent.as_str(), one.session_id.as_str())).collect::<Vec<_>>(), [("claude", "ours")]);
        assert_eq!(index.mentions("task-1", &[]).unwrap(), []);
        assert_eq!(index.mentions(" ", &keys(&["ours"])).unwrap(), [], "nothing asked, nothing named");
    }

    #[test]
    fn more_sessions_than_one_ask_holds_are_all_looked_in() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let ids: Vec<String> = (0..20).map(|n| format!("s{n:02}")).collect();
        let rows: Vec<IndexRow> = ids.iter().enumerate().map(|(n, id)| row("claude", id, n as i64, if n % 3 == 0 { "about task-1" } else { "about nothing" })).collect();
        index.upsert(&rows).unwrap();
        // Six keys to an ask.
        index.conn.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 14).unwrap();
        let asked = keys(&ids.iter().map(String::as_str).collect::<Vec<_>>());
        let named: Vec<String> = mentioning(&index, "task-1", &asked).into_iter().map(|one| one.session_id).collect();
        assert_eq!(named, ["s00", "s03", "s06", "s09", "s12", "s15", "s18"]);
    }

    #[test]
    fn upsert_search_and_snippet() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("index.sqlite")).unwrap();
        index
            .upsert(&[
                row("claude", "a", 2, "the auth bug lives in the token refresh"),
                row("codex", "b", 1, "renamed the project rail"),
            ])
            .unwrap();

        let all = index.search("", 10, 0, None, None).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].session_id, "a"); // newest first

        let hits = index.search("token refr", 10, 0, None, None).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.as_deref().unwrap().contains("\u{2}token\u{3}"));

        // Title match without a content match still surfaces.
        let title = index.search("title b", 10, 0, None, None).unwrap();
        assert_eq!(title.len(), 1);
        assert_eq!(title[0].session_id, "b");
    }

    #[test]
    fn refs_diff_and_prune() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        index.upsert(&[row("claude", "a", 1, "x"), row("claude", "b", 1, "y")]).unwrap();
        assert_eq!(index.refs("claude").unwrap().len(), 2);
        assert_eq!(index.refs("codex").unwrap().len(), 0);

        let dropped = index.prune("claude", &["/store/a".into()]).unwrap();
        assert_eq!(dropped, vec![("claude".into(), "b".into())]);
        assert_eq!(index.search("", 10, 0, None, None).unwrap().len(), 1);
    }

    #[test]
    fn version_bump_wipes_and_recreates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("i.sqlite");
        {
            let mut index = SessionIndex::open(&path).unwrap();
            index.upsert(&[row("claude", "a", 1, "x")]).unwrap();
        }
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA user_version = 999;").unwrap();
        }
        let index = SessionIndex::open(&path).unwrap();
        assert_eq!(index.search("", 10, 0, None, None).unwrap().len(), 0); // rebuilt empty
    }

    #[test]
    fn readonly_query_rejects_non_select_and_reads_rows() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("store.db");
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE session (id TEXT, title TEXT);
                 INSERT INTO session VALUES ('s1', 'hello');",
            )
            .unwrap();
        }
        let read = query_readonly(&db, "SELECT id, title FROM session", &[]).unwrap();
        assert_eq!(read.rows, vec![vec![Some("s1".into()), Some("hello".into())]]);
        assert!(!read.short);
        assert!(query_readonly(&db, "DELETE FROM session", &[]).is_err());
    }

    /// An answer larger than the budget comes back cut, and SAYS it was cut.
    ///
    /// The silence is the part that matters. A cap that quietly returns
    /// fewer rows trades a crash for a wrong answer — the caller believes it
    /// read the whole table. This is the one behaviour that makes the budget
    /// worth having rather than merely present.
    #[test]
    fn readonly_query_stops_at_the_budget_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("big.db");
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch("CREATE TABLE wide_rows (payload TEXT);")
                .unwrap();
            let chunk = "x".repeat(512 * 1024);
            for _ in 0..24 {
                conn.execute("INSERT INTO wide_rows VALUES (?1)", [&chunk])
                    .unwrap();
            }
        }
        let read = query_readonly(&db, "SELECT payload FROM wide_rows", &[]).unwrap();

        assert!(read.short, "twelve megabytes must not fit an eight megabyte budget");
        assert!(read.rows.len() < 24);
        assert!(read.payload_bytes <= READ_BUDGET_BYTES);
        // Whole rows only — a row that would cross the line is left out, not
        // half-delivered.
        assert!(read.rows.iter().all(|row| row.len() == 1));
    }

    /// A single cell no budget can hold answers with nothing, and says the
    /// budget is why.
    ///
    /// Empty-and-short is the honest report of "this query cannot be read at
    /// all": the caller learns the cure is a narrower select, not a retry.
    #[test]
    fn readonly_query_refuses_a_row_bigger_than_the_whole_budget() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("huge.db");
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch("CREATE TABLE one (payload TEXT);").unwrap();
            conn.execute("INSERT INTO one VALUES (?1)", [&"y".repeat(9 * 1024 * 1024)])
                .unwrap();
        }
        let read = query_readonly(&db, "SELECT payload FROM one", &[]).unwrap();

        assert!(read.rows.is_empty());
        assert!(read.short);
        assert_eq!(read.payload_bytes, 0);
    }

    /// The session a query NAMES comes first, however old it is.
    ///
    /// Taken from the real failure: searching an opencode session by its
    /// exact title returned it 102nd of 138. The words of a title are
    /// ordinary words, so they also occur in the TEXT of newer sessions,
    /// and an order that knew only recency put every one of those first.
    /// The user reasonably reported it as "search does not return an
    /// unconditional title match".
    #[test]
    fn search_puts_the_named_session_first_however_old_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        let titled = |id: &str, mtime: i64, title: &str, content: &str| IndexRow {
            agent: "a".into(),
            session_id: id.into(),
            reference: format!("/store/{id}"),
            cwd: "/repo".into(),
            title: Some(title.into()),
            transcript_path: None,
            mtime,
            size: 10,
            content: content.into(),
        };
        index
            .upsert(&[
                // The answer: named exactly, and the oldest thing here.
                titled("named", 1, "hook and mail instructions", "unrelated body"),
                // Newer, and merely mentions those words in passing.
                titled("chatter-1", 50, "something else", "a hook and some mail instructions"),
                titled("chatter-2", 90, "another thing", "mail and instructions about a hook"),
                // Newer still, and matches the title only PARTLY — it
                // outranks the chatter but never the exact name.
                titled("partial", 99, "hook and mail instructions, continued", "nothing"),
            ])
            .unwrap();

        let hits = index
            .search("hook and mail instructions", 10, 0, None, None)
            .unwrap();
        let order: Vec<&str> = hits.iter().map(|h| h.session_id.as_str()).collect();
        assert_eq!(order, ["named", "partial", "chatter-2", "chatter-1"]);

        // Membership did not move — only the order did. The counter has to
        // keep describing the same set, or the page and its total diverge.
        assert_eq!(
            index
                .search_total("hook and mail instructions", None, None)
                .unwrap(),
            4
        );
    }

    /// Text that is not valid UTF-8 is REFUSED, not thrown.
    ///
    /// It used to panic: rusqlite's own conversion unwinds, and the unwind
    /// travelled straight out of this function — past the `Result` that
    /// exists to carry exactly this news — and into the Tauri command that
    /// called it. A store one bad byte away from taking the process with it
    /// is a worse answer than any error string.
    #[test]
    fn readonly_query_refuses_text_that_is_not_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("bad.db");
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch("CREATE TABLE t (a TEXT);").unwrap();
            conn.execute("INSERT INTO t VALUES (CAST(x'fffe' AS TEXT))", [])
                .unwrap();
        }
        let outcome =
            std::panic::catch_unwind(|| query_readonly(&db, "SELECT a FROM t", &[]));

        let refusal = outcome.expect("must not unwind out of the call");
        assert!(refusal.err().is_some_and(|e| e.contains("not valid UTF-8")));
    }

    /// Many tiny rows cost more than their bytes, and the budget counts what
    /// they cost.
    ///
    /// Three hundred thousand one-character rows carry a third of a megabyte
    /// and would sail under any payload budget, while becoming three hundred
    /// thousand objects on the other side of the bridge. Counting only the
    /// visible bytes would leave exactly this shape unbounded.
    #[test]
    fn readonly_query_counts_what_a_row_costs_not_only_what_it_carries() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("many.db");
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE tiny (c TEXT);
                 WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 200000)
                 INSERT INTO tiny SELECT 'x' FROM seq;",
            )
            .unwrap();
        }
        let read = query_readonly(&db, "SELECT c FROM tiny", &[]).unwrap();

        // Under 200 KB of actual text, and still stopped.
        assert!(read.short);
        let carried: usize = read
            .rows
            .iter()
            .flatten()
            .flatten()
            .map(String::len)
            .sum();
        assert!(carried < READ_BUDGET_BYTES / 8);
    }

    // ── Characterization table: TODAY's membership and identity, pinned
    // BEFORE any core extraction. Honest name — these tests state what
    // the current SQL does, not what a spec would want. Each row names
    // its EXACT keys and total from THREE sources: the page, the
    // counter, and a count derived from the FIXTURE'S OWN CONSTRUCTION
    // (which rows carry the term where, in which folder, under which
    // agent) — a broken core makes the first two lie together, so the
    // third must not come from the database at all. All mtimes in a
    // fixture are DISTINCT: with equal dates the expected order is
    // undefined and the row would pass or fail by luck.
    mod characterization {
        use super::*;

        fn ids(hits: &[SearchHit]) -> Vec<&str> {
            hits.iter().map(|h| h.session_id.as_str()).collect()
        }

        #[test]
        fn t1_empty_query_no_agent_no_folders() {
            let dir = tempfile::tempdir().unwrap();
            let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
            let rows = vec![
                row("claude", "a", 40, "quiet"),
                row("kimi", "b", 30, "quiet"),
                row("codex", "e", 20, "quiet"),
                row("claude", "d", 10, "quiet"),
            ];
            index.upsert(&rows).unwrap();
            // By construction: an empty query matches EVERY row — the
            // direct count is the fixture's own length.
            assert_eq!(rows.len(), 4);
            let expected = ["a", "b", "e", "d"]; // newest first
            assert_eq!(ids(&index.search("", 10, 0, None, None).unwrap()), expected);
            assert_eq!(
                index.search_total("", None, None).unwrap(),
                expected.len() as i64
            );
        }

        #[test]
        fn t2_search_query_no_agent_no_folders() {
            let dir = tempfile::tempdir().unwrap();
            let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
            let mut title_only = row("claude", "pc", 30, "silent work");
            title_only.title = Some("token report".into());
            let rows = vec![
                row("claude", "pa", 50, "token early"),
                row("kimi", "pb", 40, "token two"),
                title_only,
                row("codex", "pd", 20, "unrelated"), // neither arm matches
            ];
            index.upsert(&rows).unwrap();
            // By construction: pa and pb carry "token" in CONTENT, pc in
            // TITLE, pd in neither — three keys. `pc` leads DESPITE being
            // the oldest: a title hit outranks a content hit.
            let expected = ["pc", "pa", "pb"];
            assert_eq!(ids(&index.search("token", 10, 0, None, None).unwrap()), expected);
            assert_eq!(
                index.search_total("token", None, None).unwrap(),
                expected.len() as i64
            );
        }

        #[test]
        fn t3_empty_query_with_agent_and_folders() {
            let dir = tempfile::tempdir().unwrap();
            let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
            let mut a = row("claude", "a", 40, "x");
            a.cwd = "/mine".into();
            let mut b = row("kimi", "b", 30, "x");
            b.cwd = "/mine".into();
            let mut c = row("claude", "c", 20, "x");
            c.cwd = "/elsewhere".into();
            let mut d = row("claude", "d", 10, "x");
            d.cwd = "/mine".into();
            index.upsert(&[a, b, c, d]).unwrap();
            let scope = FolderScope::Only(vec!["/mine".into()]);
            // By construction: claude AND /mine is a and d — b fails the
            // agent, c the folder.
            let expected = ["a", "d"];
            assert_eq!(
                ids(&index.search("", 10, 0, Some("claude"), Some(&scope)).unwrap()),
                expected
            );
            assert_eq!(
                index
                    .search_total("", Some("claude"), Some(&scope))
                    .unwrap(),
                expected.len() as i64
            );
        }

        #[test]
        fn t4_title_match_under_folder_scope_snippet_null() {
            let dir = tempfile::tempdir().unwrap();
            let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
            let mut t1 = row("claude", "t1", 40, "morning notes");
            t1.cwd = "/mine".into();
            t1.title = Some("zephyr report".into());
            let mut t2 = row("claude", "t2", 30, "evening notes");
            t2.cwd = "/elsewhere".into();
            t2.title = Some("zephyr elsewhere".into());
            index.upsert(&[t1, t2]).unwrap();
            let scope = FolderScope::Only(vec!["/mine".into()]);
            // Positive partner for "zero content matches": the content
            // arm is ALIVE in this fixture — a word that IS in t1's
            // content finds it WITH a snippet. Without this, "zephyr
            // hit nothing by content" could mean a dead arm. (Unscoped
            // on purpose: the partner proves the FIXTURE's content is
            // indexed and findable; the scoped behavior is asserted by
            // the main line below.)
            let alive = index.search("morning", 10, 0, None, None).unwrap();
            assert_eq!(ids(&alive), ["t1"]);
            assert!(alive[0].snippet.is_some());
            // By construction: "zephyr" is in titles only; /mine holds
            // t1 alone — one key, no snippet (K2: no content match, no
            // snippet; K4 first half).
            let page = index.search("zephyr", 10, 0, None, Some(&scope)).unwrap();
            assert_eq!(ids(&page), ["t1"]);
            assert_eq!(page[0].snippet, None);
            assert_eq!(
                index.search_total("zephyr", None, Some(&scope)).unwrap(),
                1
            );
        }

        #[test]
        fn t5_search_with_agent_and_folders_double_match() {
            let dir = tempfile::tempdir().unwrap();
            let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
            let mut m1 = row("claude", "m1", 50, "token alpha");
            m1.cwd = "/mine".into();
            let mut m2 = row("claude", "m2", 40, "quiet work");
            m2.cwd = "/mine".into();
            m2.title = Some("token beta".into());
            let mut m3 = row("claude", "m3", 30, "token gamma");
            m3.cwd = "/mine".into();
            m3.title = Some("token gamma too".into());
            let mut m4 = row("kimi", "m4", 20, "token delta");
            m4.cwd = "/mine".into();
            let mut m5 = row("claude", "m5", 60, "token eps");
            m5.cwd = "/elsewhere".into();
            index.upsert(&[m1, m2, m3, m4, m5]).unwrap();
            let scope = FolderScope::Only(vec!["/mine".into()]);
            // By construction: claude AND /mine AND (content OR title
            // "token") is m1 (content), m2 (title), m3 (both) — m4
            // fails the agent, m5 the folder. The double-matching m3
            // is ONE key. The title-bearing pair leads the content-only
            // m1 even though m1 is the newest of the three.
            let expected = ["m2", "m3", "m1"];
            let page = index
                .search("token", 10, 0, Some("claude"), Some(&scope))
                .unwrap();
            assert_eq!(ids(&page), expected);
            let total = index
                .search_total("token", Some("claude"), Some(&scope))
                .unwrap();
            assert_eq!(total, expected.len() as i64);
            // The counter and the page describe the SAME set: same
            // count, and K2 holds per key — content-found m1 carries a
            // snippet, title-found m2 does not, double-found m3 does.
            // Asserted BY KEY, not by position: this property is about
            // which arm found a row, and nothing about the order.
            assert_eq!(page.len() as i64, total);
            let snippet = |id: &str| {
                page.iter().find(|h| h.session_id == id).unwrap().snippet.clone()
            };
            assert!(snippet("m1").is_some());
            assert_eq!(snippet("m2"), None);
            assert!(snippet("m3").is_some());
        }

        #[test]
        fn t7_snippet_by_match_kind_double_match_is_one_key() {
            let dir = tempfile::tempdir().unwrap();
            let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
            let mut s_content = row("claude", "s-content", 50, "token early");
            s_content.title = Some("plain day".into());
            let mut s_double = row("claude", "s-double", 40, "token gamma");
            s_double.title = Some("token gamma too".into());
            let mut s_title = row("claude", "s-title", 30, "quiet");
            s_title.title = Some("token beta".into());
            let rows = vec![
                s_content,
                s_double,
                s_title,
                row("codex", "s-noise", 20, "unrelated"),
            ];
            index.upsert(&rows).unwrap();
            // By construction: three keys match "token" — content-only,
            // double, title-only — the union of two arms holds FOUR
            // rows, the answer holds THREE (K4: a double match is one
            // key). The two with "token" in the TITLE lead the one that
            // only says it in passing, newest though that one is.
            let expected = ["s-double", "s-title", "s-content"];
            let page = index.search("token", 10, 0, None, None).unwrap();
            assert_eq!(ids(&page), expected);
            // K2: a snippet exists EXACTLY when the session matched by
            // CONTENT — s-title found by title alone has none — and
            // the snippet is the MATCH's own highlighting, not just
            // any text: the markers are the value. By key, not by
            // position: the property is about the arm, not the order.
            let snippet = |id: &str| {
                page.iter().find(|h| h.session_id == id).unwrap().snippet.clone()
            };
            assert!(snippet("s-content").unwrap().contains("\u{2}token\u{3}"));
            assert!(snippet("s-double").unwrap().contains("\u{2}token\u{3}"));
            assert_eq!(snippet("s-title"), None);
            assert_eq!(
                index.search_total("token", None, None).unwrap(),
                expected.len() as i64
            );
        }
    }

    // ── [B] witness: the SQL builder's direct guard. Consolidating
    // four SQL writings into one core made an error in the builder
    // wrong EVERYWHERE and SILENTLY — before, four writings could
    // drift and the eye would catch it; after, only a direct test of
    // the builder's own output says anything. This is that test. It
    // asserts the plan's STRUCTURE and VALUES, never the whole SQL
    // string (fragile): counts, shared placeholders, operators.
    #[test]
    fn filter_plan_allocates_once_and_renders_per_arm() {
        // Agent + 2 folders, Only: filter values are 1 + N — ONE
        // allocation, not one per arm — and the whole core binds
        // 2 (query terms) + 1 + N.
        let mut params = Params::new();
        let only = FolderScope::Only(vec!["/a".into(), "/b".into()]);
        let sql =
            SessionIndex::membership_core_sql(&mut params, "term", Some("claude"), Some(&only));
        assert_eq!(params.values.len(), 2 + 1 + 2);
        // The very same places render into BOTH arms, each with its
        // own column qualification.
        assert!(sql.contains("s.agent = ?3"));
        assert!(sql.contains(" AND agent = ?3"));
        assert!(sql.contains("s.cwd IN (?4, ?5)"));
        assert!(sql.contains(" AND cwd IN (?4, ?5)"));

        // Only vs Except: the OPERATOR moves, the ALLOCATION does not.
        let mut except_params = Params::new();
        let except = FolderScope::Except(vec!["/a".into(), "/b".into()]);
        let except_sql = SessionIndex::membership_core_sql(
            &mut except_params,
            "term",
            Some("claude"),
            Some(&except),
        );
        assert_eq!(except_params.values.len(), params.values.len());
        assert!(except_sql.contains("cwd NOT IN (?4, ?5)"));
        assert!(!except_sql.contains("cwd IN (?4"));

        // No agent, no folders: only the two query terms.
        let mut bare = Params::new();
        SessionIndex::membership_core_sql(&mut bare, "term", None, None);
        assert_eq!(bare.values.len(), 2);

        // Empty Only matches nothing and adds NO values; empty Except
        // is no clause at all and adds none either.
        let mut empty_only = Params::new();
        let sql = SessionIndex::membership_core_sql(
            &mut empty_only,
            "term",
            None,
            Some(&FolderScope::Only(vec![])),
        );
        assert_eq!(empty_only.values.len(), 2);
        assert!(sql.contains("1=0"));
        let mut empty_except = Params::new();
        let sql = SessionIndex::membership_core_sql(
            &mut empty_except,
            "term",
            None,
            Some(&FolderScope::Except(vec![])),
        );
        assert_eq!(empty_except.values.len(), 2);
        assert!(!sql.contains("1=0"));
        assert!(!sql.contains("cwd"));
    }

    // ── [A1] witness, END TO END through `search`: the five
    // properties ride the production path — the arm-flag filter that
    // decides who enters the top-up, the chunking over the ENGINE'S
    // OWN variable limit, and the stitch that folds the chunks back
    // by COMPOSITE key. A direct helper call would bypass the filter
    // and the stitch, proving neither.
    //
    // The boundary is forced the honest way: LOWERING the engine's
    // real variable limit on this test's own connection (14 → chunks
    // of 6 keys), never a test-only budget in production code.
    #[test]
    fn search_snippets_survive_chunking_and_stitching_five_properties() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        // Two agents share the SAME session ids, and every row carries
        // an OWNERSHIP token separate from the query term (the
        // snippet's marks wrap the MATCHED term and
        // would tear a marker glued to it): a stitch that degenerated
        // to key-by-session-id would hand one agent the other's
        // snippet text, and the ownership token would name the thief.
        // mtimes: the title row newest, then all claude rows, then
        // all codex — the page order makes the top-up's chunk
        // boundary fall BETWEEN the agent groups, so every session
        // id exists on BOTH sides of it.
        let mut rows = Vec::new();
        for i in 0..6usize {
            for agent in ["claude", "codex"] {
                let mtime = if agent == "claude" { 30 + i } else { 10 + i } as i64;
                rows.push(row(
                    agent,
                    &format!("s{i}"),
                    mtime,
                    &format!("mzk shared ground, own token {agent}own{i} closes"),
                ));
            }
        }
        let mut title_row = row("claude", "s-title", 90, "quiet words only");
        title_row.title = Some("mzk heading found by title alone".into());
        rows.push(title_row);
        index.upsert(&rows).unwrap();

        index
            .conn
            .set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 14)
            .unwrap();

        // Page wide enough to load the whole match set: 12 content
        // rows + 1 title row.
        let hits = index.search("mzk", 50, 0, None, None).unwrap();

        // (1) The EXACT full set: 13 composite keys, no more.
        assert_eq!(hits.len(), 13);
        let by_key: std::collections::HashMap<(String, String), Option<String>> = hits
            .iter()
            .map(|h| ((h.agent.clone(), h.session_id.clone()), h.snippet.clone()))
            .collect();
        // (2) EXACTLY one result per key — no key lost, none doubled.
        assert_eq!(by_key.len(), 13);
        assert!(by_key.contains_key(&("claude".into(), "s-title".into())));
        for i in 0..6usize {
            for agent in ["claude", "codex"] {
                assert!(by_key.contains_key(&(agent.into(), format!("s{i}"))));
            }
        }
        // (3) A snippet belongs to ITS OWN key — both parts of the
        // key ride inside the snippet's own ownership token.
        for i in 0..6usize {
            for agent in ["claude", "codex"] {
                let snip = by_key
                    .get(&(agent.into(), format!("s{i}")))
                    .and_then(|s| s.clone())
                    .unwrap_or_else(|| panic!("no snippet for {agent}/s{i}"));
                assert!(
                    snip.contains(&format!("{agent}own{i}")),
                    "snippet for {agent}/s{i} is not its own: {snip}"
                );
            }
        }
        // (4) The TITLE-found row stays EMPTY in the mixed batch —
        // through the production filter: search itself never sent it
        // to the top-up (its NULL is the arm flag's verdict).
        assert_eq!(by_key.get(&("claude".into(), "s-title".into())), Some(&None));
        // (5) The chunk boundary passed through IDENTICAL session_ids
        // under DIFFERENT agents: the page (after the title row)
        // holds all claude rows, then all codex rows — the 6-key
        // chunk boundary falls exactly between them, and the two
        // sides' id SETS are equal.
        let content_hits: Vec<&SearchHit> =
            hits.iter().filter(|h| h.session_id != "s-title").collect();
        let first_six: Vec<&str> = content_hits[..6].iter().map(|h| h.agent.as_str()).collect();
        let last_six: Vec<&str> = content_hits[6..].iter().map(|h| h.agent.as_str()).collect();
        assert!(first_six.iter().all(|a| *a == "claude"), "{first_six:?}");
        assert!(last_six.iter().all(|a| *a == "codex"), "{last_six:?}");
        let ids = |hs: &[&SearchHit]| {
            let mut v: Vec<String> = hs.iter().map(|h| h.session_id.clone()).collect();
            v.sort();
            v
        };
        assert_eq!(ids(&content_hits[..6]), ids(&content_hits[6..]));
    }

    /// A timing MEASUREMENT on a realistic store, not an assertion —
    /// run explicitly (`cargo test -p keepdeck-index --release -- --
    /// ignored realistic_store_timing --nocapture`) and read the
    /// printed table. The probes are a SERIES over the match count N,
    /// not one point: the price this design exists to avoid grows
    /// with MATCHES, not with store size, so a single-N timing proves
    /// nothing. For each N the counter and the page are timed
    /// SEPARATELY — the sum cannot separate "the counter started
    /// paying for snippets" from "the page doing its work"; the
    /// signal is t_total's slope against t_search's. Each point is
    /// the MINIMUM of 7 repeats (the minimum is the stillest under
    /// neighboring-process noise); each point's N is PROVEN by an
    /// assert before it is timed. Store shape and mtimes are uniform
    /// and distinct (see the builder); the same harness runs on both
    /// sides of any change under test — the numbers answer "did it
    /// get worse", never "is it fast enough".
    #[test]
    #[ignore]
    fn realistic_store_timing() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = SessionIndex::open(&dir.path().join("i.sqlite")).unwrap();
        const SESSIONS: usize = 30_000;
        const WORDS: usize = 60;
        const REPEATS: usize = 7;
        /// The match-count series: disjoint session slices each carry
        /// one marker term, so term "mN" matches exactly N sessions —
        /// slice bounds are CUMULATIVE (1, 11, 111, 1111) so the
        /// slice sizes are 1, 10, 100, 1000. The marker family
        /// carries a trailing guard (…)q so no term is a PREFIX of
        /// another — FTS queries are prefix matches ("mz1q"* would
        /// otherwise also hit mz10q/mz100q/mz1000q).
        const SERIES: [(usize, usize, &str); 4] = [
            (1, 1, "mz1q"),
            (11, 10, "mz10q"),
            (111, 100, "mz100q"),
            (1111, 1000, "mz1000q"),
        ];
        let folder_of = |i: usize| match i % 5 {
            0 => "/wt/alpha",
            1 => "/wt/beta",
            2 => "/wt/gamma",
            3 => "/wt/delta",
            _ => "/elsewhere/global",
        };
        let rows: Vec<IndexRow> = (0..SESSIONS)
            .map(|i| {
                let agent = match i % 3 {
                    0 => "claude",
                    1 => "codex",
                    _ => "kimi",
                };
                let marker = SERIES
                    .iter()
                    .find(|(bound, _, _)| i < *bound)
                    .map(|(_, _, term)| *term);
                let mut content = (0..WORDS)
                    .map(|w| format!("word{i}x{w}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Some(term) = marker {
                    content.push_str(&format!(" {term} marker"));
                }
                IndexRow {
                    agent: agent.into(),
                    session_id: format!("s{i}"),
                    reference: format!("/store/{agent}/s{i}"),
                    cwd: folder_of(i).into(),
                    title: Some(format!("title {i}")),
                    transcript_path: Some(format!("/store/{agent}/s{i}")),
                    // Uniform distinct integer mtimes across the store.
                    mtime: i as i64,
                    size: 1024,
                    content,
                }
            })
            .collect();
        let t0 = std::time::Instant::now();
        for batch in rows.chunks(500) {
            index.upsert(batch).unwrap();
        }
        println!(
            "build: {} sessions in {:?} (uniform distinct mtimes)",
            SESSIONS,
            t0.elapsed()
        );
        println!(
            "store: {SESSIONS} sessions, 3 agents, 5 folders, ~{WORDS} words/content"
        );

        let min_of = |f: &dyn Fn() -> usize| -> (std::time::Duration, usize) {
            let _ = f(); // warm one pass, untimed
            let mut best = std::time::Duration::MAX;
            let mut rows = 0;
            for _ in 0..REPEATS {
                let t = std::time::Instant::now();
                rows = f();
                best = best.min(t.elapsed());
            }
            (best, rows)
        };
        {
            let index = &index;
            for (bound, n, term) in SERIES {
                let _ = bound;
                // The point IS N — proven, not assumed.
                let actual = index.search_total(term, None, None).unwrap() as usize;
                assert_eq!(actual, n, "series point {term} matched {actual}, wanted {n}");
                let (t_total, _) = min_of(&|| index.search_total(term, None, None).unwrap() as usize);
                let (t_search, rows) = min_of(&|| index.search(term, 50, 0, None, None).unwrap().len());
                let ratio = t_search.as_secs_f64() / t_total.as_secs_f64();
                println!(
                    "N={n:>4}: t_total={t_total:?} t_search={t_search:?} (page {rows}) ratio t_search/t_total={ratio:.2}"
                );
            }
            // The WIDTH axis: fixed large N, growing page width and
            // deep offset/scope — does the page's price follow the
            // LOADED width rather than the match-set size? (The
            // match-count series above holds width at 50.)
            println!("width axis (N=1000):");
            let (t_total, _) = min_of(&|| {
                index.search_total("mz1000q", None, None).unwrap() as usize
            });
            for (width, offset) in [(50usize, 0usize), (500, 0), (1000, 0), (50, 900)] {
                let (t_search, rows) = min_of(&|| {
                    index
                        .search("mz1000q", width, offset, None, None)
                        .unwrap()
                        .len()
                });
                println!(
                    "width={width:>4} offset={offset:>4}: t_search={t_search:?} (page {rows}) [t_total={t_total:?}]"
                );
            }
            let scope = FolderScope::Only(vec![
                "/wt/alpha".into(),
                "/wt/beta".into(),
                "/wt/gamma".into(),
                "/wt/delta".into(),
            ]);
            let (t_total_scoped, _) = min_of(&|| {
                index
                    .search_total("mz1000q", Some("claude"), Some(&scope))
                    .unwrap() as usize
            });
            let (t_search_scoped, rows) = min_of(&|| {
                index
                    .search("mz1000q", 50, 0, Some("claude"), Some(&scope))
                    .unwrap()
                    .len()
            });
            println!(
                "width=50 scoped (agent+4 folders): t_total={t_total_scoped:?} t_search={t_search_scoped:?} (page {rows})"
            );
            // [A2] FORCED multi-chunk: the production chunk (16382
            // keys at the default limit) is beyond any honest page
            // width, so the widths above never left the FIRST chunk.
            // This axis lowers the engine's REAL variable limit on
            // the measurement's own connection (102 → chunks of 50
            // keys), keeping N fixed: the same widths now cost 1 / 10
            // / 20 top-up passes — the multi-chunk price under the
            // same production mechanism, then the limit is restored.
            println!("width axis, FORCED multi-chunk (limit 102 → 50-key chunks):");
            let prev_limit = index
                .conn
                .set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 102)
                .unwrap();
            for (width, offset) in [(50usize, 0usize), (500, 0), (1000, 0)] {
                let (t_search, rows) = min_of(&|| {
                    index
                        .search("mz1000q", width, offset, None, None)
                        .unwrap()
                        .len()
                });
                println!(
                    "width={width:>4} offset={offset:>4}: t_search={t_search:?} (page {rows}, {} top-up passes)",
                    rows.div_ceil(50)
                );
            }
            index
                .conn
                .set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_VARIABLE_NUMBER, prev_limit)
                .unwrap();
        }
    }
}

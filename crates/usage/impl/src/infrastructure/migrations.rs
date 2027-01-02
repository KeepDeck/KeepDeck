//! The way from every older schema to schema 6, one step after the other. A
//! new store takes it too: there is one way to every column.

mod projects;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use keepdeck_sqlite::{Error, Result};
use rusqlite::types::Value;
use rusqlite::{params, OptionalExtension, Transaction};
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::ledger::has_table;
use super::legacy_migration;
use crate::domain::bucket::BUCKET_MS;
use crate::domain::model::TokenCounts;

/// The meta key of when the store began to keep running totals (schema 4):
/// calls booked before it were not filed by model, so no total can be set
/// against them.
pub(super) const TOTALS_SINCE: &str = "tallies_since";

/// The meta key of when it began to book per model (schema 2). Rows from
/// before count every session as one sum, under the model its agent showed.
const PER_MODEL_SINCE: &str = "per_model_since";

/// The tables the last builds of schema 4 made beside those of it.
///
/// `account`: a running total's own dates, beside `tally` and under its key.
/// `base_at` is empty where the base is not known; `own_at` is the total's
/// date, where `tally.at` may be that of a later call; `until` is up to when a
/// call dated after it may be in it, empty where the total does not tell. The
/// three amounts keep totals and calls apart, and are empty where they are to
/// be worked out anew.
///
/// `run`: the processes of a session's counts, each known by the total it
/// wrote: how long all of them ran by then, when it ended, up to when a call
/// dated later may be in its total, and when it began. The last two are empty
/// where that is not known.
///
/// `set_aside`: what could not be read or booked, as it came.
///
/// `correction`: a double count the user decided about: the tokens that were
/// taken out of the bucket, or left in it, and the calls they are of.
///
/// `unread_end`: a session whose file was not read since its process ended,
/// with the place its last calls are booked at; `file` is empty where nobody
/// knows it. That nobody read them is so of every session from before this
/// table, so it begins with all that have anything booked.
const TABLES: [(&str, &str); 5] = [
    (
        "account",
        "CREATE TABLE account (
            key BLOB PRIMARY KEY,
            session INTEGER NOT NULL REFERENCES session(id),
            model TEXT NOT NULL,
            began REAL NOT NULL,
            base_at REAL,
            own_at REAL NOT NULL,
            until REAL,
            level TEXT,
            unexplained TEXT,
            before_base TEXT
        ) WITHOUT ROWID;",
    ),
    (
        "run",
        "CREATE TABLE run (
            session INTEGER NOT NULL REFERENCES session(id),
            began REAL NOT NULL,
            running REAL NOT NULL,
            ended REAL NOT NULL,
            until REAL,
            begun REAL,
            PRIMARY KEY (session, began, running)
        ) WITHOUT ROWID;",
    ),
    (
        "set_aside",
        "CREATE TABLE set_aside (
            id INTEGER PRIMARY KEY,
            at REAL NOT NULL,
            reason TEXT NOT NULL,
            raw TEXT NOT NULL
        );",
    ),
    (
        "correction",
        "CREATE TABLE correction (
            id INTEGER PRIMARY KEY,
            session INTEGER NOT NULL REFERENCES session(id),
            model TEXT NOT NULL,
            start REAL NOT NULL,
            tokens TEXT NOT NULL,
            first_at REAL NOT NULL,
            last_at REAL NOT NULL,
            calls INTEGER NOT NULL,
            decision TEXT NOT NULL
        );",
    ),
    (
        "unread_end",
        "CREATE TABLE unread_end (
            session INTEGER PRIMARY KEY REFERENCES session(id),
            place TEXT NOT NULL,
            file TEXT
        );
        INSERT INTO unread_end (session, place)
            SELECT session, place FROM (SELECT session, place, MAX(last_at) FROM bucket GROUP BY session);",
    ),
];

/// Bring a store of schema `from` to schema 6, inside `tx`. `now` is when
/// that happens, for what counts from then on.
pub(super) fn to_current(tx: &Transaction<'_>, from: i64, now: f64) -> Result<()> {
    if from < 1 {
        migrate_to_1(tx)?;
    }
    if from < 2 {
        migrate_to_2(tx, now)?;
    }
    if from < 3 {
        migrate_to_3(tx, now)?;
    }
    if from < 4 {
        migrate_to_4(tx, now)?;
    }
    if from < 5 {
        migrate_to_5(tx)?;
    }
    if from < 6 {
        migrate_to_6(tx)?;
    }
    Ok(())
}

fn set_meta(tx: &Transaction<'_>, key: &str, value: &str) -> Result<()> {
    tx.execute("INSERT INTO meta (key, value) VALUES (?1, ?2)", [key, value])?;
    Ok(())
}

fn decoded<T: DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|error| Error::Other { detail: error.to_string() })
}

fn encoded<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|error| Error::Other { detail: error.to_string() })
}

/// Figures added to one bucket: one booking's, or a whole bucket's carried
/// under another key.
struct BucketPart<'a> {
    session: i64,
    start: f64,
    model: &'a str,
    mode: &'a str,
    tier: u64,
    tokens: &'a TokenCounts,
    count: i64,
    calls: i64,
    first_at: f64,
    last_at: f64,
    place: &'a str,
}

/// Add `part` to the bucket it names: its figures summed into what the
/// bucket holds, its span widened.
fn merge_into_bucket(tx: &Transaction<'_>, part: &BucketPart<'_>) -> Result<()> {
    let key = params![part.session, part.start, part.model, part.mode, part.tier as i64];
    let existing: Option<(String, i64, i64, f64, f64, String)> = tx
        .query_row(
            "SELECT tokens, count, calls, first_at, last_at, place FROM bucket
              WHERE session = ?1 AND start = ?2 AND model = ?3 AND mode = ?4 AND tier = ?5",
            key,
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let (mut tokens, count, calls, first_at, last_at, place) = match existing {
        Some((tokens, count, calls, first_at, last_at, place)) => {
            (decoded::<TokenCounts>(&tokens)?, count, calls, first_at, last_at, place)
        }
        None => (TokenCounts::default(), 0, 0, part.first_at, part.last_at, part.place.to_string()),
    };
    tokens.add(part.tokens);
    // The place stays the latest event's: a bucket is one session, and a
    // session that moved panes is shown where it was last.
    let place = if part.last_at >= last_at { part.place.to_string() } else { place };
    tx.execute(
        "INSERT INTO bucket (session, start, model, mode, tier, tokens, count, calls, first_at, last_at, place)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(session, start, model, mode, tier) DO UPDATE SET
             tokens = excluded.tokens, count = excluded.count, calls = excluded.calls,
             first_at = excluded.first_at, last_at = excluded.last_at, place = excluded.place",
        params![
            part.session,
            part.start,
            part.model,
            part.mode,
            part.tier as i64,
            encoded(&tokens)?,
            count + part.count,
            calls + part.calls,
            first_at.min(part.first_at),
            last_at.max(part.last_at),
            place
        ],
    )?;
    Ok(())
}

fn migrate_to_1(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE session (
             id INTEGER PRIMARY KEY,
             agent TEXT NOT NULL,
             session_id TEXT NOT NULL,
             observation TEXT NOT NULL,
             UNIQUE (agent, session_id)
         );
         CREATE TABLE event (
             event_id TEXT PRIMARY KEY,
             session INTEGER NOT NULL REFERENCES session(id),
             occurred_at REAL NOT NULL,
             captured_at REAL NOT NULL,
             model TEXT,
             place TEXT NOT NULL,
             tokens TEXT NOT NULL,
             cost_usd REAL
         );
         CREATE INDEX event_by_time ON event (occurred_at);
         CREATE INDEX event_by_session ON event (session, occurred_at);
         CREATE TABLE bucket (
             session INTEGER NOT NULL REFERENCES session(id),
             start REAL NOT NULL,
             model TEXT NOT NULL,
             tokens TEXT NOT NULL,
             cost_pico INTEGER NOT NULL,
             cost_events INTEGER NOT NULL,
             count INTEGER NOT NULL,
             calls INTEGER NOT NULL,
             first_at REAL NOT NULL,
             last_at REAL NOT NULL,
             place TEXT NOT NULL,
             PRIMARY KEY (session, start, model)
         );
         PRAGMA user_version = 1;",
    )?;
    Ok(())
}

fn migrate_to_2(tx: &Transaction<'_>, now: f64) -> Result<()> {
    // An event's provider calls. Every event an older build booked was one
    // call: it paired a call's two reported halves into one event, and
    // booked each report as a call.
    tx.execute_batch("ALTER TABLE event ADD COLUMN calls INTEGER NOT NULL DEFAULT 1;")?;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)",
        params![PER_MODEL_SINCE, now.to_string()],
    )?;
    tx.execute_batch("PRAGMA user_version = 2;")?;
    Ok(())
}

/// Schema 3: usage booked per call and priced from a journal.
///
/// - `session` loses the cumulative observation it diffed reports against and
///   gains `first_seen` — for every old session, the moment of this
///   migration. Its usage until now is already in its old buckets, which no
///   call id can be matched against; a first sighting of NOW is what keeps a
///   pane re-reading its transcript after the upgrade from booking that
///   usage a second time as calls.
/// - `call` remembers booked calls, `price` is the journal.
/// - `bucket` and `event` are keyed by model, mode and long-context tier and
///   lose their money. Their old rows are carried over in canonical classes
///   under `<provider>/<model>` keys (see [`legacy_migration`]) — from then on they are
///   priced from the journal like every new row (user decision 2026-11-08,
///   option B). An old row that carried only a price, no tokens, has nothing
///   left to say and is dropped. Old rows know no mode and no tier.
fn migrate_to_3(tx: &Transaction<'_>, now: f64) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE session ADD COLUMN first_seen REAL;
         ALTER TABLE session DROP COLUMN observation;
         CREATE TABLE call (
             key BLOB PRIMARY KEY,
             session INTEGER NOT NULL REFERENCES session(id),
             at REAL NOT NULL,
             tokens TEXT NOT NULL
         ) WITHOUT ROWID;
         CREATE INDEX call_by_time ON call (at);
         CREATE INDEX call_by_session ON call (session, at);
         CREATE TABLE price (
             model TEXT NOT NULL,
             effective_from REAL NOT NULL,
             captured_at REAL NOT NULL,
             source TEXT NOT NULL,
             name TEXT,
             input REAL NOT NULL,
             output REAL NOT NULL,
             cache_read REAL,
             cache_write REAL,
             cache_write_1h REAL,
             modes TEXT NOT NULL,
             tiers TEXT NOT NULL,
             PRIMARY KEY (model, effective_from)
         ) WITHOUT ROWID;
         ALTER TABLE bucket RENAME TO bucket_v2;
         CREATE TABLE bucket (
             session INTEGER NOT NULL REFERENCES session(id),
             start REAL NOT NULL,
             model TEXT NOT NULL,
             mode TEXT NOT NULL,
             tier INTEGER NOT NULL,
             tokens TEXT NOT NULL,
             count INTEGER NOT NULL,
             calls INTEGER NOT NULL,
             first_at REAL NOT NULL,
             last_at REAL NOT NULL,
             place TEXT NOT NULL,
             PRIMARY KEY (session, start, model, mode, tier)
         );
         ALTER TABLE event RENAME TO event_v2;
         DROP INDEX event_by_time;
         DROP INDEX event_by_session;
         CREATE TABLE event (
             event_id TEXT PRIMARY KEY,
             session INTEGER NOT NULL REFERENCES session(id),
             occurred_at REAL NOT NULL,
             captured_at REAL NOT NULL,
             model TEXT NOT NULL,
             mode TEXT NOT NULL,
             tier INTEGER NOT NULL,
             place TEXT NOT NULL,
             tokens TEXT NOT NULL,
             calls INTEGER NOT NULL
         );
         CREATE INDEX event_by_time ON event (occurred_at);
         CREATE INDEX event_by_session ON event (session, occurred_at);",
    )?;
    tx.execute("UPDATE session SET first_seen = ?1", [now])?;

    // Two old spellings of one model in one quarter hour merge.
    for old in old_rows(tx, "bucket_v2")? {
        if let Some((model, tokens)) = old.carried()? {
            let part = BucketPart {
                session: old.session,
                start: (old.occurred_at / BUCKET_MS).floor() * BUCKET_MS,
                model: &model,
                mode: "",
                tier: 0,
                tokens: &tokens,
                count: old.count,
                calls: old.calls,
                first_at: old.occurred_at,
                last_at: old.occurred_at,
                place: &old.place,
            };
            merge_into_bucket(tx, &part)?;
        }
    }
    for old in old_rows(tx, "event_v2")? {
        if let Some((model, tokens)) = old.carried()? {
            tx.execute(
                "INSERT OR IGNORE INTO event (event_id, session, occurred_at, captured_at, model, mode, tier, place, tokens, calls)
                 VALUES (?1, ?2, ?3, ?4, ?5, '', 0, ?6, ?7, ?8)",
                params![old.event_id, old.session, old.occurred_at, old.captured_at, model, old.place, encoded(&tokens)?, old.calls],
            )?;
        }
    }

    tx.execute_batch(
        "DROP TABLE bucket_v2;
         DROP TABLE event_v2;
         PRAGMA user_version = 3;",
    )?;
    Ok(())
}

/// Schema 4: old rows schema 3 carried under a wrong key are re-keyed.
///
/// - kimi's had its agent's name put before the provider it already named
///   (see [`legacy_migration::rekeyed`]), so one model stood under two keys,
///   the old rows' and the calls' booked since.
/// - a row booked before its agent named the model (see
///   [`legacy_migration::unnamed`]) was carried under no model, and so went
///   unpriced; it takes the model its session's next named row ran on — the
///   previous one when none follows. A session that never named a model
///   keeps it unnamed.
///
/// A re-keyed bucket merges into one already under its new key.
///
/// Schema 4 also begins the running totals ([`Tally`]): a remembered call
/// keeps the model it was booked under, so a total can be set against the
/// session's calls of its model, and `tally` remembers each total's last
/// sighting. Calls remembered before now carry no model, so totals count
/// from now on ([`TOTALS_SINCE`]).
fn migrate_to_4(tx: &Transaction<'_>, now: f64) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE call ADD COLUMN model TEXT;
         CREATE INDEX call_by_session_model ON call (session, model, at);
         CREATE TABLE tally (
             key BLOB PRIMARY KEY,
             session INTEGER NOT NULL REFERENCES session(id),
             began REAL NOT NULL,
             at REAL NOT NULL,
             tokens TEXT NOT NULL
         ) WITHOUT ROWID;
         CREATE INDEX tally_by_count ON tally (began, session);",
    )?;
    set_meta(tx, TOTALS_SINCE, &now.to_string())?;
    struct Bucket {
        session: i64,
        agent: String,
        start: f64,
        model: String,
        mode: String,
        tier: i64,
        tokens: String,
        count: i64,
        calls: i64,
        first_at: f64,
        last_at: f64,
        place: String,
    }
    let buckets: Vec<Bucket> = tx
        .prepare(
            "SELECT b.session, s.agent, b.start, b.model, b.mode, b.tier, b.tokens, b.count, b.calls,
                    b.first_at, b.last_at, b.place
               FROM bucket b JOIN session s ON s.id = b.session",
        )?
        .query_map([], |r| {
            Ok(Bucket {
                session: r.get(0)?,
                agent: r.get(1)?,
                start: r.get(2)?,
                model: r.get(3)?,
                mode: r.get(4)?,
                tier: r.get(5)?,
                tokens: r.get(6)?,
                count: r.get(7)?,
                calls: r.get(8)?,
                first_at: r.get(9)?,
                last_at: r.get(10)?,
                place: r.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    // Each session's named buckets, as re-keyed, by when they began.
    let mut named: HashMap<i64, Vec<(f64, String)>> = HashMap::new();
    for bucket in &buckets {
        if !legacy_migration::unnamed(&bucket.agent, &bucket.model) {
            let key = legacy_migration::rekeyed(&bucket.agent, &bucket.model).unwrap_or_else(|| bucket.model.clone());
            named.entry(bucket.session).or_default().push((bucket.first_at, key));
        }
    }
    for rows in named.values_mut() {
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let rekeyed = |agent: &str, session: i64, model: &str, at: f64, tokens: &TokenCounts, events: i64| -> Option<String> {
        if !legacy_migration::unnamed(agent, model) {
            return legacy_migration::rekeyed(agent, model);
        }
        if !legacy_migration::nameable(agent, model, tokens, events) {
            return None;
        }
        let rows = named.get(&session)?;
        rows.iter()
            .find(|(first_at, _)| *first_at >= at)
            .or_else(|| rows.last())
            .map(|(_, key)| key.clone())
    };
    for bucket in &buckets {
        // One that cannot be read is not judged: it stays as it is.
        let Ok(tokens) = decoded::<TokenCounts>(&bucket.tokens) else { continue };
        let Some(to) = rekeyed(&bucket.agent, bucket.session, &bucket.model, bucket.first_at, &tokens, bucket.count) else {
            continue;
        };
        tx.execute(
            "DELETE FROM bucket WHERE session = ?1 AND start = ?2 AND model = ?3 AND mode = ?4 AND tier = ?5",
            params![bucket.session, bucket.start, bucket.model, bucket.mode, bucket.tier],
        )?;
        merge_into_bucket(
            tx,
            &BucketPart {
                session: bucket.session,
                start: bucket.start,
                model: &to,
                mode: &bucket.mode,
                tier: bucket.tier.max(0) as u64,
                tokens: &tokens,
                count: bucket.count,
                calls: bucket.calls,
                first_at: bucket.first_at,
                last_at: bucket.last_at,
                place: &bucket.place,
            },
        )?;
    }

    struct Event {
        event_id: String,
        agent: String,
        session: i64,
        model: String,
        at: f64,
        tokens: String,
    }
    let events: Vec<Event> = tx
        .prepare(
            "SELECT e.event_id, s.agent, e.session, e.model, e.occurred_at, e.tokens
               FROM event e JOIN session s ON s.id = e.session",
        )?
        .query_map([], |r| {
            Ok(Event {
                event_id: r.get(0)?,
                agent: r.get(1)?,
                session: r.get(2)?,
                model: r.get(3)?,
                at: r.get(4)?,
                tokens: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    for Event { event_id, agent, session, model, at, tokens } in &events {
        let Ok(tokens) = decoded(tokens) else { continue };
        if let Some(to) = rekeyed(agent, *session, model, *at, &tokens, 1) {
            tx.execute("UPDATE event SET model = ?1 WHERE event_id = ?2", params![to, event_id])?;
        }
    }
    tx.execute_batch("PRAGMA user_version = 4;")?;
    Ok(())
}

/// Schema 5: what a store holds of a call takes a third of the room, and what
/// only older builds read is gone.
///
/// - `call` names its model by a number of `call_model` and holds its tokens as
///   numbers of their own. A figure that is not there was not told, which is
///   not 0. Tokens that cannot be read stay as they came, in `unread`, and
///   then no figure is there.
/// - `event` goes, and two indexes nobody asks: calls are found by session and
///   model, or by their date.
/// - The tables beside those of schema 4 are made where they are missing: the
///   last builds of that schema had them.
/// - A build that knew nothing of the accounts raised no amounts as it booked.
///   Those that did left beside the buckets how many entries they sum: where
///   that number is not there or not true, the amounts are to be worked out
///   anew. No build books like that from here on, so the number goes.
fn migrate_to_5(tx: &Transaction<'_>) -> Result<()> {
    for (name, made) in TABLES {
        if !has_table(tx, name)? {
            tx.execute_batch(made)?;
        }
    }
    let told = "SELECT value FROM meta WHERE key = 'ledger.count_sum'";
    let told: Option<i64> = tx.query_row(told, [], |r| r.get::<_, String>(0)).optional()?.and_then(|sum| sum.parse().ok());
    // Of a bucket that cannot be read too.
    let booked = "SELECT COALESCE(SUM(count) FILTER (WHERE typeof(count) = 'integer'), 0) FROM bucket";
    if told != Some(tx.query_row(booked, [], |r| r.get(0))?) {
        tx.execute("UPDATE account SET level = NULL, unexplained = NULL, before_base = NULL", [])?;
    }
    tx.execute_batch(
        "DELETE FROM meta WHERE key = 'ledger.count_sum';
         DROP TABLE event;
         DROP INDEX tally_by_count;
         DROP INDEX call_by_session;
         DROP INDEX call_by_time;
         DROP INDEX call_by_session_model;
         ALTER TABLE call RENAME TO call_v4;
         CREATE TABLE call_model (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
         INSERT INTO call_model (name) SELECT DISTINCT model FROM call_v4 WHERE typeof(model) = 'text' ORDER BY model;
         CREATE TABLE call (
             key BLOB PRIMARY KEY,
             session INTEGER NOT NULL REFERENCES session(id),
             at REAL NOT NULL,
             model INTEGER REFERENCES call_model(id),
             input REAL,
             output REAL,
             cache_read REAL,
             cache_write REAL,
             cache_write_1h REAL,
             reasoning REAL,
             total REAL,
             unread TEXT
         ) WITHOUT ROWID;",
    )?;
    shorten_calls(tx)?;
    tx.execute_batch(
        "DROP TABLE call_v4;
         CREATE INDEX call_by_time ON call (at);
         CREATE INDEX call_by_session_model ON call (session, model, at);
         PRAGMA user_version = 5;",
    )?;
    Ok(())
}

/// Every call of schema 4 into the new table, in the order of its key: so the
/// pages are filled one after the other.
fn shorten_calls(tx: &Transaction<'_>) -> Result<()> {
    let mut held = tx.prepare("SELECT c.key, c.session, c.at, m.id, c.tokens, c.model IS NULL OR m.id IS NOT NULL FROM call_v4 c LEFT JOIN call_model m ON m.name = c.model ORDER BY c.key")?;
    let mut short = tx.prepare(
        "INSERT INTO call (key, session, at, model, input, output, cache_read, cache_write, cache_write_1h, reasoning, total, unread)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;
    let mut rows = held.query([])?;
    while let Some(row) = rows.next()? {
        let written = row.get_ref(4)?;
        // One whose model is no text is not one of no model.
        let has_its_model: bool = row.get(5)?;
        let read: Option<TokenCounts> = written.as_str().ok().filter(|_| has_its_model).and_then(|text| serde_json::from_str(text).ok());
        let unread = if read.is_some() { Value::Null } else { row.get(4)? };
        let TokenCounts { input, output, cache_read, cache_write, cache_write_1h, reasoning, total } = read.unwrap_or_default();
        // As they lie there: what they are is not this step's to judge.
        let [key, session, at, model] = [row.get::<_, Value>(0)?, row.get(1)?, row.get(2)?, row.get(3)?];
        short.execute(params![key, session, at, model, input, output, cache_read, cache_write, cache_write_1h, reasoning, total, unread])?;
    }
    Ok(())
}

/// Schema 6: the keys of every stored place name a project (see [`projects`]).
fn migrate_to_6(tx: &Transaction<'_>) -> Result<()> {
    projects::migrate(tx)?;
    tx.execute_batch("PRAGMA user_version = 6;")?;
    Ok(())
}

/// A schema-2 bucket or raw event, as the schema-3 migration reads it.
struct OldRow {
    event_id: String,
    session: i64,
    agent: String,
    occurred_at: f64,
    captured_at: f64,
    model: Option<String>,
    place: String,
    tokens: String,
    count: i64,
    calls: i64,
}

impl OldRow {
    /// Its model and tokens as schema 3 holds them — None when it carried no
    /// tokens (a row that only carried a price has nothing left to say).
    fn carried(&self) -> Result<Option<(String, TokenCounts)>> {
        let tokens = legacy_migration::canonical_tokens(&self.agent, &decoded(&self.tokens)?);
        let model = legacy_migration::booked_model(&self.agent, self.model.as_deref().unwrap_or(""));
        Ok((tokens.billed() > 0.0).then_some((model, tokens)))
    }
}

/// Every row of a schema-2 table (`bucket_v2` or `event_v2`). A bucket is
/// read at its latest instant, which lies inside its quarter hour.
fn old_rows(tx: &Transaction<'_>, table: &str) -> Result<Vec<OldRow>> {
    let sql = match table {
        "bucket_v2" => {
            "SELECT 'bucket', b.session, s.agent, b.last_at, b.last_at, b.model,
                    b.place, b.tokens, b.count, b.calls
               FROM bucket_v2 b JOIN session s ON s.id = b.session ORDER BY b.last_at"
        }
        "event_v2" => {
            "SELECT e.event_id, e.session, s.agent, e.occurred_at, e.captured_at, e.model,
                    e.place, e.tokens, 1, e.calls
               FROM event_v2 e JOIN session s ON s.id = e.session ORDER BY e.occurred_at"
        }
        other => return Err(Error::Other { detail: format!("no schema-2 table {other}") }),
    };
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(OldRow {
                event_id: r.get(0)?,
                session: r.get(1)?,
                agent: r.get(2)?,
                occurred_at: r.get(3)?,
                captured_at: r.get(4)?,
                model: r.get(5)?,
                place: r.get(6)?,
                tokens: r.get(7)?,
                count: r.get(8)?,
                calls: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}


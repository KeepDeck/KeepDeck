//! The ledger's store: one SQLite file on one connection. It carries out what
//! the machine asks for and decides nothing.
//!
//! A write lands only on the store it was decided on. What tells that store
//! is a [`Mark`] of two parts, both read inside the transaction they belong
//! to: `ledger.revision`, raised by every write of ours, and SQLite's
//! `data_version`, which moves with every write of anyone else — SQLite does
//! not count a connection's own. It belongs to one connection, so the
//! connection's number stands in front of it.

pub mod earlier;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_sqlite::{Error, Result};
use rpds::{RedBlackTreeMapSync as Map, RedBlackTreeSetSync as Set};
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::prices;
use super::LOG;
use crate::domain::booking::account::{Account, AccountChange, Amounts};
use crate::domain::booking::amount::Amount;
use crate::domain::booking::runs::{Process, RunChange};
use crate::domain::booking::{CallChange, Facts, Kept, KnownCall, KnownTotal, Needs, SessionCall};
use crate::domain::bucket::{Bucket, Slot, BUCKET_MS};
use crate::domain::key::Key;
use crate::domain::ledger::ends::UnreadEnd;
use crate::domain::ledger::{Booking, Contents, Looked, Mark, Session, Spent, Write};
use crate::domain::model::{TeamPlace, TokenCounts};
use crate::domain::repair::decided::{Correcting, Correction, Decision};
use crate::domain::repair::{Line, Run};
use crate::infrastructure::migrations::TOTALS_SINCE;

/// How long another opener may hold the store before it counts as busy.
const BUSY: Duration = Duration::from_secs(5);

const REVISION: &str = "ledger.revision";
/// Old usage has all the teams it will ever get.
const TEAMS_FILLED: &str = "teams.filled";
const CATALOGUE_ETAG: &str = "catalogue.etag";
const CATALOGUE_AT: &str = "catalogue.checked_at";

/// What the store's log keeps of the disk once it is written into the store:
/// a large write leaves a large one behind.
const LOG_BYTES: i64 = 16 * 1024 * 1024;

/// Why something was set aside, as it stands in the store.
const BATCH: &str = "batch";
const BUCKET: &str = "bucket";

pub struct Store {
    pub(super) conn: Connection,
    /// Which of this run's connections it is.
    number: i64,
}

/// Open the file at `path` to read and write. One that is not there is only
/// made when `make` says so.
pub(super) fn connect(path: &Path, make: bool) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    flags.set(OpenFlags::SQLITE_OPEN_CREATE, make);
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(BUSY)?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "journal_size_limit", LOG_BYTES)?;
    Ok(conn)
}

/// Changed by every commit of another connection.
pub(super) fn data_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
}

pub(in crate::infrastructure) fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    let found = "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)";
    Ok(conn.query_row(found, [name], |r| r.get(0))?)
}

pub(super) fn set_meta(tx: &Transaction<'_>, key: &str, value: &str) -> Result<()> {
    let set = "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value";
    tx.prepare_cached(set)?.execute(params![key, value])?;
    Ok(())
}

fn meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn.prepare_cached("SELECT value FROM meta WHERE key = ?1")?.query_row([key], |r| r.get(0)).optional()?)
}

fn number<T: std::str::FromStr>(conn: &Connection, key: &str) -> Result<Option<T>> {
    Ok(meta(conn, key)?.and_then(|value| value.parse().ok()))
}

pub(super) fn json<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|error| Error::Other { detail: error.to_string() })
}

/// The JSON of column `index`; none when it is not what it should be.
pub(super) fn readable<T: DeserializeOwned>(row: &Row<'_>, index: usize) -> Option<T> {
    serde_json::from_str(row.get_ref(index).ok()?.as_str().ok()?).ok()
}

/// The model named ?2, and none beside it. One no call was booked of yet has
/// no number, and so only those of none are found.
const ONE_AND_NONE: &str = "SELECT id FROM call_model WHERE name = ?2 UNION ALL SELECT NULL";
/// Every model of session ?1, with none if it has calls of none.
const EACH: &str = "SELECT DISTINCT model AS id FROM call WHERE session = ?1";

/// The calls of session ?1 that are of `models` and `dated` so: model by
/// model, for no index has them by their date alone.
fn calls_of(models: &str, dated: &str) -> String {
    format!(
        "SELECT {CALL} FROM ({models}) wanted
           CROSS JOIN call c ON c.session = ?1 AND c.model IS wanted.id AND {dated}
           LEFT JOIN call_model m ON m.id = c.model"
    )
}

/// What is read of a call `c`, whose model is `m`: see [`model_of`]
/// and [`tokens`].
const CALL: &str = "c.key, c.at, m.name, c.model, c.input, c.output, c.cache_read, c.cache_write, c.cache_write_1h, c.reasoning, c.total, c.unread";

/// The model of a row of [`CALL`]; none of a call booked before calls were
/// filed by model.
fn model_of(row: &Row<'_>) -> rusqlite::Result<Option<String>> {
    row.get(2)
}

/// The tokens of a row of [`CALL`]. Its figures cannot be read where they are
/// no numbers, where they were kept as they came, and where the number of its
/// model is nobody's: that is not the same as none.
fn tokens(row: &Row<'_>) -> Kept<TokenCounts> {
    let is_null = |index: usize| matches!(row.get_ref(index), Ok(ValueRef::Null));
    let has_its_model = is_null(3) || !is_null(2);
    let read = || -> rusqlite::Result<TokenCounts> {
        Ok(TokenCounts {
            input: row.get(4)?,
            output: row.get(5)?,
            cache_read: row.get(6)?,
            cache_write: row.get(7)?,
            cache_write_1h: row.get(8)?,
            reasoning: row.get(9)?,
            total: row.get(10)?,
        })
    };
    match read() {
        Ok(tokens) if is_null(11) && has_its_model => Kept::Whole(tokens),
        _ => Kept::Unreadable,
    }
}

impl Store {
    /// The store at `path`, which is there and as this build needs it.
    /// `number` is one no connection of this run had.
    pub fn open(path: &Path, number: i64) -> Result<Store> {
        Ok(Store::on(connect(path, false)?, number))
    }

    pub(super) fn on(conn: Connection, number: i64) -> Store {
        Store { conn, number }
    }

    fn mark(&self, tx: &Transaction<'_>) -> Result<Mark> {
        let version = data_version(tx)?;
        Ok(Mark { revision: number(tx, REVISION)?.unwrap_or(0), version: (self.number << 32) | version })
    }

    /// All of it, and its mark, of one moment.
    pub fn load(&self) -> Result<(Mark, Contents)> {
        let tx = self.conn.unchecked_transaction()?;
        let mark = self.mark(&tx)?;
        let mut sessions: BTreeMap<i64, (Session, Spent)> = BTreeMap::new();
        let mut rows = tx.prepare("SELECT id, agent, session_id, first_seen FROM session")?;
        let mut rows = rows.query([])?;
        while let Some(row) = rows.next()? {
            let spent = Spent::seen(row.get(3)?);
            sessions.insert(row.get(0)?, (Session { agent: row.get(1)?, id: row.get(2)? }, spent));
        }
        let mut rows = tx.prepare("SELECT session, MAX(at) FROM call GROUP BY session")?;
        let mut rows = rows.query([])?;
        while let Some(row) = rows.next()? {
            if let Some((_, spent)) = sessions.get_mut(&row.get(0)?) {
                spent.newest_call = row.get(1)?;
            }
        }
        let mut unreadable = Set::default();
        let mut bucket_tokens = BucketTokens::default();
        let mut rows = tx.prepare("SELECT session, start, model, mode, tier, tokens, count, calls, first_at, last_at, place FROM bucket")?;
        let mut rows = rows.query([])?;
        while let Some(row) = rows.next()? {
            let Some((session, spent)) = sessions.get_mut(&row.get(0)?) else { continue };
            let slot = Slot {
                quarter: (row.get::<_, f64>(1)? / BUCKET_MS).floor() as i64,
                model: row.get(2)?,
                mode: row.get(3)?,
                tier: row.get::<_, i64>(4)?.max(0) as u64,
            };
            match bucket(row, &mut bucket_tokens) {
                Some(bucket) => {
                    spent.buckets.insert_mut(slot, bucket);
                }
                None => {
                    log::warn!(target: LOG, "a bucket cannot be read: {session:?}, {slot:?}");
                    unreadable.insert_mut((session.clone(), slot));
                }
            }
        }
        load_accounts(&tx, &mut sessions)?;
        load_processes(&tx, &mut sessions)?;
        let held_back = tx.query_row("SELECT COUNT(*) FROM set_aside", [], |r| r.get::<_, i64>(0))? as u64;
        let (corrections, unread_decision) = corrections(&tx)?;
        let contents = Contents {
            unreadable,
            journal: Arc::new(prices::journal(&tx)?),
            catalogue: Looked { etag: meta(&tx, CATALOGUE_ETAG)?, at: number(&tx, CATALOGUE_AT)? },
            totals_since: number(&tx, TOTALS_SINCE)?.unwrap_or(0.0),
            held_back,
            teams_filled: meta(&tx, TEAMS_FILLED)?.is_some(),
            corrections,
            unread_decision,
            ends: unread_ends(&tx)?,
            ..Contents::default()
        }.with_sessions(sessions.into_values());
        Ok((mark, contents))
    }

    /// What a batch of `session` is decided by, of one moment.
    pub fn facts(&self, session: &Session, needs: &Needs) -> Result<Facts> {
        let tx = self.conn.unchecked_transaction()?;
        let id = id_of(&tx, session)?;
        let mut facts = Facts::default();
        for key in &needs.calls {
            let call = format!("SELECT {CALL}, c.session FROM call c LEFT JOIN call_model m ON m.id = c.model WHERE c.key = ?1");
            let known = |row: &Row<'_>| match tokens(row) {
                Kept::Whole(tokens) => Ok(Kept::Whole(KnownCall { ours: Some(row.get(12)?) == id, at: row.get(1)?, model: model_of(row)?, tokens })),
                Kept::Unreadable => Ok(Kept::Unreadable),
            };
            if let Some(known) = tx.prepare_cached(&call)?.query_row([key.bytes()], known).optional()? {
                facts.calls.insert(*key, known);
            }
        }
        // Counts of one model share its calls: read once, from as far back as
        // the first of them asks.
        let mut from: BTreeMap<&str, f64> = BTreeMap::new();
        for need in &needs.counts {
            let dated = "SELECT EXISTS (SELECT 1 FROM call WHERE at = ?1)";
            let dated = match need.dated {
                Some(at) => tx.prepare_cached(dated)?.query_row([at], |r| r.get(0))?,
                None => false,
            };
            if dated {
                facts.dated.insert(need.key);
            }
            if !(dated && need.only_undated) {
                let from = from.entry(&need.model).or_insert(need.from);
                *from = from.min(need.from);
            }
        }
        for (model, from) in from {
            let mut calls = tx.prepare_cached(&calls_of(ONE_AND_NONE, "c.at >= ?3"))?;
            for call in calls.query_map(params![id, model, from], session_call)? {
                facts.session_calls.push(call?);
            }
        }
        Ok(facts)
    }

    /// Each session's calls dated after its instant.
    pub fn calls(&self, of: &BTreeMap<Session, f64>) -> Result<BTreeMap<Session, Vec<SessionCall>>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut calls = BTreeMap::new();
        for (session, after) in of {
            let mut since = tx.prepare_cached(&(calls_of(EACH, "c.at > ?2") + " ORDER BY c.at, c.key"))?;
            let of_it = since.query_map(params![id_of(&tx, session)?, after], session_call)?;
            calls.insert(session.clone(), of_it.collect::<rusqlite::Result<_>>()?);
        }
        Ok(calls)
    }

    /// Write it whole if the store is still at `mark`, and answer the mark it
    /// has then; none when it is not, and nothing was written.
    pub fn write(&mut self, mark: Mark, write: &Write) -> Result<Option<Mark>> {
        // Nobody else can write from here on. Dropped on any error, it is
        // rolled back; so is one whose commit failed.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if self.mark(&tx)? != mark {
            return Ok(None);
        }
        match write {
            Write::Seen(sights) => {
                for (session, at) in sights {
                    let seen = "INSERT INTO session (agent, session_id, first_seen) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING";
                    tx.prepare_cached(seen)?.execute(params![session.agent, session.id, at])?;
                }
            }
            Write::Book(booking) => write_booking(&tx, booking)?,
            Write::SetBatchAside(batch) => set_aside(&tx, BATCH, &json(&**batch)?)?,
            Write::SetBucketsAside(slots) => {
                for (session, slot) in slots {
                    set_bucket_aside(&tx, session, slot)?;
                }
            }
            Write::Prices { rows, looked } => {
                for row in rows {
                    prices::insert(&tx, row, prices::CATALOGUE, looked.at.unwrap_or(row.from))?;
                }
                for (key, value) in [(CATALOGUE_ETAG, looked.etag.clone()), (CATALOGUE_AT, looked.at.map(|at| at.to_string()))] {
                    if let Some(value) = value {
                        set_meta(&tx, key, &value)?;
                    }
                }
            }
            Write::Teams(filling) => {
                for ((session, slot), team) in &filling.teams {
                    set_team(&tx, session, slot, team)?;
                }
                if filling.done {
                    set_meta(&tx, TEAMS_FILLED, "1")?;
                }
            }
            Write::Correct(correcting) => correct(&tx, correcting)?,
            Write::Forget { before } => {
                tx.execute("DELETE FROM call WHERE at < ?1", [before])?;
                tx.execute("DELETE FROM tally WHERE at < ?1", [before])?;
            }
            Write::Ends(changed) => {
                for (session, end) in changed {
                    set_unread_end(&tx, session, end.as_deref())?;
                }
            }
        }
        set_meta(&tx, REVISION, &(mark.revision + 1).to_string())?;
        // Read in here: after the commit it would hide what somebody else
        // writes in between.
        let landed = self.mark(&tx)?;
        tx.commit()?;
        Ok(Some(landed))
    }

    /// Whether the store takes a write as small as they come.
    pub fn takes_writes(&self) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        // The same value: no mark moves, and yet it is written.
        let revision: i64 = number(&tx, REVISION)?.unwrap_or(0);
        set_meta(&tx, REVISION, &revision.to_string())?;
        Ok(tx.commit()?)
    }
}

/// The figures of a known call are all replaced, and nothing else of it.
fn remember(tx: &Transaction<'_>, session: i64, call: &CallChange) -> Result<()> {
    tx.prepare_cached("INSERT OR IGNORE INTO call_model (name) VALUES (?1)")?.execute([&call.model])?;
    let remember = "INSERT INTO call (key, session, at, model, input, output, cache_read, cache_write, cache_write_1h, reasoning, total, unread)
                    VALUES (?1, ?2, ?3, (SELECT id FROM call_model WHERE name = ?4), ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL)
                    ON CONFLICT (key) DO UPDATE SET
                        input = excluded.input, output = excluded.output, cache_read = excluded.cache_read, cache_write = excluded.cache_write,
                        cache_write_1h = excluded.cache_write_1h, reasoning = excluded.reasoning, total = excluded.total, unread = excluded.unread";
    let TokenCounts { input, output, cache_read, cache_write, cache_write_1h, reasoning, total } = &call.tokens;
    let row = params![call.key.bytes(), session, call.at, call.model, input, output, cache_read, cache_write, cache_write_1h, reasoning, total];
    tx.prepare_cached(remember)?.execute(row)?;
    Ok(())
}

fn write_booking(tx: &Transaction<'_>, booking: &Booking) -> Result<()> {
    let Booking { session, captured_at: _, changes, buckets } = booking;
    let id = id_of(tx, session)?.ok_or_else(|| Error::Other { detail: format!("{session:?} is not in the store") })?;
    for call in &changes.calls {
        remember(tx, id, call)?;
    }
    for AccountChange { key, account, .. } in &changes.accounts {
        if let Some(KnownTotal { at, tokens: Kept::Whole(tokens) }) = &account.last {
            let remember = "INSERT INTO tally (key, session, began, at, tokens) VALUES (?1, ?2, ?3, ?4, ?5)
                            ON CONFLICT (key) DO UPDATE SET at = excluded.at, tokens = excluded.tokens";
            tx.prepare_cached(remember)?.execute(params![key.bytes(), id, account.began, at, json(tokens)?])?;
        }
        let keep = "INSERT OR REPLACE INTO account (key, session, model, began, base_at, own_at, until, level, unexplained, before_base)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)";
        let amount = |of: fn(&Amounts) -> &Amount| account.amounts.as_ref().map(|amounts| json(of(amounts))).transpose();
        let (level, unexplained, before_base) = (amount(|a| &a.level)?, amount(|a| &a.unexplained)?, amount(|a| &a.before_base)?);
        let Account { model, began, base_at, own_at, until, .. } = account;
        let row = params![key.bytes(), id, model, began, base_at, own_at, until, level, unexplained, before_base];
        tx.prepare_cached(keep)?.execute(row)?;
    }
    for RunChange { process: Process { count, running, ended, until, begun }, .. } in &changes.runs {
        let keep = "INSERT OR REPLACE INTO run (session, began, running, ended, until, begun) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
        tx.prepare_cached(keep)?.execute(params![id, count, running, ended, until, begun])?;
    }
    for (slot, bucket) in buckets {
        let hold = "INSERT OR REPLACE INTO bucket (session, start, model, mode, tier, tokens, count, calls, first_at, last_at, place)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)";
        let Bucket { tokens, count, calls, first_at, last_at, place } = bucket;
        let row = params![id, slot.start(), slot.model, slot.mode, slot.tier as i64, json(tokens)?, count, calls, first_at, last_at, json(place)?];
        tx.prepare_cached(hold)?.execute(row)?;
    }
    Ok(())
}

/// Every account, with its session, and every remembered total: one of a
/// build that kept no accounts has nothing beside it, and an account outlives
/// a total that build deleted.
fn load_accounts(tx: &Transaction<'_>, sessions: &mut BTreeMap<i64, (Session, Spent)>) -> Result<()> {
    let all = "SELECT t.session, t.key, t.began, t.at, t.tokens, a.model, a.base_at, a.own_at, a.level, a.unexplained, a.before_base, a.until
                 FROM tally t LEFT JOIN account a ON a.key = t.key
               UNION ALL
               SELECT session, key, began, NULL, NULL, model, base_at, own_at, level, unexplained, before_base, until
                 FROM account WHERE key NOT IN (SELECT key FROM tally)";
    let mut statement = tx.prepare(all)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let at: Option<f64> = row.get(3)?;
        let began = row.get(2)?;
        let account = Account {
            model: row.get(5)?,
            began,
            last: at.map(|at| KnownTotal { at, tokens: readable(row, 4).map_or(Kept::Unreadable, Kept::Whole) }),
            base_at: row.get(6)?,
            own_at: row.get::<_, Option<f64>>(7)?.or(at).unwrap_or(began),
            until: row.get(11)?,
            amounts: account_amounts(row),
        };
        let session = row.get(0)?;
        let key = Key::from(row.get::<_, [u8; 16]>(1)?);
        if let Some((_, spent)) = sessions.get_mut(&session) {
            spent.accounts.insert_mut(key, account);
        }
    }
    Ok(())
}

fn account_amounts(row: &Row<'_>) -> Option<Amounts> {
    let level = readable(row, 8)?;
    let unexplained_text = row.get_ref(9).ok()?;
    let before_base_text = row.get_ref(10).ok()?;
    let unexplained = serde_json::from_str(unexplained_text.as_str().ok()?).ok()?;
    // Both amounts are often empty. Read identical text only once.
    let before_base = if before_base_text == unexplained_text {
        unexplained
    } else {
        serde_json::from_str(before_base_text.as_str().ok()?).ok()?
    };
    Some(Amounts { level, unexplained, before_base })
}

/// Every process of a count, with its session.
fn load_processes(tx: &Transaction<'_>, sessions: &mut BTreeMap<i64, (Session, Spent)>) -> Result<()> {
    let mut statement = tx.prepare("SELECT session, began, running, ended, until, begun FROM run")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let process = Process { count: row.get(1)?, running: row.get(2)?, ended: row.get(3)?, until: row.get(4)?, begun: row.get(5)? };
        let session = row.get(0)?;
        if let Some((_, spent)) = sessions.get_mut(&session) {
            spent.runs.keep(process);
        }
    }
    Ok(())
}

/// The sessions whose file's end nobody read. One whose place cannot be read
/// could not be booked anywhere.
fn unread_ends(tx: &Transaction<'_>) -> Result<Map<Session, Arc<UnreadEnd>>> {
    let mut ends = Map::default();
    let mut rows = tx.prepare("SELECT s.agent, s.session_id, e.place, e.file FROM unread_end e JOIN session s ON s.id = e.session")?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let session = Session { agent: row.get(0)?, id: row.get(1)? };
        match readable(row, 2) {
            Some(place) => {
                ends.insert_mut(session, Arc::new(UnreadEnd { place, file: row.get(3)? }));
            }
            None => log::warn!(target: LOG, "the place of an unread end cannot be read: {session:?}"),
        }
    }
    Ok(ends)
}

fn set_unread_end(tx: &Transaction<'_>, session: &Session, end: Option<&UnreadEnd>) -> Result<()> {
    let id = id_of(tx, session)?.ok_or_else(|| Error::Other { detail: format!("{session:?} is not in the store") })?;
    match end {
        Some(UnreadEnd { place, file }) => {
            let keep = "INSERT OR REPLACE INTO unread_end (session, place, file) VALUES (?1, ?2, ?3)";
            tx.prepare_cached(keep)?.execute(params![id, json(place)?, file])?
        }
        None => tx.prepare_cached("DELETE FROM unread_end WHERE session = ?1")?.execute([id])?,
    };
    Ok(())
}

/// Of a row of [`CALL`].
fn session_call(row: &Row<'_>) -> rusqlite::Result<SessionCall> {
    Ok(SessionCall { key: Key::from(row.get::<_, [u8; 16]>(0)?), at: row.get(1)?, model: model_of(row)?, tokens: tokens(row) })
}

/// The decisions on double counts, and the highest number of one that cannot
/// be read: it decides nothing.
fn corrections(tx: &Transaction<'_>) -> Result<(Map<i64, Correction>, i64)> {
    let (mut corrections, mut unread) = (Map::default(), 0);
    let all = "SELECT c.id, s.agent, s.session_id, c.model, c.start, c.tokens, c.first_at, c.last_at, c.calls, c.decision
                 FROM correction c LEFT JOIN session s ON s.id = c.session";
    let mut rows = tx.prepare(all)?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        match correction(row) {
            Some(correction) => {
                corrections.insert_mut(id, correction);
            }
            None => {
                log::warn!(target: LOG, "decision {id} on a double count cannot be read");
                unread = unread.max(id);
            }
        }
    }
    Ok((corrections, unread))
}

/// None when any of it is not what it should be: then it decides nothing.
fn correction(row: &Row<'_>) -> Option<Correction> {
    Some(Correction {
        session: Session { agent: row.get(1).ok()?, id: row.get(2).ok()? },
        line: Line {
            model: row.get(3).ok()?,
            quarter: (row.get::<_, f64>(4).ok()? / BUCKET_MS).floor() as i64,
            tokens: readable(row, 5)?,
            run: Run { first_at: row.get(6).ok()?, last_at: row.get(7).ok()?, calls: usize::try_from(row.get::<_, i64>(8).ok()?).ok()? },
        },
        decision: decision(&row.get::<_, String>(9).ok()?)?,
    })
}

const DECISIONS: [(Decision, &str); 3] = [(Decision::Applied, "applied"), (Decision::Kept, "kept"), (Decision::Undone, "undone")];

fn decision(name: &str) -> Option<Decision> {
    DECISIONS.into_iter().find(|(_, of)| *of == name).map(|(decision, _)| decision)
}

/// The buckets keep their counts and places, the running totals their dates.
fn correct(tx: &Transaction<'_>, correcting: &Correcting) -> Result<()> {
    for ((session, slot), tokens) in &correcting.buckets {
        let set = "UPDATE bucket SET tokens = ?6 WHERE session = ?1 AND start = ?2 AND model = ?3 AND mode = ?4 AND tier = ?5";
        let changed = tx.prepare_cached(set)?.execute(params![id_of(tx, session)?, slot.start(), slot.model, slot.mode, slot.tier as i64, json(tokens)?])?;
        if changed != 1 {
            return Err(Error::Other { detail: format!("{changed} buckets instead of one: {session:?}, {slot:?}") });
        }
    }
    for (session, model) in &correcting.anew {
        let empty = "UPDATE account SET level = NULL, unexplained = NULL, before_base = NULL WHERE session = ?1 AND model = ?2";
        tx.prepare_cached(empty)?.execute(params![id_of(tx, session)?, model])?;
    }
    for (id, Correction { session, line, decision }) in &correcting.corrections {
        let keep = "INSERT OR REPLACE INTO correction (id, session, model, start, tokens, first_at, last_at, calls, decision)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
        let name = DECISIONS.iter().find(|(of, _)| of == decision).map(|(_, name)| name);
        let Run { first_at, last_at, calls } = line.run;
        let row = params![id, id_of(tx, session)?, line.model, line.slot().start(), json(&line.tokens)?, first_at, last_at, calls as i64, name];
        tx.prepare_cached(keep)?.execute(row)?;
    }
    Ok(())
}

/// Adjacent buckets can hold identical totals. Keep one successfully
/// decoded value, keyed by its original SQLite TEXT.
#[derive(Default)]
struct BucketTokens {
    text: Vec<u8>,
    decoded: Option<TokenCounts>,
}

impl BucketTokens {
    // The seven counters fit comfortably. Older JSON can have extra fields.
    const MAX_TEXT_BYTES: usize = 512;

    fn read(&mut self, row: &Row<'_>) -> Option<TokenCounts> {
        let ValueRef::Text(text) = row.get_ref(5).ok()? else { return None };
        if text == self.text {
            return self.decoded.clone();
        }
        let decoded: TokenCounts = serde_json::from_str(std::str::from_utf8(text).ok()?).ok()?;
        if text.len() <= Self::MAX_TEXT_BYTES {
            self.text.clear();
            self.text.extend_from_slice(text);
            self.decoded = Some(decoded.clone());
        }
        Some(decoded)
    }
}

fn bucket(row: &Row<'_>, tokens: &mut BucketTokens) -> Option<Bucket> {
    Some(Bucket {
        tokens: tokens.read(row)?,
        count: row.get(6).ok()?,
        calls: row.get(7).ok()?,
        first_at: row.get(8).ok()?,
        last_at: row.get(9).ok()?,
        place: readable(row, 10)?,
    })
}

fn id_of(tx: &Transaction<'_>, session: &Session) -> Result<Option<i64>> {
    let id = "SELECT id FROM session WHERE agent = ?1 AND session_id = ?2";
    Ok(tx.prepare_cached(id)?.query_row(params![session.agent, session.id], |r| r.get(0)).optional()?)
}

/// Put `team` at the end of the bucket's place, whose other fields stay as
/// they are written: taking it out again leaves the place of before. One that
/// has a team keeps it.
fn set_team(tx: &Transaction<'_>, session: &Session, slot: &Slot, team: &TeamPlace) -> Result<()> {
    let set = "UPDATE bucket SET place = json_set(place, '$.team', json(?6))
                WHERE session = ?1 AND start = ?2 AND model = ?3 AND mode = ?4 AND tier = ?5 AND json_type(place, '$.team') IS NULL";
    tx.prepare_cached(set)?.execute(params![id_of(tx, session)?, slot.start(), slot.model, slot.mode, slot.tier as i64, json(team)?])?;
    Ok(())
}

fn set_aside(tx: &Transaction<'_>, reason: &str, raw: &str) -> Result<()> {
    tx.execute("INSERT INTO set_aside (at, reason, raw) VALUES (unixepoch('subsec') * 1000, ?1, ?2)", params![reason, raw])?;
    Ok(())
}

/// The row as it stands, its columns as text; then it goes, and the next
/// booking there begins a fresh one.
fn set_bucket_aside(tx: &Transaction<'_>, session: &Session, slot: &Slot) -> Result<()> {
    let slot = params![id_of(tx, session)?, slot.start(), slot.model, slot.mode, slot.tier as i64, BUCKET, session.agent, session.id];
    let here = "session = ?1 AND start = ?2 AND model = ?3 AND mode = ?4 AND tier = ?5";
    let keep = format!(
        "INSERT INTO set_aside (at, reason, raw)
         SELECT unixepoch('subsec') * 1000, ?6, json_object(
             'agent', ?7, 'session', ?8, 'start', start, 'model', model, 'mode', mode, 'tier', tier,
             'tokens', CAST(tokens AS TEXT), 'count', CAST(count AS TEXT), 'calls', CAST(calls AS TEXT),
             'first_at', CAST(first_at AS TEXT), 'last_at', CAST(last_at AS TEXT), 'place', CAST(place AS TEXT))
           FROM bucket WHERE {here}"
    );
    tx.execute(&keep, slot)?;
    tx.execute(&format!("DELETE FROM bucket WHERE {here}"), &slot[..5])?;
    Ok(())
}

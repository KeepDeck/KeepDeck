//! The machine on its store against release 0.38.9 on its own: the same
//! batches leave the same rows in both files, and the machine's memory is
//! what a fresh start reads.
//!
//! What running totals book differs on purpose: 0.38.9 counts a call twice
//! that comes later than the total that holds it, or beside a total read
//! again. So of a session with a total only what it is and its calls are
//! compared here.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_usage::domain::booking::Batch;
use keepdeck_usage::domain::bucket::BUCKET_MS;
use keepdeck_usage::domain::key::Key;
use keepdeck_usage::domain::ledger::Session;
use keepdeck_usage::domain::rows::rows;
use keepdeck_usage::domain::snapshot::Snapshot;
use keepdeck_usage::model::{CallTokens, Tally, TokenCounts};
use keepdeck_usage::{LedgerRow, UsageCall};
use keepdeck_usage_0_38_9::pricing::{Price, PriceRow, Rates, Tier};
use keepdeck_usage_0_38_9::{self as older, UsageStore};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use support::{place, App};

const MINUTE: f64 = 60_000.0;
const HOUR: f64 = 60.0 * MINUTE;
const DAY: f64 = 24.0 * HOUR;
/// When the store was made: later than any shipped price history ends, so
/// that the prices below stay in the journal.
const MADE: f64 = 4_000_000_000_000.0;

/// The one agent that reports running totals.
const TOTALS: &str = "claude";
/// Its session that reports none.
const CALLS_ONLY: &str = "s3";

/// Numbers in an order that is the same on every run, and how large the last
/// total drawn from them was.
struct Draw(u64, f64);

impl Draw {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    fn of<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }
}

/// The store's rows, one line each; single events only from `events`
/// on, since either side prunes them at its own time.
fn stored(path: &Path, events: f64) -> BTreeMap<&'static str, Vec<String>> {
    let conn = Connection::open(path).unwrap();
    let hex = |bytes: Vec<u8>| Key::from(<[u8; 16]>::try_from(bytes).unwrap()).to_string();
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, String>(i);
    let real = |r: &rusqlite::Row, i: usize| r.get::<_, f64>(i);
    let int = |r: &rusqlite::Row, i: usize| r.get::<_, i64>(i);
    let all = |sql: &str, line: &dyn Fn(&rusqlite::Row) -> rusqlite::Result<String>| -> Vec<String> {
        let mut rows: Vec<String> = conn.prepare(sql).unwrap().query_map([], |r| line(r)).unwrap().map(Result::unwrap).collect();
        rows.sort();
        rows
    };
    let event = format!(
        "SELECT e.event_id, s.agent, s.session_id, e.occurred_at, e.captured_at, e.model, e.mode, e.tier, e.place, e.tokens, e.calls
           FROM event e JOIN session s ON s.id = e.session WHERE e.occurred_at >= {events}"
    );
    BTreeMap::from([
        (
            "event",
            all(&event, &|r| {
                Ok(format!(
                    "{} {} {} {} {} {} [{}] {} {} {} {}",
                    text(r, 0)?, text(r, 1)?, text(r, 2)?, real(r, 3)?, real(r, 4)?, text(r, 5)?, text(r, 6)?, int(r, 7)?, text(r, 8)?, text(r, 9)?, int(r, 10)?
                ))
            }),
        ),
        ("session", all("SELECT agent, session_id, first_seen FROM session", &|r| Ok(format!("{} {} {}", text(r, 0)?, text(r, 1)?, real(r, 2)?)))),
        (
            "call",
            all("SELECT c.key, s.agent, s.session_id, c.at, c.model, c.tokens FROM call c JOIN session s ON s.id = c.session", &|r| {
                Ok(format!("{} {} {} {} {:?} {}", hex(r.get(0)?), text(r, 1)?, text(r, 2)?, real(r, 3)?, r.get::<_, Option<String>>(4)?, text(r, 5)?))
            }),
        ),
        (
            "tally",
            all("SELECT t.key, s.agent, s.session_id, t.began, t.at, t.tokens FROM tally t JOIN session s ON s.id = t.session", &|r| {
                Ok(format!("{} {} {} {} {} {}", hex(r.get(0)?), text(r, 1)?, text(r, 2)?, real(r, 3)?, real(r, 4)?, text(r, 5)?))
            }),
        ),
        (
            "bucket",
            all(
                "SELECT s.agent, s.session_id, b.start, b.model, b.mode, b.tier, b.tokens, b.count, b.calls, b.first_at, b.last_at, b.place
                   FROM bucket b JOIN session s ON s.id = b.session",
                &|r| {
                    Ok(format!(
                        "{} {} {} {} [{}] {} {} {} {} {} {} {}",
                        text(r, 0)?, text(r, 1)?, real(r, 2)?, text(r, 3)?, text(r, 4)?, int(r, 5)?, text(r, 6)?, int(r, 7)?, int(r, 8)?, real(r, 9)?, real(r, 10)?, text(r, 11)?
                    ))
                },
            ),
        ),
    ])
}

/// Two models, one of them dearer past a long prompt.
fn prices() -> Vec<PriceRow> {
    let price = |model: &str, tiers: Vec<Tier>| PriceRow {
        model: model.into(),
        from: MADE - DAY,
        name: None,
        price: Price {
            rates: Rates { input: 4.0, output: 20.0, cache_read: None, cache_write: None, cache_write_1h: None },
            tiers,
            modes: BTreeMap::new(),
        },
    };
    let dearer: Tier = serde_json::from_str(r#"{"over":500,"input":8.0,"output":40.0}"#).expect("a tier as the store keeps one");
    vec![price("anthropic/opus", vec![dearer]), price("anthropic/haiku", Vec::new())]
}

/// Up to six reports of one session: calls and counts drawn from small
/// pools, so that they come again, grow, shrink, and turn up in two sessions.
fn drawn(draw: &mut Draw, now: f64) -> (Batch, f64) {
    let ago = |draw: &mut Draw| draw.of(&[0.0, 1.0, MINUTE, 20.0 * MINUTE, 7.0 * HOUR, 5.0 * DAY, 89.9 * DAY, 91.0 * DAY]) + draw.below(30) as f64 * 1_000.0;
    let (agent, session) = (draw.of(&[TOTALS, "codex"]), draw.of(&["s1", "s2", CALLS_ONLY]));
    let calls = (0..=draw.below(6))
        .map(|_| {
            let model = draw.of(&["opus", "haiku"]);
            let at = now - ago(draw);
            let amount = |draw: &mut Draw| (draw.below(8) * draw.below(60)) as f64;
            let mut tokens = CallTokens {
                input: amount(draw),
                output: amount(draw),
                cache_read: amount(draw),
                cache_write: amount(draw),
                cache_write_1h: amount(draw),
                reasoning: amount(draw),
            };
            let began = draw.of(&[MADE - HOUR, MADE + MINUTE, MADE + DAY, now - 30_000.0, now - 95.0 * DAY]);
            let tally = (agent == TOTALS && session != CALLS_ONLY && draw.one_in(3)).then_some(Tally { began });
            if tally.is_some() {
                // A total outgrows single calls, and every one before it.
                let more = 1.0 + draw.below(12) as f64;
                for class in [&mut tokens.input, &mut tokens.cache_read, &mut tokens.cache_write, &mut tokens.cache_write_1h] {
                    *class *= more;
                }
                draw.1 += 1.0 + draw.below(1_500) as f64;
                tokens.output = draw.1;
            }
            let id = match tally {
                Some(Tally { began }) => format!("{began} {model}"),
                None => format!("call-{}", draw.below(40)),
            };
            let mode = draw.one_in(5).then(|| "fast".to_string());
            UsageCall { id, at, provider: "anthropic".into(), model: model.into(), mode, tokens, tally }
        })
        .collect();
    let batch = Batch {
        agent: agent.into(),
        session: session.into(),
        place: place(&format!("pane-{}", draw.below(3))),
        captured_at: now,
        calls,
    };
    let first_seen = now - ago(draw);
    (batch, first_seen)
}

/// The batch as 0.38.9 reads it. All its numbers are whole.
fn sent(batch: &Batch, first_seen: f64) -> older::CallBatch {
    let batch = json!({
        "agent": batch.agent, "sessionId": batch.session, "firstSeen": first_seen, "place": batch.place, "calls": batch.calls
    });
    serde_json::from_value(batch).expect("a batch the release reads")
}

/// What 0.38.9 shows at `now`, read from a copy: it forgets old calls when
/// it is asked.
fn shown(path: &Path, now: f64) -> Vec<older::LedgerRow> {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("shown.sqlite");
    keepdeck_sqlite::copy(path, &copy).unwrap();
    UsageStore::open(&copy, now).unwrap().ledger(now).unwrap().rows
}

/// The sessions with a running total in the store, as `agent id`.
fn with_totals(path: &Path) -> BTreeSet<String> {
    let conn = Connection::open(path).unwrap();
    let mut sessions = conn.prepare("SELECT DISTINCT s.agent || ' ' || s.session_id FROM tally t JOIN session s ON s.id = t.session").unwrap();
    let sessions = sessions.query_map([], |row| row.get(0)).unwrap();
    sessions.map(Result::unwrap).collect()
}

/// The rows the page is served, by what they stand for: 0.38.9 serves the
/// last hours singly, so its rows are summed by quarter hour. Money only
/// where every row has a price.
fn served(rows: &impl Serialize, but: &BTreeSet<String>) -> BTreeMap<String, (TokenCounts, u64, u64, Option<f64>)> {
    let mut sums = BTreeMap::new();
    let text = |of: &serde_json::Value| of.as_str().unwrap().to_string();
    for row in serde_json::to_value(rows).unwrap().as_array().unwrap() {
        if but.contains(&format!("{} {}", text(&row["agent"]), text(&row["sessionId"]))) {
            continue;
        }
        let quarter = (row["occurredAt"].as_f64().unwrap() / BUCKET_MS).floor();
        let key = format!("{} {} {} {quarter}", row["agent"], row["sessionId"], row["model"]);
        let sum = sums.entry(key).or_insert((TokenCounts::default(), 0, 0, Some(0.0)));
        sum.0.add(&serde_json::from_value(row["tokens"].clone()).unwrap());
        sum.1 += row["count"].as_u64().unwrap();
        sum.2 += row["calls"].as_u64().unwrap();
        sum.3 = sum.3.zip(row["costUsd"].as_f64()).map(|(sum, cost)| sum + cost);
    }
    sums
}

/// The tokens and counts are compared exactly, money to a millionth of a
/// cent. A model 0.38.9 had no price for may have one now.
fn same_figures(older: &[older::LedgerRow], ours: &[LedgerRow], but: &BTreeSet<String>) {
    let (older, ours) = (served(&older, but), served(&ours, but));
    assert_eq!(older.keys().collect::<Vec<_>>(), ours.keys().collect::<Vec<_>>());
    let (mut differ, mut priced_since) = (0, 0);
    for (was, is) in older.values().zip(ours.values()) {
        let costs = match (was.3, is.3) {
            (Some(was), Some(is)) => (was - is).abs() <= 1e-8,
            (was, is) => was.is_none() || is.is_some(),
        };
        differ += usize::from((&was.0, was.1, was.2) != (&is.0, is.1, is.2) || !costs);
        priced_since += usize::from(was.3.is_none() && is.3.is_some());
    }
    println!("{} quarter hours, {differ} differ, {priced_since} have a price only now", older.len());
    assert_eq!(differ, 0);
}

/// Since when single events are kept, at `now`.
fn raw_from(now: f64) -> f64 {
    ((now - 6.0 * HOUR) / BUCKET_MS).floor() * BUCKET_MS
}

/// Of rows that differ it tells how many and where, never what they say: a
/// store may be somebody's own. What the sessions of `but` booked is left out.
fn same_rows(older: &Path, ours: &Path, events: f64, but: &BTreeSet<String>) {
    let (mut older, mut ours) = (stored(older, events), stored(ours, events));
    for (table, rows) in older.iter_mut().chain(&mut ours) {
        // What stands ahead of the session in a row.
        let ahead = match *table {
            "event" | "tally" => 1,
            "bucket" => 0,
            _ => continue,
        };
        rows.retain(|row| !but.contains(&row.split(' ').skip(ahead).take(2).collect::<Vec<_>>().join(" ")));
    }
    for (table, rows) in &older {
        let differ = rows.iter().zip(&ours[table]).filter(|(a, b)| a != b).count();
        println!("{table}: {} rows, {differ} differ", rows.len());
        assert_eq!((rows.len(), differ), (ours[table].len(), 0), "table {table}");
    }
}

/// On a copy of a store that was really used, named by `KEEPDECK_USAGE_COPY`:
/// brought over, it holds and shows the same, and the same batches leave the
/// same rows. It says how much there was and what differs, never whose it is.
#[tokio::test(start_paused = true)]
#[ignore = "needs a copy of a real store"]
async fn a_real_store_is_brought_over_and_booked_into_without_a_difference() {
    let copy = std::env::var("KEEPDECK_USAGE_COPY").expect("the path of a copy, which is not written to");
    let dir = tempfile::tempdir().unwrap();
    let (theirs, ours) = (dir.path().join("0.38.9.sqlite"), dir.path().join("usage.sqlite"));
    for path in [&theirs, &ours] {
        keepdeck_sqlite::copy(Path::new(&copy), path).unwrap();
    }
    let began = std::time::Instant::now();
    let app = App::start(&ours).await;
    println!("brought over and loaded in {} ms", began.elapsed().as_millis());
    let started = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as f64;
    let mut store = UsageStore::open(&theirs, started).unwrap();
    store.adopt_seed(&older::catalogue::seed().unwrap(), started).unwrap();
    assert_eq!(app.state().status().limited, None);
    same_rows(&theirs, &ours, 0.0, &BTreeSet::new());
    same_figures(&shown(&theirs, started), &rows(&Snapshot::of(app.state().contents().unwrap().clone(), started)), &BTreeSet::new());
    let sessions: Vec<Session> = app.state().contents().unwrap().sessions.keys().cloned().collect();
    let mut draw = Draw(0x9e37_79b9_7f4a_7c15, 0.0);
    let mut now = started;
    for _ in 0..200 {
        now += draw.of(&[250.0, 2_000.0, MINUTE, HOUR]);
        let (batch, _) = drawn(&mut draw, now);
        let session = &sessions[draw.below(sessions.len() as u64) as usize];
        let mut batch = Batch { agent: session.agent.clone(), session: session.id.clone(), ..batch };
        batch.calls.retain(|call| call.tally.is_none() || session.agent == TOTALS);
        store.book(&sent(&batch, now), now).unwrap();
        app.batch(batch).await;
    }
    let but = with_totals(&theirs);
    same_rows(&theirs, &ours, raw_from(now), &but);
    same_figures(&shown(&theirs, now), &rows(&Snapshot::of(app.state().contents().unwrap().clone(), now)), &but);
}

#[tokio::test(start_paused = true)]
async fn the_same_batches_leave_the_same_rows_as_release_0_38_9() {
    let (mut entries, mut from_totals) = (0, 0);
    for seed_of_draw in 1..=20_u64 {
        let dir = tempfile::tempdir().unwrap();
        let (theirs, ours) = (dir.path().join("0.38.9.sqlite"), dir.path().join("usage.sqlite"));
        let mut store = UsageStore::open(&theirs, MADE).unwrap();
        store.adopt_seed(&older::catalogue::seed().unwrap(), MADE).unwrap();
        store.merge_prices(&prices(), "test", MADE).unwrap();
        keepdeck_sqlite::copy(&theirs, &ours).unwrap();
        let app = App::start(&ours).await;
        let mut draw = Draw(seed_of_draw.wrapping_mul(0x9e37_79b9_7f4a_7c15), 0.0);
        let mut now = MADE + HOUR;
        for _ in 0..60 {
            now += draw.of(&[250.0, 2_000.0, MINUTE, HOUR, 3.0 * DAY]);
            let (batch, first_seen) = drawn(&mut draw, now);
            store.book(&sent(&batch, first_seen), now).unwrap();
            app.bound(&Session { agent: batch.agent.clone(), id: batch.session.clone() }, first_seen).await;
            app.batch(batch).await;
        }
        println!("draw {seed_of_draw}");
        let but = with_totals(&theirs);
        assert!(!but.iter().any(|session| session.ends_with(CALLS_ONLY)), "{but:?}");
        same_rows(&theirs, &ours, raw_from(now), &but);
        same_figures(&shown(&theirs, now), &rows(&Snapshot::of(app.state().contents().unwrap().clone(), now)), &but);
        let held = app.state().contents().unwrap().clone();
        drop(app);
        assert_eq!(Some(&held), App::start(&ours).await.state().contents(), "draw {seed_of_draw}: memory is what a start reads");
        let conn = Connection::open(&ours).unwrap();
        let sum = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        entries += sum("SELECT SUM(count) FROM bucket");
        from_totals += sum("SELECT COUNT(*) FROM event WHERE event_id LIKE 'tally-%'");
        assert!(sum("SELECT COUNT(*) FROM bucket WHERE tier > 0") > 0, "draw {seed_of_draw} had no long prompt");
    }
    assert!(entries > 1_000 && from_totals > 0, "the batches booked something: {entries} entries, {from_totals} of the last hours from totals");
}

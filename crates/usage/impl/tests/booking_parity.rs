//! The machine on its store against the store that books today: the same
//! batches leave the same rows in both files, and the machine's memory is
//! what a fresh start reads.

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_usage::catalogue::seed;
use keepdeck_usage::domain::booking::Batch;
use keepdeck_usage::domain::bucket::BUCKET_MS;
use keepdeck_usage::domain::key::Key;
use keepdeck_usage::domain::ledger::Session;
use keepdeck_usage::domain::rows::rows;
use keepdeck_usage::model::{CallTokens, Tally, TokenCounts};
use keepdeck_usage::pricing::{Price, PriceRow, Rates, Tier};
use keepdeck_usage::{CallBatch, LedgerRow, UsageCall, UsageStore};
use rusqlite::Connection;
use support::{place, App};

const MINUTE: f64 = 60_000.0;
const HOUR: f64 = 60.0 * MINUTE;
const DAY: f64 = 24.0 * HOUR;
/// When the store was made: later than the shipped price history ends, so
/// that the prices below stay in the journal.
const MADE: f64 = 1_800_000_000_000.0;

/// Numbers in an order that is the same on every run.
struct Draw(u64);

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
            let tally = draw.one_in(3).then_some(Tally { began });
            if tally.is_some() {
                // A total outgrows single calls.
                let more = 1.0 + draw.below(12) as f64;
                for class in [&mut tokens.input, &mut tokens.output, &mut tokens.cache_read, &mut tokens.cache_write, &mut tokens.cache_write_1h] {
                    *class *= more;
                }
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
        agent: draw.of(&["claude", "codex"]).into(),
        session: draw.of(&["s1", "s2", "s3"]).into(),
        place: place(&format!("pane-{}", draw.below(3))),
        captured_at: now,
        calls,
    };
    let first_seen = now - ago(draw);
    (batch, first_seen)
}

/// The rows the page is served, by what they stand for: today's store serves
/// the last hours singly, so its rows are summed by quarter hour. The tokens
/// and counts are compared exactly, money to a millionth of a cent.
fn served(rows: Vec<LedgerRow>) -> BTreeMap<String, (TokenCounts, u32, u32, f64)> {
    let mut sums: BTreeMap<String, (TokenCounts, u32, u32, f64)> = BTreeMap::new();
    for row in rows {
        let quarter = (row.occurred_at / BUCKET_MS).floor();
        let key = format!("{} {} {:?} {quarter}", row.agent, row.session_id, row.model);
        let sum = sums.entry(key).or_default();
        sum.0.add(&row.tokens);
        sum.1 += row.count;
        sum.2 += row.calls;
        sum.3 += row.cost_usd.unwrap_or(0.0);
    }
    sums
}

fn same_figures(today: Vec<LedgerRow>, ours: Vec<LedgerRow>) {
    let (today, ours) = (served(today), served(ours));
    assert_eq!(today.keys().collect::<Vec<_>>(), ours.keys().collect::<Vec<_>>());
    let differ = |(key, was): &(&String, &(TokenCounts, u32, u32, f64))| {
        let is = &ours[*key];
        (&was.0, was.1, was.2) != (&is.0, is.1, is.2) || (was.3 - is.3).abs() > 1e-8
    };
    assert_eq!(today.iter().filter(differ).count(), 0, "of {} quarter hours", today.len());
}

/// Since when single events are kept, at `now`.
fn raw_from(now: f64) -> f64 {
    ((now - 6.0 * HOUR) / BUCKET_MS).floor() * BUCKET_MS
}

/// Of rows that differ it tells how many and where, never what they say: a
/// store may be somebody's own.
fn same_rows(today: &Path, ours: &Path, events: f64) {
    let (today, ours) = (stored(today, events), stored(ours, events));
    for (table, rows) in &today {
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
    let (today, ours) = (dir.path().join("today.sqlite"), dir.path().join("usage.sqlite"));
    for path in [&today, &ours] {
        keepdeck_sqlite::copy(Path::new(&copy), path).unwrap();
    }
    let began = std::time::Instant::now();
    let app = App::start(&ours).await;
    println!("brought over and loaded in {} ms", began.elapsed().as_millis());
    let started = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as f64;
    let mut store = UsageStore::open(&today, started).unwrap();
    store.adopt_seed(&seed().unwrap(), started).unwrap();
    assert_eq!(app.state().status().limited, None);
    same_rows(&today, &ours, 0.0);
    same_figures(store.ledger(started).unwrap().rows, rows(app.state().contents().unwrap()));
    let sessions: Vec<Session> = app.state().contents().unwrap().sessions.keys().cloned().collect();
    let mut draw = Draw(0x9e37_79b9_7f4a_7c15);
    let mut now = started;
    for _ in 0..200 {
        now += draw.of(&[250.0, 2_000.0, MINUTE, HOUR]);
        let (batch, _) = drawn(&mut draw, now);
        let session = &sessions[draw.below(sessions.len() as u64) as usize];
        let batch = Batch { agent: session.agent.clone(), session: session.id.clone(), ..batch };
        let (place, calls) = (batch.place.clone(), batch.calls.clone());
        let sent = CallBatch { agent: session.agent.clone(), session_id: session.id.clone(), first_seen: now, place, calls };
        store.book(&sent, now).unwrap();
        app.batch(batch).await;
    }
    same_rows(&today, &ours, raw_from(now));
    same_figures(store.ledger(now).unwrap().rows, rows(app.state().contents().unwrap()));
}

#[tokio::test(start_paused = true)]
async fn the_same_batches_leave_the_same_rows_as_the_store_that_books_today() {
    let (mut entries, mut from_totals) = (0, 0);
    for seed_of_draw in 1..=20_u64 {
        let dir = tempfile::tempdir().unwrap();
        let (today, ours) = (dir.path().join("today.sqlite"), dir.path().join("usage.sqlite"));
        let mut store = UsageStore::open(&today, MADE).unwrap();
        store.adopt_seed(&seed().unwrap(), MADE).unwrap();
        store.merge_prices(&prices(), "test", MADE).unwrap();
        keepdeck_sqlite::copy(&today, &ours).unwrap();
        let app = App::start(&ours).await;
        let mut draw = Draw(seed_of_draw.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut now = MADE + HOUR;
        for _ in 0..60 {
            now += draw.of(&[250.0, 2_000.0, MINUTE, HOUR, 3.0 * DAY]);
            let (batch, first_seen) = drawn(&mut draw, now);
            let sent = CallBatch {
                agent: batch.agent.clone(),
                session_id: batch.session.clone(),
                first_seen,
                place: batch.place.clone(),
                calls: batch.calls.clone(),
            };
            store.book(&sent, now).unwrap();
            app.bound(&Session { agent: batch.agent.clone(), id: batch.session.clone() }, first_seen).await;
            app.batch(batch).await;
        }
        println!("draw {seed_of_draw}");
        same_rows(&today, &ours, raw_from(now));
        same_figures(store.ledger(now).unwrap().rows, rows(app.state().contents().unwrap()));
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

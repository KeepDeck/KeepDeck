//! The booking rule against the store that books today: the same batches
//! through both leave the same rows. The rule runs on a ledger held in
//! memory, which answers its needs and takes its changes; the store runs on
//! a real file, which is read back as it lies there.

use std::collections::BTreeMap;

use keepdeck_usage::domain::booking::{decide, Batch, Facts, Kept, KnownCall, KnownTotal, Needs, SessionCall, Since, Source, TotalFacts};
use keepdeck_usage::domain::bucket::{Bucket, Slot};
use keepdeck_usage::domain::key::Key;
use keepdeck_usage::model::{CallTokens, Place, Tally};
use keepdeck_usage::pricing::{Journal, Price, PriceRow, Rates, Tier};
use keepdeck_usage::{CallBatch, UsageCall, UsageStore};
use rusqlite::Connection;

const MINUTE: f64 = 60_000.0;
const HOUR: f64 = 60.0 * MINUTE;
const DAY: f64 = 24.0 * HOUR;
/// When the store was made.
const MADE: f64 = 500.0 * DAY;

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

type Session = (String, String);

/// A remembered call: its session, date, model and counts.
type Remembered = (Session, f64, String, keepdeck_usage::model::TokenCounts);

/// A ledger in memory, changed by nothing but the rule's changes.
#[derive(Default)]
struct Memory {
    totals_since: f64,
    first_seen: BTreeMap<Session, f64>,
    calls: BTreeMap<Key, Remembered>,
    totals: BTreeMap<Key, (Session, f64, KnownTotal)>,
    buckets: BTreeMap<(Session, Slot), Bucket>,
    booked_from_totals: usize,
}

impl Memory {
    fn facts(&self, session: &Session, needs: &Needs) -> Facts {
        let call = |key: &Key| {
            let (of, at, model, tokens) = self.calls.get(key)?;
            Some((*key, Kept::Whole(KnownCall { ours: of == session, at: *at, model: Some(model.clone()), tokens: tokens.clone() })))
        };
        let last = |key: &Key| self.totals.get(key).map(|(_, _, last)| last.clone());
        let mut session_calls = Vec::new();
        for need in &needs.totals {
            let from = last(&need.key).map_or(need.from, |last| last.at);
            for (key, (of, at, model, tokens)) in &self.calls {
                if of == session && *model == need.model && *at > from {
                    session_calls.push(SessionCall { key: *key, at: *at, model: model.clone(), tokens: Kept::Whole(tokens.clone()) });
                }
            }
        }
        let total = |key: Key, began: f64| {
            let inherited = self.totals.values().any(|(of, held, _)| of != session && *held == began);
            (key, TotalFacts { last: last(&key).map(Kept::Whole), inherited })
        };
        Facts {
            calls: needs.calls.iter().filter_map(call).collect(),
            totals: needs.totals.iter().map(|need| total(need.key, need.began)).collect(),
            session_calls,
        }
    }

    fn book(&mut self, batch: &Batch, first_seen: f64, journal: &Journal) {
        let session = (batch.agent.clone(), batch.session.clone());
        self.first_seen.entry(session.clone()).or_insert(first_seen);
        let since = Since { first_seen: self.first_seen[&session], totals: self.totals_since };
        let changes = decide(batch, since, &self.facts(&session, &Needs::of(batch)), journal);
        for call in changes.calls {
            self.calls
                .entry(call.key)
                .and_modify(|held| held.3 = call.tokens.clone())
                .or_insert((session.clone(), call.at, call.model, call.tokens));
        }
        for total in changes.totals {
            let last = KnownTotal { at: total.at, tokens: total.tokens };
            self.totals.entry(total.key).and_modify(|held| held.2 = last.clone()).or_insert((session.clone(), total.began, last));
        }
        for entry in changes.entries {
            self.booked_from_totals += usize::from(entry.source == Source::Total);
            let slot = (session.clone(), Slot::of(&entry));
            let bucket = Bucket::with(self.buckets.get(&slot), &entry, &batch.place);
            self.buckets.insert(slot, bucket);
        }
    }

    /// Every row as the store would hold it, one line each.
    fn rows(&self) -> BTreeMap<&'static str, Vec<String>> {
        let json = |value: &dyn erased::Json| value.json();
        let sorted = |mut rows: Vec<String>| {
            rows.sort();
            rows
        };
        let sessions = self.first_seen.iter().map(|((agent, id), seen)| format!("{agent} {id} {seen}")).collect();
        let calls = self.calls.iter().map(|(key, ((agent, id), at, model, tokens))| format!("{key} {agent} {id} {at} {model} {}", json(tokens))).collect();
        let totals = self
            .totals
            .iter()
            .map(|(key, ((agent, id), began, last))| format!("{key} {agent} {id} {began} {} {}", last.at, json(&last.tokens)))
            .collect();
        let buckets = self
            .buckets
            .iter()
            .map(|(((agent, id), slot), b)| {
                format!(
                    "{agent} {id} {} {} [{}] {} {} {} {} {} {} {}",
                    slot.start(), slot.model, slot.mode, slot.tier, json(&b.tokens), b.count, b.calls, b.first_at, b.last_at, json(&b.place)
                )
            })
            .collect();
        BTreeMap::from([("session", sorted(sessions)), ("call", sorted(calls)), ("tally", sorted(totals)), ("bucket", sorted(buckets))])
    }
}

mod erased {
    /// Its text as the store writes it.
    pub trait Json {
        fn json(&self) -> String;
    }

    impl<T: serde::Serialize> Json for T {
        fn json(&self) -> String {
            serde_json::to_string(self).expect("plain data")
        }
    }
}

/// The store's rows, in the words of [`Memory::rows`].
fn stored(path: &std::path::Path) -> BTreeMap<&'static str, Vec<String>> {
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
    BTreeMap::from([
        ("session", all("SELECT agent, session_id, first_seen FROM session", &|r| Ok(format!("{} {} {}", text(r, 0)?, text(r, 1)?, real(r, 2)?)))),
        (
            "call",
            all("SELECT c.key, s.agent, s.session_id, c.at, c.model, c.tokens FROM call c JOIN session s ON s.id = c.session", &|r| {
                Ok(format!("{} {} {} {} {} {}", hex(r.get(0)?), text(r, 1)?, text(r, 2)?, real(r, 3)?, text(r, 4)?, text(r, 5)?))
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

fn place(pane: u64) -> Place {
    Place {
        workspace_id: "ws".into(),
        workspace_name: "Workspace".into(),
        workspace_cwd: "/w".into(),
        pane_id: format!("pane-{pane}"),
        pane_name: "claude".into(),
        worktree: None,
        team: None,
    }
}

/// Two models, one of them dearer past a long prompt.
fn prices() -> Vec<PriceRow> {
    let price = |model: &str, tiers: Vec<Tier>| PriceRow {
        model: model.into(),
        from: 0.0,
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
        place: place(draw.below(3)),
        captured_at: now,
        calls,
    };
    let first_seen = now - ago(draw);
    (batch, first_seen)
}

#[test]
fn the_same_batches_leave_the_same_rows_as_the_store_that_books_today() {
    let (mut entries, mut from_totals) = (0, 0);
    for seed in 1..=60_u64 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.sqlite");
        let mut store = UsageStore::open(&path, MADE).unwrap();
        store.merge_prices(&prices(), "test", MADE).unwrap();
        let mut memory = Memory { totals_since: MADE, ..Memory::default() };
        let mut draw = Draw(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut now = MADE + HOUR;
        for step in 0..60 {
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
            memory.book(&batch, first_seen, store.journal());
            if step % 20 == 19 {
                for (table, rows) in stored(&path) {
                    let decided = &memory.rows()[table];
                    let only = |these: &[String], others: &[String]| these.iter().filter(|row| !others.contains(row)).cloned().collect::<Vec<_>>();
                    let (new, old) = (only(decided, &rows), only(&rows, decided));
                    assert!(new.is_empty() && old.is_empty(), "table {table}, seed {seed}, after batch {step}\nthe rule: {new:#?}\nthe store: {old:#?}");
                }
            }
        }
        entries += memory.buckets.values().map(|bucket| bucket.count).sum::<i64>();
        from_totals += memory.booked_from_totals;
        assert!(memory.buckets.keys().any(|(_, slot)| slot.tier > 0), "seed {seed} drew no long prompt");
    }
    assert!(entries > 3_000 && from_totals > 200, "the batches booked something: {entries} entries, {from_totals} from totals");
}

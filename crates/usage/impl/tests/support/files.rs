//! One store on the disk and the builds that start on it: release 0.38.9's
//! own code, today's, and today's where no good copy can be made.

use std::path::PathBuf;

use keepdeck_usage::domain::ledger::NoBackup;
use keepdeck_usage::model::{CallTokens, TokenCounts};
use keepdeck_usage::UsageCall;
use keepdeck_usage_0_38_9 as older;
use rusqlite::Connection;
use serde_json::json;

use super::{place, session, App};

pub const HOUR: f64 = 3_600_000.0;
pub const MINUTE: f64 = 60_000.0;
pub const DAY: f64 = 24.0 * HOUR;
/// Midnight of the day the session is first seen, at nine, so that every
/// quarter of an hour of it is one of the ledger's. Later than any store here
/// was made, by any clock.
pub const TODAY: f64 = 46_297.0 * DAY;
pub const NINE: f64 = TODAY + 9.0 * HOUR;

pub fn at(hour: f64) -> f64 {
    TODAY + hour * HOUR
}

pub fn spent(id: &str, at: f64, output: f64) -> UsageCall {
    super::call(id, at, CallTokens { output, ..CallTokens::default() })
}

/// The total of the count that began at nine.
pub fn counted(at: f64, output: f64) -> UsageCall {
    super::total(at, NINE, CallTokens { output, ..CallTokens::default() })
}

/// Release 0.38.9, from one start to its end.
pub struct Older(older::UsageStore);

/// What that release booked for a line of a file.
pub struct OldEntry {
    pub at: f64,
    pub of_a_total: bool,
    pub output: f64,
}

impl Older {
    pub fn books(&mut self, session: &str, now: f64, calls: &[UsageCall]) -> Vec<OldEntry> {
        let batch = json!({ "agent": "claude", "sessionId": session, "firstSeen": NINE, "place": place("pane-1"), "calls": calls });
        let rows = self.0.book(&serde_json::from_value(batch).unwrap(), now).unwrap();
        rows.into_iter().map(|row| OldEntry { at: row.occurred_at, of_a_total: row.event_id.starts_with("tally-"), output: row.tokens.output.unwrap_or(0.0) }).collect()
    }
}

/// One store, and who starts on it.
pub struct Files(pub tempfile::TempDir);

impl Files {
    pub fn new() -> Files {
        Files(tempfile::tempdir().unwrap())
    }

    pub fn path(&self) -> PathBuf {
        self.0.path().join("usage.sqlite")
    }

    pub fn sql(&self) -> Connection {
        Connection::open(self.path()).unwrap()
    }

    /// Nothing can be copied to where the copy is built while a folder lies
    /// there: the store stays as it is.
    fn in_the_way(&self) -> [PathBuf; 9] {
        std::array::from_fn(|n| match n {
            0 => self.0.path().join("usage.sqlite.v4.bak.tmp"),
            n => self.0.path().join(format!("usage.sqlite.v4.{}.bak.tmp", n + 1)),
        })
    }

    /// Today's build, with all it needs.
    pub async fn ours(&self) -> App {
        for folder in self.in_the_way() {
            let _ = std::fs::remove_dir(folder);
        }
        let app = App::start(&self.path()).await;
        app.until(|state| state.contents().is_some_and(|contents| contents.agrees())).await;
        assert_eq!(app.state().status().limited, None);
        app.bound(&session("s"), NINE).await;
        app
    }

    /// Today's build where no good copy can be made of a store that lacks
    /// `table`.
    pub async fn limited_without(&self, table: &str) -> App {
        for folder in self.in_the_way() {
            let _ = std::fs::create_dir(folder);
        }
        // A copy kept before would do if the store were the same again.
        let not_as_before = "INSERT INTO meta VALUES ('test.limited', 1) ON CONFLICT(key) DO UPDATE SET value = value + 1";
        self.sql().execute_batch(&format!("DROP TABLE IF EXISTS {table}; {not_as_before}")).unwrap();
        let app = App::start(&self.path()).await;
        assert!(matches!(app.state().status().limited, Some(NoBackup::Refused { .. })), "{:?}", app.state().status());
        app.bound(&session("s"), NINE).await;
        app
    }

    pub async fn limited(&self) -> App {
        self.limited_without("set_aside").await
    }

    /// 0.38.9 starts at `now`, which deletes what is over 90 days old.
    pub fn older_starts(&self, now: f64) -> Older {
        let store = older::UsageStore::open(&self.path(), now).unwrap();
        store.ledger(now).unwrap();
        Older(store)
    }

    /// 0.38.9 starts at `now` and books the batches.
    pub fn older(&self, now: f64, batches: Vec<(&str, Vec<UsageCall>)>) {
        let mut older = self.older_starts(now);
        for (session, calls) in batches {
            older.books(session, now, &calls);
        }
    }

    /// Output tokens booked for the session, read off the file: those that can
    /// be read.
    pub fn booked(&self, session: &str) -> f64 {
        let conn = self.sql();
        let mut rows = conn.prepare("SELECT b.tokens FROM bucket b JOIN session s ON s.id = b.session WHERE s.session_id = ?1").unwrap();
        let rows = rows.query_map([session], |row| row.get::<_, String>(0)).unwrap();
        let output = |tokens: String| serde_json::from_str::<TokenCounts>(&tokens).ok()?.output;
        rows.filter_map(|tokens| output(tokens.unwrap())).sum()
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        let mut values = Vec::new();
        self.sql()
            .prepare("SELECT value FROM meta WHERE key = ?1")
            .unwrap()
            .query_map([key], |row| row.get(0))
            .unwrap()
            .for_each(|value| values.push(value.unwrap()));
        values.pop()
    }

    pub fn count_sum(&self) -> Option<String> {
        self.meta("ledger.count_sum")
    }

    /// Every row that says what was spent.
    pub fn rows(&self) -> Vec<String> {
        let conn = self.sql();
        let mut rows = Vec::new();
        for what in [
            "SELECT 'bucket ' || session || ' ' || start || ' ' || model || ' ' || tokens || ' ' || count || ' ' || calls FROM bucket",
            "SELECT 'call ' || hex(key) || ' ' || at || ' ' || tokens FROM call",
            "SELECT 'tally ' || hex(key) || ' ' || at || ' ' || tokens FROM tally",
        ] {
            rows.extend(conn.prepare(what).unwrap().query_map([], |row| row.get::<_, String>(0)).unwrap().map(Result::unwrap));
        }
        rows.sort();
        rows
    }
}

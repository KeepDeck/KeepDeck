//! Our buckets as the rows release 0.38.9 served. They may prove one thing
//! only, that our buckets and prices are those of 0.38.9, and feed that
//! release's code. Never are they our side of a figure the user sees: that is
//! what the ledger answers. And the calls of a store, whoever made it.

use keepdeck_usage::domain::bucket::{Bucket, Slot};
use keepdeck_usage::domain::ledger::Session;
use keepdeck_usage::domain::snapshot::Snapshot;
use keepdeck_usage::model::{Place as PlaceNow, TokenCounts};
use keepdeck_usage::pricing::{CostBasis, Usage};
use keepdeck_usage_0_38_9::{pricing as older, LedgerRow, Place};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde::Serialize;

/// Every bucket, the one used last at the end.
pub fn rows(snapshot: &Snapshot) -> Vec<LedgerRow> {
    let mut rows: Vec<LedgerRow> = snapshot.buckets().map(|(session, slot, bucket)| row(session, slot, bucket, snapshot)).collect();
    rows.sort_by(|a, b| a.occurred_at.total_cmp(&b.occurred_at));
    rows
}

fn row(session: &Session, slot: &Slot, bucket: &Bucket, snapshot: &Snapshot) -> LedgerRow {
    let priced = snapshot.contents.journal.price(Usage { model: &slot.model, mode: &slot.mode, tier: slot.tier, at: slot.start(), tokens: &bucket.tokens });
    let place: Place = as_then_place(&bucket.place);
    LedgerRow {
        event_id: format!("{} {} {} {} {} {}", session.agent, session.id, slot.quarter, slot.model, slot.mode, slot.tier),
        // Its latest instant, which lies inside the quarter hour: every sum
        // by hour or day finds it where its entries were.
        occurred_at: bucket.last_at,
        captured_at: bucket.last_at,
        agent: session.agent.clone(),
        model: (!slot.model.is_empty()).then(|| slot.model.clone()),
        model_name: priced.name,
        workspace_id: place.workspace_id,
        workspace_name: place.workspace_name,
        workspace_cwd: place.workspace_cwd,
        pane_id: place.pane_id,
        pane_name: place.pane_name,
        root_session_id: session.id.clone(),
        session_id: session.id.clone(),
        worktree: place.worktree,
        team: place.team,
        tokens: as_then(&bucket.tokens),
        cost_usd: priced.cost_usd,
        saved_usd: priced.saved_usd,
        cost_basis: match priced.basis {
            CostBasis::Estimated => older::CostBasis::Estimated,
            CostBasis::Approximate => older::CostBasis::Approximate,
            CostBasis::Unpriced => older::CostBasis::Unpriced,
        },
        count: u32::try_from(bucket.count).unwrap_or(u32::MAX),
        calls: u32::try_from(bucket.calls).unwrap_or(0),
    }
}

/// The keys of a place, as we name them and as 0.38.9 does.
const RENAMED: [(&str, &str); 3] = [("projectId", "workspaceId"), ("projectName", "workspaceName"), ("projectCwd", "workspaceCwd")];

/// A place as 0.38.9 stored it, under our keys: nothing else of the text
/// changes.
pub fn as_now_text(row: &str) -> String {
    RENAMED.iter().fold(row.to_string(), |row, (now, then)| row.replace(&format!("\"{then}\":"), &format!("\"{now}\":")))
}

/// A place as 0.38.9 names it: by workspace what is now a project.
pub fn as_then_place(place: &PlaceNow) -> Place {
    let mut held = serde_json::to_value(place).expect("it is JSON in the store");
    let keys = held.as_object_mut().expect("a place is an object");
    for (now, then) in RENAMED {
        let value = keys.remove(now).expect("every place has it");
        keys.insert(then.into(), value);
    }
    serde_json::from_value(held).expect("0.38.9 reads what the store holds")
}

/// What a store holds, as 0.38.9 reads it there.
fn as_then<T: DeserializeOwned>(held: &impl Serialize) -> T {
    let stored = serde_json::to_value(held).expect("it is JSON in the store");
    serde_json::from_value(stored).expect("0.38.9 reads what the store holds")
}

/// A remembered call, the same of a store of any schema.
pub struct StoredCall {
    pub key: [u8; 16],
    pub session: Session,
    pub at: f64,
    pub model: Option<String>,
    /// None where they cannot be read.
    pub tokens: Option<TokenCounts>,
}

/// In the order of their keys.
pub fn calls(conn: &Connection) -> Vec<StoredCall> {
    let schema: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    let sql = match schema {
        4 => "SELECT c.key, s.agent, s.session_id, c.at, c.model, c.tokens FROM call c JOIN session s ON s.id = c.session ORDER BY c.key",
        _ => {
            "SELECT c.key, s.agent, s.session_id, c.at, m.name, c.input, c.output, c.cache_read, c.cache_write, c.cache_write_1h, c.reasoning, c.total, c.unread
               FROM call c JOIN session s ON s.id = c.session LEFT JOIN call_model m ON m.id = c.model ORDER BY c.key"
        }
    };
    let call = |r: &rusqlite::Row<'_>| {
        let tokens = match schema {
            4 => serde_json::from_str(&r.get::<_, String>(5)?).ok(),
            _ if r.get::<_, Option<String>>(12)?.is_some() => None,
            _ => Some(TokenCounts {
                input: r.get(5)?,
                output: r.get(6)?,
                cache_read: r.get(7)?,
                cache_write: r.get(8)?,
                cache_write_1h: r.get(9)?,
                reasoning: r.get(10)?,
                total: r.get(11)?,
            }),
        };
        Ok(StoredCall { key: r.get(0)?, session: Session { agent: r.get(1)?, id: r.get(2)? }, at: r.get(3)?, model: r.get(4)?, tokens })
    };
    let mut calls = conn.prepare(sql).unwrap();
    let calls = calls.query_map([], call).unwrap().map(Result::unwrap).collect();
    calls
}

/// The same, one line each.
pub fn lines_of_calls(conn: &Connection) -> Vec<String> {
    let line = |StoredCall { key, session, at, model, tokens }: StoredCall| format!("{key:?} {session:?} {at} {model:?} {tokens:?}");
    calls(conn).into_iter().map(line).collect()
}

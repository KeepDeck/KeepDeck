//! Our buckets as the rows release 0.38.9 served. They may prove one thing
//! only, that our buckets and prices are those of 0.38.9, and feed that
//! release's code. Never are they our side of a figure the user sees: that is
//! what the ledger answers.

use keepdeck_usage::domain::bucket::{Bucket, Slot};
use keepdeck_usage::domain::ledger::Session;
use keepdeck_usage::domain::snapshot::Snapshot;
use keepdeck_usage::pricing::{CostBasis, Usage};
use keepdeck_usage_0_38_9::{pricing as older, LedgerRow, Place};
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
    let place: Place = as_then(&bucket.place);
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

/// What a store holds, as 0.38.9 reads it there.
fn as_then<T: DeserializeOwned>(held: &impl Serialize) -> T {
    let stored = serde_json::to_value(held).expect("it is JSON in the store");
    serde_json::from_value(stored).expect("0.38.9 reads what the store holds")
}

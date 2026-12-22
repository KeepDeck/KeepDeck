//! The ledger as the page reads it: one row per bucket, priced from the
//! journal as it is served. Money is never kept.

use super::bucket::{Bucket, Slot};
use super::ledger::{Contents, Session};
use super::model::LedgerRow;
use super::pricing::{Journal, Usage};

/// Every bucket, the one used last at the end.
pub fn rows(contents: &Contents) -> Vec<LedgerRow> {
    let buckets = contents.sessions.iter().flat_map(|(session, spent)| spent.buckets.iter().map(move |bucket| (session, bucket)));
    let mut rows: Vec<LedgerRow> = buckets.map(|(session, (slot, bucket))| row(session, slot, bucket, &contents.journal)).collect();
    rows.sort_by(|a, b| a.occurred_at.total_cmp(&b.occurred_at));
    rows
}

/// The rows of `session` in `slots`, as they are now.
pub fn rows_of(contents: &Contents, session: &Session, slots: &[Slot]) -> Vec<LedgerRow> {
    let Some(spent) = contents.sessions.get(session) else { return Vec::new() };
    let held = slots.iter().filter_map(|slot| spent.buckets.get(slot).map(|bucket| (slot, bucket)));
    held.map(|(slot, bucket)| row(session, slot, bucket, &contents.journal)).collect()
}

/// Its id is the bucket's own: a row of the same id replaces the one before.
fn row(session: &Session, slot: &Slot, bucket: &Bucket, journal: &Journal) -> LedgerRow {
    let usage = Usage { model: &slot.model, mode: &slot.mode, tier: slot.tier, at: slot.start(), tokens: &bucket.tokens };
    let priced = journal.price(usage);
    let place = bucket.place.clone();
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
        tokens: bucket.tokens.clone(),
        cost_usd: priced.cost_usd,
        saved_usd: priced.saved_usd,
        cost_basis: priced.basis,
        count: u32::try_from(bucket.count).unwrap_or(u32::MAX),
        calls: u32::try_from(bucket.calls).unwrap_or(0),
    }
}

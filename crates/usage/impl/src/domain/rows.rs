//! The ledger as the page reads it: one row per bucket, priced from the
//! journal as it is served. Money is never kept.

use std::sync::Arc;

use super::bucket::{Bucket, Slot};
use super::ledger::{Contents, Session, Spent};
use super::model::LedgerRow;
use super::pricing::{Journal, Usage};

/// Every bucket, the one used last at the end.
pub fn rows(contents: &Contents) -> Vec<LedgerRow> {
    let buckets = contents.sessions.iter().flat_map(|(session, spent)| spent.buckets.iter().map(move |bucket| (session, bucket)));
    let mut rows: Vec<LedgerRow> = buckets.map(|(session, (slot, bucket))| row(session, slot, bucket, &contents.journal)).collect();
    rows.sort_by(|a, b| a.occurred_at.total_cmp(&b.occurred_at));
    rows
}

/// The rows a reader of `before` puts in the place of its own, by their ids,
/// to have those of `now`; none when it has to read them all anew: a price
/// changed, or a row is gone.
pub fn changed(before: &Contents, now: &Contents) -> Option<Vec<LedgerRow>> {
    if before.same_rows(now) {
        return Some(Vec::new());
    }
    if !Arc::ptr_eq(&before.journal, &now.journal) && before.journal != now.journal {
        return None;
    }
    let mut rows = Vec::new();
    for (session, held) in &before.sessions {
        let gone = |spent: &Spent| held.buckets.keys().any(|slot| !spent.buckets.contains_key(slot));
        match now.sessions.get(session) {
            Some(spent) if Arc::ptr_eq(held, spent) => {}
            Some(spent) if !gone(spent) => {}
            None if held.buckets.is_empty() => {}
            _ => return None,
        }
    }
    for (session, spent) in &now.sessions {
        let held = before.sessions.get(session);
        if held.is_some_and(|held| Arc::ptr_eq(held, spent)) {
            continue;
        }
        let same = |slot: &Slot, bucket: &Bucket| held.is_some_and(|held| held.buckets.get(slot) == Some(bucket));
        let new = spent.buckets.iter().filter(|(slot, bucket)| !same(slot, bucket));
        rows.extend(new.map(|(slot, bucket)| row(session, slot, bucket, &now.journal)));
    }
    Some(rows)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ledger::Looked;
    use crate::domain::model::{Place, TeamPlace, TokenCounts};
    use crate::domain::pricing::{Price, PriceRow, Rates};
    use std::collections::BTreeMap;

    fn slot(quarter: i64) -> Slot {
        Slot { quarter, model: "anthropic/opus".into(), mode: String::new(), tier: 0 }
    }

    fn bucket(output: f64) -> Bucket {
        let place = Place {
            workspace_id: "ws".into(),
            workspace_name: "Workspace".into(),
            workspace_cwd: "/w".into(),
            pane_id: "pane-1".into(),
            pane_name: "claude".into(),
            worktree: None,
            team: None,
        };
        let tokens = TokenCounts { output: Some(output), ..TokenCounts::default() };
        Bucket { tokens, count: 1, calls: 1, first_at: 1.0, last_at: 1.0, place }
    }

    fn contents(sessions: &[(&str, &[(i64, f64)])]) -> Contents {
        let spent = |buckets: &[(i64, f64)]| Spent {
            first_seen: 0.0,
            newest_call: None,
            buckets: buckets.iter().map(|(quarter, output)| (slot(*quarter), bucket(*output))).collect(),
            accounts: BTreeMap::new(),
        };
        Contents {
            sessions: sessions.iter().map(|(id, buckets)| (Session { agent: "claude".into(), id: (*id).into() }, Arc::new(spent(buckets)))).collect(),
            unreadable: BTreeMap::new(),
            count_sum: None,
            journal: Arc::new(Journal::default()),
            catalogue: Looked::default(),
            totals_since: 0.0,
            per_model_since: None,
            teams_filled: false,
            complete: true,
            held_back: 0,
        }
    }

    /// What a reader that has `before` holds once told of `now`.
    fn after(before: &Contents, now: &Contents) -> BTreeMap<String, LedgerRow> {
        let by_id = |rows: Vec<LedgerRow>| rows.into_iter().map(|row| (row.event_id.clone(), row)).collect::<BTreeMap<_, _>>();
        let mut held = by_id(rows(before));
        held.extend(by_id(changed(before, now).expect("no need to read it all")));
        assert_eq!(held, by_id(rows(now)));
        held
    }

    #[test]
    fn a_row_says_whose_team_its_bucket_was_on_and_that_it_was_on_none() {
        let placed = |team: Option<TeamPlace>| {
            let mut bucket = bucket(1.0);
            bucket.place.team = team;
            let stored = serde_json::to_value(&bucket.place).unwrap();
            let read: Place = serde_json::from_value(stored.clone()).unwrap();
            assert_eq!(read, bucket.place);
            let session = Session { agent: "claude".into(), id: "s".into() };
            let told = serde_json::to_value(row(&session, &slot(1), &bucket, &Journal::default())).unwrap();
            assert_eq!(told.get("team"), stored.get("team"));
            stored.get("team").cloned()
        };
        assert_eq!(placed(Some(TeamPlace::None)), Some(serde_json::json!({ "kind": "none" })));
        let member = TeamPlace::Member { id: "team-1".into(), name: "statistics".into(), role: "lead".into(), inferred: None };
        assert_eq!(placed(Some(member)), Some(serde_json::json!({ "kind": "member", "id": "team-1", "name": "statistics", "role": "lead" })));
        assert_eq!(placed(None), None, "from before teams were recorded, which is not the same as none");
    }

    #[test]
    fn a_booking_changes_only_the_rows_it_touched() {
        let before = contents(&[("s", &[(1, 5.0), (2, 7.0)]), ("t", &[(1, 1.0)])]);
        let now = contents(&[("s", &[(1, 5.0), (2, 9.0), (3, 1.0)]), ("t", &[(1, 1.0)]), ("u", &[(3, 2.0)]), ("v", &[])]);
        assert_eq!(changed(&before, &now).unwrap().len(), 3);
        assert_eq!(after(&before, &now).len(), 5);
        assert_eq!(changed(&now, &now), Some(vec![]));
    }

    #[test]
    fn a_reader_reads_all_of_it_again_when_a_row_is_gone_or_a_price_changed() {
        let before = contents(&[("s", &[(1, 5.0), (2, 7.0)]), ("t", &[(1, 1.0)])]);
        assert_eq!(changed(&before, &contents(&[("s", &[(1, 5.0)]), ("t", &[(1, 1.0)])])), None, "a bucket set aside");
        assert_eq!(changed(&before, &contents(&[("s", &[(1, 5.0), (2, 7.0)])])), None, "another store in its place");
        let rates = Rates { input: 1.0, output: 2.0, cache_read: None, cache_write: None, cache_write_1h: None };
        let price = PriceRow { model: "anthropic/opus".into(), from: 0.0, name: None, price: Price { rates, tiers: Vec::new(), modes: BTreeMap::new() } };
        let now = Contents { journal: Arc::new(before.journal.with(&[price])), ..before.clone() };
        assert_eq!(changed(&before, &now), None);
    }
}

//! The ledger as the page reads it: one row per bucket, priced from the
//! journal as it is served. Money is never kept.

use std::sync::Arc;

use super::bucket::{Bucket, Slot};
use super::ledger::{Session, Spent};
use super::model::{LedgerRow, TokenKind, TOKEN_KINDS};
use super::pricing::Usage;
use super::snapshot::Snapshot;

/// Every bucket, the one used last at the end.
pub fn rows(snapshot: &Snapshot) -> Vec<LedgerRow> {
    let mut rows: Vec<LedgerRow> = snapshot.buckets().map(|(session, slot, bucket)| row(session, slot, bucket, snapshot)).collect();
    rows.sort_by(|a, b| a.occurred_at.total_cmp(&b.occurred_at));
    rows
}

/// The rows a reader of `before` puts in the place of its own, by their ids,
/// to have those of `now`; none when it has to read them all anew: a price
/// changed, a row is gone, a figure fell or was put right, or an old number's
/// workspaces are told apart otherwise.
pub fn changed(earlier: &Snapshot, later: &Snapshot) -> Option<Vec<LedgerRow>> {
    let (before, now) = (&earlier.contents, &later.contents);
    if before.same_rows(now) {
        return Some(Vec::new());
    }
    if !Arc::ptr_eq(&before.journal, &now.journal) && before.journal != now.journal {
        return None;
    }
    if !earlier.workspaces.tell_apart_as(&later.workspaces) {
        return None;
    }
    // A booking in the same bucket would hide what was put back.
    if before.corrections != now.corrections {
        return None;
    }
    let mut rows = Vec::new();
    for (session, held) in &before.sessions {
        let gone_or_corrected = |spent: &Spent| held.buckets.iter().any(|(slot, held)| spent.buckets.get(slot).is_none_or(|now| corrected(held, now)));
        match now.sessions.get(session) {
            Some(spent) if Arc::ptr_eq(held, spent) => {}
            Some(spent) if !gone_or_corrected(spent) => {}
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
        rows.extend(new.map(|(slot, bucket)| row(session, slot, bucket, later)));
    }
    Some(rows)
}

/// Whether more than bookings changed the bucket: each raises its count, and
/// none lowers a figure. What a reader adds up as it goes is wrong then.
fn corrected(before: &Bucket, now: &Bucket) -> bool {
    let fell = |kind: &TokenKind| now.tokens.get(*kind).unwrap_or(0.0) < before.tokens.get(*kind).unwrap_or(0.0);
    (before.count == now.count && before.tokens != now.tokens) || TOKEN_KINDS.iter().any(fell)
}

/// Its id is the bucket's own: a row of the same id replaces the one before.
fn row(session: &Session, slot: &Slot, bucket: &Bucket, snapshot: &Snapshot) -> LedgerRow {
    let usage = Usage { model: &slot.model, mode: &slot.mode, tier: slot.tier, at: slot.start(), tokens: &bucket.tokens };
    let priced = snapshot.contents.journal.price(usage);
    let workspace_identity = snapshot.workspaces.identity(&bucket.place, bucket.last_at);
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
        workspace_identity,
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
    use crate::domain::ledger::{Contents, Looked};
    use crate::domain::model::{Place, TeamPlace, TokenCounts};
    use crate::domain::places::Identity;
    use crate::domain::pricing::{Journal, Price, PriceRow, Rates};
    use crate::domain::repair::decided::{Correction, Decision};
    use crate::domain::repair::{Line, Run};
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
        // Every booking raises the count.
        Bucket { tokens, count: output as i64, calls: 1, first_at: 1.0, last_at: 1.0, place }
    }

    fn snapshot(sessions: &[(&str, &[(i64, f64)])]) -> Snapshot {
        let spent = |buckets: &[(i64, f64)]| Spent {
            first_seen: 0.0,
            newest_call: None,
            buckets: buckets.iter().map(|(quarter, output)| (slot(*quarter), bucket(*output))).collect(),
            accounts: BTreeMap::new(),
        };
        let contents = Contents {
            sessions: sessions.iter().map(|(id, buckets)| (Session { agent: "claude".into(), id: (*id).into() }, Arc::new(spent(buckets)))).collect(),
            unreadable: BTreeMap::new(),
            count_sum: None,
            journal: Arc::new(Journal::default()),
            catalogue: Looked::default(),
            totals_since: 0.0,
            per_model_since: None,
            teams_filled: false,
            corrections: BTreeMap::new(),
            complete: true,
            held_back: 0,
            unread_decision: 0,
        };
        Snapshot::of(contents, 0.0)
    }

    /// What a reader that has `before` holds once told of `now`.
    fn after(before: &Snapshot, now: &Snapshot) -> BTreeMap<String, LedgerRow> {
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
            let told = serde_json::to_value(row(&session, &slot(1), &bucket, &snapshot(&[]))).unwrap();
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
        let before = snapshot(&[("s", &[(1, 5.0), (2, 7.0)]), ("t", &[(1, 1.0)])]);
        let now = snapshot(&[("s", &[(1, 5.0), (2, 9.0), (3, 1.0)]), ("t", &[(1, 1.0)]), ("u", &[(3, 2.0)]), ("v", &[])]);
        assert_eq!(changed(&before, &now).unwrap().len(), 3);
        assert_eq!(after(&before, &now).len(), 5);
        assert_eq!(changed(&now, &now), Some(vec![]));
    }

    #[test]
    fn a_reader_reads_all_of_it_again_when_a_row_is_gone_or_a_price_changed() {
        let before = snapshot(&[("s", &[(1, 5.0), (2, 7.0)]), ("t", &[(1, 1.0)])]);
        assert_eq!(changed(&before, &snapshot(&[("s", &[(1, 5.0)]), ("t", &[(1, 1.0)])])), None, "a bucket set aside");
        assert_eq!(changed(&before, &snapshot(&[("s", &[(1, 5.0), (2, 7.0)])])), None, "another store in its place");
        let rates = Rates { input: 1.0, output: 2.0, cache_read: None, cache_write: None, cache_write_1h: None };
        let price = PriceRow { model: "anthropic/opus".into(), from: 0.0, name: None, price: Price { rates, tiers: Vec::new(), modes: BTreeMap::new() } };
        let journal = Arc::new(before.contents.journal.with(&[price]));
        let now = Snapshot::of(Contents { journal, ..before.contents.clone() }, 0.0);
        assert_eq!(changed(&before, &now), None);
    }

    /// A booking can land in the bucket between two readings: then the count
    /// alone does not tell.
    #[test]
    fn a_reader_reads_all_of_it_again_when_a_figure_was_put_right() {
        let with = |tokens: TokenCounts, count: i64| {
            let mut contents = snapshot(&[("s", &[(1, 5.0)])]).contents;
            let spent = contents.sessions.values_mut().next().map(Arc::make_mut).unwrap();
            spent.buckets.insert(slot(1), Bucket { tokens, count, ..bucket(5.0) });
            Snapshot::of(contents, 0.0)
        };
        let of = |output: f64, input: f64| TokenCounts { output: Some(output), input: Some(input), ..TokenCounts::default() };
        let before = with(of(100.0, 10.0), 3);
        for (now, why) in [
            (with(of(70.0, 10.0), 3), "taken out"),
            (with(of(130.0, 10.0), 3), "put back"),
            (with(of(110.0, 9.0), 4), "taken out, and more booked than that in another kind"),
            (with(TokenCounts { output: Some(110.0), ..TokenCounts::default() }, 4), "all of a kind"),
        ] {
            assert_eq!(changed(&before, &now), None, "{why}");
        }
        let booked = with(of(130.0, 10.0), 4);
        assert_eq!(changed(&before, &booked).unwrap().len(), 1, "only booked");
        let line = Line { model: slot(1).model, quarter: 1, tokens: of(30.0, 0.0), run: Run { first_at: 0.0, last_at: 0.0, calls: 1 } };
        let undone = Correction { session: before.contents.sessions.keys().next().unwrap().clone(), line, decision: Decision::Undone };
        let put_back = Snapshot::of(Contents { corrections: BTreeMap::from([(1, undone)]), ..booked.contents }, 0.0);
        assert_eq!(changed(&before, &put_back), None, "put back, and booked since");
    }

    /// A row booked late, from while numbers were used again, can say that
    /// what was the workspace's own is an earlier one's.
    #[test]
    fn a_row_says_whose_workspace_it_was_and_all_do_again_when_that_changes() {
        let named = |name: &str, last_at: f64| {
            let bucket = bucket(1.0);
            Bucket { last_at, place: Place { workspace_id: "ws-3".into(), workspace_name: name.into(), ..bucket.place.clone() }, ..bucket }
        };
        let with = |buckets: &[Bucket]| {
            let mut contents = snapshot(&[("s", &[])]).contents;
            let spent = contents.sessions.values_mut().next().map(Arc::make_mut).unwrap();
            spent.buckets = buckets.iter().enumerate().map(|(at, bucket)| (slot(at as i64), bucket.clone())).collect();
            Snapshot::of(contents, 0.0)
        };
        let number = Identity::Number { id: "ws-3".into(), folder: "/w".into() };
        let before = with(&[named("A", 1.0)]);
        assert_eq!(rows(&before)[0].workspace_identity, number);
        let again = with(&[named("A", 1.0), named("A", 2.0)]);
        assert_eq!(changed(&before, &again).unwrap().len(), 1);
        let renamed = with(&[named("A", 1.0), named("B", 2.0)]);
        assert_eq!(changed(&before, &renamed), None);
        let earlier = Identity::Earlier { id: "ws-3".into(), folder: "/w".into(), name: "A".into() };
        assert_eq!(rows(&renamed).into_iter().map(|row| row.workspace_identity).collect::<Vec<_>>(), [earlier, number]);
    }
}

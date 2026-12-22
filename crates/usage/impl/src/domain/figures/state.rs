//! The ledger's rows as the figures count them.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::sums::{Cost, Entry, Model};
use crate::domain::model::Classes;
use crate::domain::models;
use crate::domain::places::{Identity, Workspaces};
use crate::domain::pricing::{CostBasis, Usage};
use crate::domain::snapshot::Snapshot;

/// One state of the ledger, as the figures are worked out from it.
#[derive(Clone, Debug)]
pub struct Figures {
    /// The one used last at the end.
    pub rows: Vec<Entry>,
    /// Of all these rows.
    pub workspaces: Workspaces,
    /// Higher in every later state.
    pub rev: u64,
    pub held_back: u64,
}

impl Figures {
    pub fn of(snapshot: &Snapshot, rev: u64) -> Figures {
        let Snapshot { contents, workspaces } = snapshot;
        // A workspace has thousands of rows, and one identity.
        let shared: Vec<Arc<Identity>> = workspaces.known().keys().cloned().map(Arc::new).collect();
        // Which model a key means is looked up in all the makers' lists, so
        // once for each.
        let mut keys: BTreeMap<&str, Option<Arc<models::Key>>> = BTreeMap::new();
        let mut rows = Vec::new();
        for (session, spent) in &contents.sessions {
            let session = Arc::new(session.clone());
            for (slot, bucket) in &spent.buckets {
                let usage = Usage { model: &slot.model, mode: &slot.mode, tier: slot.tier, at: slot.start(), tokens: &bucket.tokens };
                let priced = contents.journal.price(usage);
                let key = keys.entry(&slot.model).or_insert_with(|| models::key(&slot.model, slot.start(), &contents.journal).map(Arc::new));
                let identity = workspaces.identity(&bucket.place, bucket.last_at);
                let workspace = match shared.binary_search_by(|known| (**known).cmp(&identity)) {
                    Ok(at) => Arc::clone(&shared[at]),
                    Err(_) => Arc::new(identity),
                };
                rows.push(Entry {
                    // Its last call lies inside its quarter hour, and so in
                    // the hour and the day all of them happened in.
                    at: bucket.last_at as i64,
                    session: Arc::clone(&session),
                    model: key.clone().map(|key| Model { key, name: models::name(&slot.model, priced.name, &contents.journal) }),
                    workspace,
                    tokens: Classes::from(&bucket.tokens),
                    cost: priced.costs.map(|classes| Cost {
                        classes,
                        saved: priced.saved_usd.unwrap_or(0.0),
                        approximate: priced.basis == CostBasis::Approximate,
                    }),
                });
            }
        }
        rows.sort_by_key(|row| row.at);
        Figures { rows, workspaces: workspaces.clone(), rev, held_back: contents.held_back }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::model;
    use super::*;
    use crate::domain::ledger::disk::{call, place, session, Disk, MADE, MINUTE};
    use crate::domain::ledger::Contents;
    use crate::domain::model::{CallTokens, UsageCall};
    use crate::domain::pricing::{Journal, Price, PriceRow, Rates};

    const AT: f64 = MADE + 10.0 * MINUTE;

    fn figures(disk: &Disk) -> Figures {
        Figures::of(&Snapshot::of(disk.contents(), AT), 3)
    }

    /// Its maker wants a dollar for a million fresh tokens and half of one for
    /// those read from the cache, and says nothing of what it writes there.
    fn priced(disk: &mut Disk) {
        let rates = Rates { input: 1.0, output: 2.0, cache_read: Some(0.5), cache_write: None, cache_write_1h: None };
        let price = Price { rates, tiers: Vec::new(), modes: BTreeMap::new() };
        let row = PriceRow { model: "anthropic/opus".into(), from: 0.0, name: Some("Opus".into()), price };
        disk.journal = Journal::new([row], vec!["anthropic".into()], BTreeMap::new());
    }

    #[test]
    fn a_bucket_is_a_row_at_the_time_of_its_last_call_with_its_cost() {
        let mut disk = Disk::default();
        let tokens = CallTokens { input: 3e6, cache_read: 4e6, ..CallTokens::default() };
        disk.book("s", AT, vec![UsageCall { tokens, ..call("a", AT, 0.0) }, call("b", AT + 1_000.0, 1e6)]);
        priced(&mut disk);
        let figures = figures(&disk);
        let [row] = &figures.rows[..] else { panic!("{:?}", figures.rows) };
        assert_eq!((row.at, &*row.session, figures.rev), (AT as i64 + 1_000, &session("s"), 3));
        assert_eq!(row.model, Some(model("anthropic", "anthropic/opus", Some("Opus"))));
        let classes = Classes { input: 3.0, output: 2.0, cache_writes: 0.0, cache_reads: 2.0 };
        assert_eq!(row.cost, Some(Cost { classes, saved: 2.0, approximate: false }));
        assert_eq!(*row.workspace, Identity::Token { id: place().workspace_id });
    }

    #[test]
    fn a_price_that_is_not_stated_makes_a_cost_approximate_and_one_not_known_makes_none() {
        let mut disk = Disk::default();
        let tokens = CallTokens { cache_write: 2e6, ..CallTokens::default() };
        disk.book("s", AT, vec![UsageCall { tokens, ..call("a", AT, 0.0) }]);
        assert_eq!(figures(&disk).rows[0].cost, None);
        priced(&mut disk);
        let cost = figures(&disk).rows[0].cost.expect("it has a price now");
        assert_eq!((cost.classes.cache_writes, cost.approximate), (2.0, true), "at the rate of fresh input");
    }

    #[test]
    fn a_row_knows_its_model_however_that_was_booked() {
        let mut disk = Disk::default();
        let of = |id: &str, provider: &str, model: &str| UsageCall { provider: provider.into(), model: model.into(), ..call(id, AT, 1.0) };
        disk.book("s", AT, vec![of("a", "kimi-code", "new"), of("b", "kimi-code", "kimi-code/new"), of("c", "anthropic", "")]);
        let models: Vec<Option<Model>> = figures(&disk).rows.into_iter().map(|row| row.model).collect();
        assert_eq!(models.iter().filter(|held| **held == Some(model("kimi-code", "new", None))).count(), 2);
        assert_eq!(models.iter().filter(|held| held.is_none()).count(), 1, "a provider alone names no model");
        assert_eq!(models.len(), 3);
    }

    #[test]
    fn rows_come_in_the_order_they_happened_and_share_their_workspace() {
        let mut disk = Disk::default();
        for (id, at) in [("a", 40.0), ("b", 20.0), ("c", 60.0)] {
            disk.book(id, AT, vec![call(id, MADE + at * MINUTE, 1.0)]);
        }
        let rows = figures(&disk).rows;
        assert_eq!(rows.iter().map(|row| row.session.id.as_str()).collect::<Vec<_>>(), ["b", "a", "c"]);
        assert!(rows.iter().all(|row| Arc::ptr_eq(&row.workspace, &rows[0].workspace)));
        let contents: Contents = disk.contents();
        assert!(Snapshot::of(contents.clone(), AT).tells(&contents));
    }
}

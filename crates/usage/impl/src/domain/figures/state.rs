//! The ledger's rows as the figures count them.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::sums::{Cost, Entry, Model, Pane};
use super::teams::Team;
use crate::domain::model::{Classes, Place};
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
    pub held_back: u64,
    /// Since when usage is booked per model, unix ms; none when it always was.
    pub per_model_since: Option<i64>,
}

impl Figures {
    pub fn of(snapshot: &Snapshot) -> Figures {
        let Snapshot { contents, workspaces } = snapshot;
        // A workspace has thousands of rows, and one identity.
        let shared: Vec<Arc<Identity>> = workspaces.known().keys().cloned().map(Arc::new).collect();
        // Which model a key means is looked up in all the makers' lists, so
        // once for each.
        let mut keys: BTreeMap<&str, Option<Arc<models::Key>>> = BTreeMap::new();
        let mut rows = Vec::new();
        for (session, spent) in &contents.sessions {
            let session = Arc::new(session.clone());
            // Most of a session happens in one pane.
            let mut before: Option<(&Place, Arc<Pane>)> = None;
            for (slot, bucket) in &spent.buckets {
                let usage = Usage { model: &slot.model, mode: &slot.mode, tier: slot.tier, at: slot.start(), tokens: &bucket.tokens };
                let priced = contents.journal.price(usage);
                let key = keys.entry(&slot.model).or_insert_with(|| models::key(&slot.model, slot.start(), &contents.journal).map(Arc::new));
                let identity = workspaces.identity(&bucket.place, bucket.last_at);
                let workspace = match shared.binary_search_by(|known| (**known).cmp(&identity)) {
                    Ok(at) => Arc::clone(&shared[at]),
                    Err(_) => Arc::new(identity),
                };
                let place = &bucket.place;
                let pane = match before {
                    Some((held, pane)) if held.team == place.team && held.pane_name == place.pane_name => pane,
                    _ => Arc::new(Pane { name: place.pane_name.clone(), team: Team::of(place.team.as_ref()) }),
                };
                before = Some((place, Arc::clone(&pane)));
                rows.push(Entry {
                    // Its last call lies inside its quarter hour, and so in
                    // the hour and the day all of them happened in.
                    at: bucket.last_at as i64,
                    session: Arc::clone(&session),
                    model: key.clone().map(|key| Model { key, name: models::name(&slot.model, priced.name, &contents.journal) }),
                    workspace,
                    pane,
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
        Figures {
            rows,
            workspaces: workspaces.clone(),
            held_back: contents.held_back,
            per_model_since: contents.per_model_since.map(|since| since as i64),
        }
    }
}

#[cfg(test)]
pub mod fixtures {
    use super::*;

    /// Of a ledger that has two entries set aside; its workspaces are called
    /// by their ids.
    pub fn figures(mut rows: Vec<Entry>) -> Figures {
        rows.sort_by_key(|row| row.at);
        let place = |row: &Entry| {
            let Identity::Token { id } = &*row.workspace else { panic!("not a token") };
            let (workspace_name, workspace_cwd) = (format!("{id} by name"), "/r".to_string());
            Place { workspace_id: id.clone(), workspace_name, workspace_cwd, pane_id: "p".into(), pane_name: "claude".into(), worktree: None, team: None }
        };
        let places: Vec<(Place, f64)> = rows.iter().map(|row| (place(row), row.at as f64)).collect();
        let workspaces = Workspaces::of(places.iter().map(|(place, at)| (place, *at)), 0.0, f64::MAX);
        Figures { rows, workspaces, held_back: 2, per_model_since: None }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::model;
    use super::*;
    use crate::domain::ledger::disk::{call, place, session, Disk, MADE, MINUTE};
    use crate::domain::ledger::Contents;
    use crate::domain::model::{CallTokens, TeamPlace, UsageCall};
    use crate::domain::pricing::{Journal, Price, PriceRow, Rates};

    const AT: f64 = MADE + 10.0 * MINUTE;

    fn figures(disk: &Disk) -> Figures {
        Figures::of(&Snapshot::of(disk.contents(), AT))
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
        assert_eq!((row.at, &*row.session), (AT as i64 + 1_000, &session("s")));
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
    fn a_row_says_the_name_and_the_team_its_pane_had_then() {
        let mut disk = Disk::default();
        let team = |name: &str| Some(TeamPlace::Member { id: "t".into(), name: name.into(), role: "lead".into(), inferred: None });
        let then = [("first", None), ("second", None), ("second", team("api")), ("second", team("web")), ("second", team("web"))];
        for hour in 1..=then.len() {
            let at = MADE + hour as f64 * 60.0 * MINUTE;
            disk.book("s", at, vec![call(&format!("{hour}"), at, 1.0)]);
        }
        // Its buckets lie in the order of their hours.
        assert_eq!(disk.buckets.len(), then.len());
        for (bucket, (name, team)) in disk.buckets.values_mut().zip(then) {
            bucket.place = Place { pane_name: name.into(), team, ..place() };
        }
        let rows = figures(&disk).rows;
        let recorded = |name: &str| Team::Recorded { id: "t".into(), name: name.into() };
        let panes: Vec<(&str, Team)> = rows.iter().map(|row| (row.pane.name.as_str(), row.pane.team.clone())).collect();
        let expected = [("first", Team::Unknown), ("second", Team::Unknown), ("second", recorded("api")), ("second", recorded("web")), ("second", recorded("web"))];
        assert_eq!(panes, expected);
        assert!(Arc::ptr_eq(&rows[3].pane, &rows[4].pane), "one pane that stayed as it was is held once");
    }

    /// A number was given again under another name while that was still done:
    /// what was used before is an earlier workspace's. Later on a new name is
    /// the same workspace renamed.
    #[test]
    fn a_row_says_whose_workspace_it_was_when_it_happened() {
        let mut disk = Disk::default();
        let then = [("A", MADE + 60.0 * MINUTE), ("B", MADE + 120.0 * MINUTE), ("C", 1_800_000_000_000.0)];
        for (hour, _) in then.iter().enumerate() {
            let at = MADE + (hour + 1) as f64 * 60.0 * MINUTE;
            disk.book("s", at, vec![call(&format!("{hour}"), at, 1.0)]);
        }
        assert_eq!(disk.buckets.len(), then.len());
        for (bucket, (name, at)) in disk.buckets.values_mut().zip(then) {
            bucket.last_at = at;
            bucket.place = Place { workspace_id: "ws-3".into(), workspace_cwd: "/w".into(), workspace_name: name.into(), ..place() };
        }
        let workspaces: Vec<Identity> = figures(&disk).rows.iter().map(|row| (*row.workspace).clone()).collect();
        let (id, folder) = ("ws-3".to_string(), "/w".to_string());
        let number = Identity::Number { id: id.clone(), folder: folder.clone() };
        assert_eq!(workspaces, [Identity::Earlier { id, folder, name: "A".into() }, number.clone(), number]);
    }

    #[test]
    fn it_says_since_when_usage_is_booked_per_model() {
        let since = |per_model_since| {
            let contents = Contents { per_model_since, ..Disk::default().contents() };
            Figures::of(&Snapshot::of(contents, AT)).per_model_since
        };
        assert_eq!((since(Some(MADE)), since(None)), (Some(MADE as i64), None));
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

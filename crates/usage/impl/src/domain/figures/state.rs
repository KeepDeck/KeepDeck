//! The ledger's rows as the figures count them.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::index::Change;
use super::rows::{Rows, Source};
use super::sums::{Cost, Entry, Model, Pane};
use super::teams::Team;
use crate::domain::bucket::{Bucket, Slot};
use crate::domain::ledger::Session;
use crate::domain::model::Classes;
use crate::domain::models;
use crate::domain::places::{Identity, Workspaces};
use crate::domain::pricing::{Journal, Usage};
use crate::domain::snapshot::Snapshot;

/// One state of the ledger, as the figures are worked out from it.
#[derive(Clone, Debug)]
pub struct Figures {
    pub(in crate::domain) rows: Rows,
    pub workspaces: Workspaces,
    pub held_back: u64,
}

impl Figures {
    pub fn of(snapshot: &Snapshot) -> Figures {
        let contents = &snapshot.contents;
        let places = || snapshot.buckets().map(|(_, _, bucket)| (&bucket.place, bucket.last_at));
        let workspaces = Workspaces::of(places, contents.totals_since, snapshot.now);
        let mut figures = Figures { rows: Rows::default(), workspaces, held_back: contents.held_back };
        let mut identities = BTreeSet::<Arc<Identity>>::new();
        let mut entries = Vec::new();
        for (session, spent) in &contents.sessions {
            let session = Arc::new(session.clone());
            let mut pane = None;
            for (slot, bucket) in &spent.buckets {
                let source = Arc::new(Source { session: session.clone(), slot: slot.clone() });
                let identity = figures.workspaces.identity(&bucket.place, bucket.last_at);
                let workspace = match identities.get(&identity) {
                    Some(shared) => shared.clone(),
                    None => {
                        let shared = Arc::new(identity);
                        identities.insert(shared.clone());
                        shared
                    }
                };
                let row = figures.entry(&source, bucket, &contents.journal, &mut pane, workspace);
                entries.push((source, bucket.first_at, row));
            }
        }
        figures.rows.build(entries);
        figures
    }

    /// Reuse only a continuous history. A price change can change the price
    /// and model of every row. A new owner of an old number can move rows
    /// between workspaces without a change to the buckets themselves.
    pub(crate) fn updated(&self, before: &Snapshot, snapshot: &Snapshot) -> Option<Figures> {
        let (old, new) = (&before.contents, &snapshot.contents);
        if !Arc::ptr_eq(&old.journal, &new.journal) {
            return None;
        }
        self.revised(before, snapshot, new.changes_since(old)?)
    }

    fn revised(&self, before: &Snapshot, snapshot: &Snapshot, slots: Vec<(Session, Slot)>) -> Option<Figures> {
        let (old, new) = (&before.contents, &snapshot.contents);
        let mut changes = Vec::new();
        for (session, slot) in slots {
            let previous = old.sessions.get(&session).and_then(|spent| spent.buckets.get(&slot));
            let current = new.sessions.get(&session).and_then(|spent| spent.buckets.get(&slot));
            let source = Arc::new(Source { session: Arc::new(session), slot });
            if let Some(bucket) = previous {
                changes.push((Change::Remove, source.clone(), bucket));
            }
            if let Some(bucket) = current {
                changes.push((Change::Add, source, bucket));
            } else if self.rows.models.get(&source.slot.model).is_some_and(|(first, _)| *first == source) {
                // A deleted first row leaves the model's next source unknown.
                return None;
            }
        }
        let places = changes.iter().map(|(change, _, bucket)| (*change, &bucket.place, bucket.last_at));
        let workspaces = self.workspaces.updated(places, new.totals_since, snapshot.now)?;
        let mut figures = Figures { rows: self.rows.clone(), workspaces, held_back: new.held_back };
        let mut pane = None;
        for (change, source, bucket) in changes {
            match change {
                Change::Remove => figures.rows.remove(source, bucket.last_at as i64)?,
                Change::Add => {
                    // A late first source can re-key other rows of the model.
                    let model = &source.slot.model;
                    let previous = self.rows.models.get(model);
                    let workspace = figures.rows.shared(figures.workspaces.identity(&bucket.place, bucket.last_at));
                    let row = figures.entry(&source, bucket, &new.journal, &mut pane, workspace);
                    figures.rows.insert(source.clone(), bucket.first_at, row);
                    if let Some((_, key)) = previous {
                        if figures.rows.models.get(model)?.1 != *key {
                            return None;
                        }
                    }
                }
            }
        }
        Some(figures)
    }

    fn entry(
        &mut self,
        source: &Arc<Source>,
        bucket: &Bucket,
        journal: &Journal,
        previous: &mut Option<Arc<Pane>>,
        workspace: Arc<Identity>,
    ) -> Arc<Entry> {
        let slot = &source.slot;
        // The first (session, slot) in ledger order chooses the model key.
        let key = match self.rows.models.get(&slot.model) {
            Some((first, key)) if first <= source => key.clone(),
            _ => {
                let key = models::key(&slot.model, slot.start(), journal).map(Arc::new);
                self.rows.models.insert_mut(slot.model.clone(), (source.clone(), key.clone()));
                key
            }
        };
        let usage = Usage { model: &slot.model, mode: &slot.mode, tier: slot.tier, at: slot.start(), tokens: &bucket.tokens };
        let priced = journal.price(usage);
        let place = &bucket.place;
        let team = Team::of(place.team.as_ref());
        let pane = match previous {
            Some(pane) if pane.team == team && pane.name == place.pane_name => pane.clone(),
            _ => Arc::new(Pane { name: place.pane_name.clone(), team }),
        };
        *previous = Some(pane.clone());
        Arc::new(Entry {
            at: bucket.last_at as i64,
            session: source.session.clone(),
            model: key.map(|key| Model { key, name: models::name(&slot.model, priced.name, journal) }),
            workspace,
            pane,
            tokens: Classes::from(&bucket.tokens),
            cost: priced.costs.map(|classes| Cost { classes, saved: priced.saved_usd.unwrap_or(0.0) }),
        })
    }
}

#[cfg(test)]
pub mod fixtures {
    use super::*;
    use crate::domain::model::Place;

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
        let workspaces = Workspaces::of(|| places.iter().map(|(place, at)| (place, *at)), 0.0, f64::MAX);
        let mut indexed = Rows::default();
        for (i, row) in rows.into_iter().enumerate() {
            let slot = Slot { quarter: i as i64, model: String::new(), mode: String::new(), tier: 0 };
            let key = Arc::new(Source { session: row.session.clone(), slot });
            indexed.insert(key, row.at as f64, Arc::new(row));
        }
        Figures { rows: indexed, workspaces, held_back: 2 }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::model;
    use super::*;
    use crate::domain::ledger::disk::{call, place, session, Disk, MADE, MINUTE};
    use crate::domain::ledger::Contents;
    use crate::domain::model::{CallTokens, Place, TeamPlace, UsageCall};
    use crate::domain::pricing::{Price, PriceRow, Rates};
    use std::collections::BTreeMap;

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
        assert_eq!(figures.rows.all.size(), 1);
        let row = figures.rows.first().unwrap();
        assert_eq!((row.at, &*row.session), (AT as i64 + 1_000, &session("s")));
        assert_eq!(row.model, Some(model("anthropic", "anthropic/opus", Some("Opus"))));
        let classes = Classes { input: 3.0, output: 2.0, cache_writes: 0.0, cache_reads: 2.0 };
        assert_eq!(row.cost, Some(Cost { classes, saved: 2.0 }));
        assert_eq!(*row.workspace, Identity::Token { id: place().workspace_id });
    }

    #[test]
    fn a_class_without_a_price_of_its_own_costs_what_fresh_input_does_and_a_model_without_any_nothing() {
        let mut disk = Disk::default();
        let tokens = CallTokens { cache_write: 2e6, ..CallTokens::default() };
        disk.book("s", AT, vec![UsageCall { tokens, ..call("a", AT, 0.0) }]);
        assert_eq!(figures(&disk).rows.first().unwrap().cost, None);
        priced(&mut disk);
        let cost = figures(&disk).rows.first().unwrap().cost.expect("it has a price now");
        assert_eq!(cost.classes.cache_writes, 2.0);
    }

    #[test]
    fn a_row_knows_its_model_however_that_was_booked() {
        let mut disk = Disk::default();
        let of = |id: &str, provider: &str, model: &str| UsageCall { provider: provider.into(), model: model.into(), ..call(id, AT, 1.0) };
        disk.book("s", AT, vec![of("a", "kimi-code", "new"), of("b", "kimi-code", "kimi-code/new"), of("c", "anthropic", "")]);
        let models: Vec<Option<Model>> = figures(&disk).rows.all.values().map(|row| row.model.clone()).collect();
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
        let figures = figures(&disk);
        let rows: Vec<_> = figures.rows.all.values().collect();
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
        let workspaces: Vec<Identity> = figures(&disk).rows.all.values().map(|row| (*row.workspace).clone()).collect();
        let (id, folder) = ("ws-3".to_string(), "/w".to_string());
        let number = Identity::Number { id: id.clone(), folder: folder.clone() };
        assert_eq!(workspaces, [Identity::Earlier { id, folder, name: "A".into() }, number.clone(), number]);
    }

    #[test]
    fn replacing_one_of_two_tied_rows_moves_it_into_a_window_and_leaves_the_other_in_place() {
        use super::super::answer::{answer, Beside};
        use super::super::ask::{By, List, Question, Window};
        use super::super::spans::Period;
        use super::super::sums::Measure;
        use super::super::window::cuts;
        use keepdeck_calendar::Zone;

        let mut disk = Disk::default();
        for id in ["s", "t"] {
            disk.book(id, AT, vec![call(id, AT, 1.0)]);
        }
        // The replacement moves past a block boundary in report order.
        let intervening = (1..=80).map(|i| UsageCall {
            model: format!("model-{i}"),
            ..call(&format!("other-{i}"), AT + f64::from(i), 1.0)
        });
        disk.book("t", AT + 80.0, intervening.collect());
        let before = Snapshot::of(disk.contents(), AT + 80.0);
        let figures = Figures::of(&before);
        let now = AT + MINUTE;
        disk.book("s", now, vec![call("next", now, 3.0)]);
        let (source, moved) = disk.buckets.iter_mut().next().unwrap();
        let source = source.clone();
        moved.place.workspace_name = "Renamed".into();
        moved.place.pane_name = "New".into();
        moved.place.team = Some(TeamPlace::Member { id: "t".into(), name: "Team".into(), role: "lead".into(), inferred: None });
        let after = Snapshot::of(disk.contents(), now);
        let updated = figures.revised(&before, &after, vec![source]).unwrap();
        let rebuilt = Figures::of(&after);
        let groups = |by| Question::Groups {
            by, within: None, span: Period::All, scope: None, measure: Measure::Tokens, list: List::Every, compare: false,
        };
        let window = |offset| Question::Window(Window { agent: "claude".into(), from: AT as i64 + offset, to: now as i64 });
        let questions = [window(1), window(75), groups(By::Team), groups(By::Session), groups(By::Workspace)];
        let cuts = |figures| cuts(figures, &questions, now as i64);
        let report = |figures| answer(figures, &questions, &Beside::default(), now as i64, &Zone::named("UTC").unwrap()).unwrap();
        assert_eq!(cuts(&updated), cuts(&rebuilt));
        assert_eq!(report(&updated), report(&rebuilt));
        assert!(cuts(&figures).is_empty(), "the earlier report is unchanged");
    }

    #[test]
    fn rows_come_in_the_order_they_happened_and_share_their_workspace() {
        let mut disk = Disk::default();
        for (id, at) in [("a", 40.0), ("b", 20.0), ("c", 60.0)] {
            disk.book(id, AT, vec![call(id, MADE + at * MINUTE, 1.0)]);
        }
        let figures = figures(&disk);
        let rows: Vec<_> = figures.rows.all.values().collect();
        assert_eq!(rows.iter().map(|row| row.session.id.as_str()).collect::<Vec<_>>(), ["b", "a", "c"]);
        assert!(rows.iter().all(|row| Arc::ptr_eq(&row.workspace, &rows[0].workspace)));
        let contents: Contents = disk.contents();
        assert!(Snapshot::of(contents.clone(), AT).tells(&contents));
    }
}

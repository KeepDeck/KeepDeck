//! Usage by what it was spent on or by whom.
//!
//! - THE ORDER NEVER JUMPS: groups go by their amount, money to a millionth
//!   of a dollar, as adding it up in another order changes its last digits;
//!   then by all their tokens, the cache reads too; then by what they are.
//! - WHAT IS LEFT OUT IS TOLD, as one, and only when it is two groups or more.

use std::collections::BTreeMap;

use super::ask::{By, Group, GroupOf, List, MenuLine, Rest, UsedWorkspace};
use super::sums::{Entry, Measure, Tally};
use crate::domain::models;
use crate::domain::places::Identity;

/// What the rows of a group have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    Workspace(&'a Identity),
    Agent(&'a str),
    /// None when nobody said on which.
    Model(Option<&'a models::Key>),
}

#[derive(Default)]
struct Held<'a> {
    tally: Tally<'a>,
    /// Of its model: whether it was given to it, when, and the name.
    name: Option<(bool, i64, &'a str)>,
    /// Who was used last, and when.
    agent: Option<(i64, &'a str)>,
}

/// The groups of some rows, for either measure.
pub struct Grouping<'a> {
    groups: BTreeMap<Key<'a>, Held<'a>>,
    whole: Tally<'a>,
}

impl<'a> Grouping<'a> {
    pub fn of(by: By, entries: impl Iterator<Item = &'a Entry>) -> Grouping<'a> {
        let mut grouping = Grouping { groups: BTreeMap::new(), whole: Tally::default() };
        for entry in entries {
            grouping.whole.add(entry);
            let key = match by {
                By::Workspace => Key::Workspace(&entry.workspace),
                By::Agent => Key::Agent(&entry.session.agent),
                By::Model => Key::Model(entry.model.as_ref().map(|model| &*model.key)),
            };
            let held = grouping.groups.entry(key).or_default();
            held.tally.add(entry);
            // Of two at one instant the later by name, so that the rows'
            // order does not matter.
            held.name = held.name.max(entry.model.as_ref().map(|model| (model.name.given, entry.at, model.name.text.as_str())));
            held.agent = held.agent.max(Some((entry.at, &entry.session.agent)));
        }
        grouping
    }

    /// What all of them add up to.
    pub fn whole(&self) -> &Tally<'a> {
        &self.whole
    }

    /// The groups `list` asks for, the largest first, and the rest. `known`
    /// tells a workspace by its identity; none when it cannot.
    pub fn listed(&self, measure: Measure, list: List, known: impl Fn(&Identity) -> Option<UsedWorkspace>) -> Option<(Vec<Group>, Option<Rest>)> {
        let ranked = self.ranked(measure);
        let first = match list {
            List::Every => ranked.len(),
            List::Top { n } | List::EveryAndTop { n } => usize::from(n),
        };
        let rest = ranked.get(first..).filter(|rest| rest.len() > 1);
        let shown = match (list, rest) {
            (List::Top { .. }, Some(_)) => &ranked[..first],
            _ => &ranked[..],
        };
        let groups = shown.iter().map(|(key, held)| {
            let of = match key {
                Key::Workspace(identity) => GroupOf::Workspace(known(identity)?),
                Key::Agent(agent) => GroupOf::Agent { agent: (*agent).into() },
                Key::Model(Some(key)) => {
                    let name = held.name.map(|(_, _, name)| name.into()).unwrap_or_default();
                    GroupOf::Model { identity: (*key).clone(), name, agent: held.last_agent() }
                }
                Key::Model(None) => GroupOf::UnknownModel { agent: held.last_agent() },
            };
            Some(Group { of, sum: held.tally.sum(), share: self.share(measure, &held.tally) })
        });
        let groups = groups.collect::<Option<_>>()?;
        let rest = rest.map(|rest| {
            let mut tally = Tally::default();
            rest.iter().for_each(|(_, held)| tally.join(&held.tally));
            Rest { groups: u32::try_from(rest.len()).unwrap_or(u32::MAX), sum: tally.sum(), share: self.share(measure, &tally) }
        });
        Some((groups, rest))
    }

    /// Every workspace of a grouping by workspace, the largest first.
    pub fn menu(&self, measure: Measure, known: impl Fn(&Identity) -> Option<UsedWorkspace>) -> Option<Vec<MenuLine>> {
        let line = |(key, held): (Key<'a>, &Held<'a>)| match key {
            Key::Workspace(identity) => Some(MenuLine { workspace: known(identity)?, sum: held.tally.sum(), share: self.share(measure, &held.tally) }),
            Key::Agent(_) | Key::Model(_) => None,
        };
        self.ranked(measure).into_iter().map(line).collect()
    }

    fn ranked(&self, measure: Measure) -> Vec<(Key<'a>, &Held<'a>)> {
        let rank = |held: &Held| (held.tally.rank(measure), held.tally.all().tokens);
        // By key to begin with, which a stable sort keeps among equals.
        let mut ranked: Vec<_> = self.groups.iter().map(|(key, held)| (rank(held), (*key, held))).collect();
        ranked.sort_by(|(a, _), (b, _)| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1)));
        ranked.into_iter().map(|(_, group)| group).collect()
    }

    fn share(&self, measure: Measure, of: &Tally<'_>) -> Option<f64> {
        let whole = self.whole.amount(measure).filter(|whole| *whole > 0.0)?;
        Some(of.amount(measure)? / whole)
    }
}

impl Held<'_> {
    fn last_agent(&self) -> String {
        self.agent.map(|(_, agent)| agent.into()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::{agent, entry, model, tokens, unpriced};
    use super::super::sums::Model;
    use super::*;

    fn nobody(_: &Identity) -> Option<UsedWorkspace> {
        None
    }

    /// A row of so many input tokens.
    fn input(of: &str, session: &str, count: f64) -> Entry {
        agent(of, entry(1, session, tokens(count, 0.0, 0.0, 0.0)))
    }

    fn listed(entries: &[Entry], by: By, measure: Measure, list: List) -> (Vec<Group>, Option<Rest>) {
        Grouping::of(by, entries.iter()).listed(measure, list, nobody).unwrap()
    }

    fn agents(groups: &[Group]) -> Vec<&str> {
        groups
            .iter()
            .map(|group| match &group.of {
                GroupOf::Agent { agent } => agent.as_str(),
                other => panic!("not an agent: {other:?}"),
            })
            .collect()
    }

    /// `count` agents, the first with the most tokens, all in one session id.
    fn so_many(count: usize) -> Vec<Entry> {
        ["a", "b", "c", "d", "e"].iter().zip([50.0, 40.0, 30.0, 20.0, 10.0]).take(count).map(|(of, tokens)| input(of, "s", tokens)).collect()
    }

    #[test]
    fn the_rest_is_told_only_when_it_is_two_groups_or_more() {
        for (count, shown, rest) in [(3, 3, None), (4, 4, None), (5, 3, Some(2))] {
            let entries = so_many(count);
            let every = listed(&entries, By::Agent, Measure::Tokens, List::Every);
            let top = listed(&entries, By::Agent, Measure::Tokens, List::Top { n: 3 });
            let both = listed(&entries, By::Agent, Measure::Tokens, List::EveryAndTop { n: 3 });
            assert_eq!((top.0.len(), top.1.as_ref().map(|rest| rest.groups)), (shown, rest), "{count}");
            assert_eq!(top.0[..], every.0[..shown]);
            assert_eq!((every.0.len(), &every.1), (count, &None));
            assert_eq!(both, (every.0, top.1), "all of them, and the same rest");
        }
        let (groups, rest) = listed(&so_many(2), By::Agent, Measure::Tokens, List::Top { n: 1 });
        assert_eq!((agents(&groups), rest), (vec!["a", "b"], None), "whoever wants the leading one takes the first");
        assert_eq!(listed(&[], By::Agent, Measure::Tokens, List::Top { n: 3 }), (vec![], None));
    }

    #[test]
    fn the_rest_counts_its_sessions_from_its_rows() {
        let on = |id: &str, row: Entry| Entry { model: Some(model("p", id, None)), ..row };
        let entries = [on("x", input("a", "s", 9.0)), on("y", input("a", "s", 2.0)), on("z", input("a", "s", 1.0)), on("z", input("a", "t", 1.0))];
        let (groups, rest) = listed(&entries, By::Model, Measure::Tokens, List::Top { n: 1 });
        let rest = rest.unwrap();
        assert_eq!((groups.len(), rest.groups, rest.sum.sessions, rest.sum.tokens), (1, 2, 2, 4.0), "one session ran on both");
        assert_eq!(rest.share, Some(4.0 / 13.0));
    }

    #[test]
    fn equal_ones_keep_their_order_whatever_that_of_the_rows() {
        // The same money, added up in another order.
        let costs = [100.0, 200.0, 300.0];
        let row = |of: &str, count: f64| input(of, "s", count);
        let mut entries: Vec<Entry> = costs.iter().map(|count| row("b", *count)).chain(costs.iter().rev().map(|count| row("a", *count))).collect();
        assert_ne!(0.1 + 0.2 + 0.3, 0.3 + 0.2 + 0.1, "or this shows nothing");
        entries.push(agent("reader", entry(1, "s", tokens(600.0, 0.0, 0.0, 5.0))));
        for _ in 0..entries.len() {
            entries.rotate_left(1);
            assert_eq!(agents(&listed(&entries, By::Agent, Measure::Tokens, List::Every).0), ["reader", "a", "b"], "then by all their tokens");
            assert_eq!(agents(&listed(&entries, By::Agent, Measure::Spend, List::Every).0), ["reader", "a", "b"]);
        }
    }

    #[test]
    fn a_share_is_of_the_whole_and_there_is_none_of_nothing_or_without_a_price() {
        let shares = |entries: &[Entry], measure| listed(entries, By::Agent, measure, List::Every).0.iter().map(|group| group.share).collect::<Vec<_>>();
        let some = [input("a", "s", 300.0), agent("b", unpriced(1, "t", tokens(100.0, 0.0, 0.0, 0.0)))];
        assert_eq!(shares(&some, Measure::Tokens), [Some(0.75), Some(0.25)]);
        assert_eq!(shares(&some, Measure::Spend), [Some(1.0), None]);
        assert_eq!(shares(&some[1..], Measure::Spend), [None], "nothing has a price");
        let reads = [entry(1, "s", tokens(0.0, 0.0, 0.0, 7.0))];
        assert_eq!(shares(&reads, Measure::Tokens), [None], "nothing but cache reads");
        assert_eq!(shares(&reads, Measure::Spend), [Some(1.0)]);
    }

    #[test]
    fn a_model_has_its_newest_name_and_the_agent_that_ran_it_last() {
        let row = |at, of: &str, name: Option<&str>| {
            Entry { model: Some(model("anthropic", "opus", name)), ..agent(of, entry(at, "s", tokens(1.0, 0.0, 0.0, 0.0))) }
        };
        let opus = models::Key { provider: Some("anthropic".into()), id: "opus".into() };
        let nameless = Entry { model: None, ..agent("kimi", entry(9, "s", tokens(0.5, 0.0, 0.0, 0.0))) };
        let mut entries = [row(1, "claude", Some("Old")), row(2, "codex", Some("Opus")), row(3, "pi", None), nameless];
        for _ in 0..entries.len() {
            entries.rotate_left(1);
            let of: Vec<GroupOf> = listed(&entries, By::Model, Measure::Tokens, List::Every).0.into_iter().map(|group| group.of).collect();
            let named = GroupOf::Model { identity: opus.clone(), name: "Opus".into(), agent: "pi".into() };
            assert_eq!(of, [named, GroupOf::UnknownModel { agent: "kimi".into() }]);
        }
    }

    #[test]
    fn a_model_nobody_named_is_called_by_the_bare_id_of_its_newest_row() {
        let row = |at, id: &str| {
            let of = model("openrouter", "alibaba/qwen", None);
            let name = models::Name { given: false, text: id.into() };
            Entry { model: Some(Model { name, ..of }), ..entry(at, "s", tokens(1.0, 0.0, 0.0, 0.0)) }
        };
        let mut entries = [row(1, "z/qwen"), row(3, "qwen/qwen"), row(2, "qwen")];
        for _ in 0..entries.len() {
            entries.rotate_left(1);
            match &listed(&entries, By::Model, Measure::Tokens, List::Every).0[..] {
                [Group { of: GroupOf::Model { name, .. }, .. }] => assert_eq!(name, "qwen/qwen"),
                other => panic!("not one model: {other:?}"),
            }
        }
    }
}

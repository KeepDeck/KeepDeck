//! What usage adds up to: the one way every total, group, step and rest is
//! counted.
//!
//! - WHAT HAS NO KNOWN PRICE HAS NO COST, never one of zero: its tokens are
//!   counted beside the cost, class by class, so that each figure can say
//!   for itself whether it is whole.
//! - TOKENS ARE WHAT THE CALLS DID: input, output and cache writes. What was
//!   read back from the cache stands beside them, and is in `all`.
//! - A SESSION COUNTS ONCE, however many groups or rows it is spread over.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::teams::Team;
use crate::domain::ledger::Session;
use crate::domain::model::Classes;
use crate::domain::models;
use crate::domain::places::Identity;

/// A row of the ledger, as the figures count it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// When its last call happened, unix ms.
    pub at: i64,
    pub session: Arc<Session>,
    /// None when nobody said on which.
    pub model: Option<Model>,
    /// Equal ones are shared.
    pub workspace: Arc<Identity>,
    pub pane: Arc<Pane>,
    pub tokens: Classes<f64>,
    /// None when its model has no known price.
    pub cost: Option<Cost>,
}

/// The pane it was used in, as it was then.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    /// Empty when it had none.
    pub name: String,
    pub team: Team,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// Equal ones are shared.
    pub key: Arc<models::Key>,
    /// What this row calls it.
    pub name: models::Name,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cost {
    pub classes: Classes<f64>,
    /// What the cache reads saved against fresh input.
    pub saved: f64,
}

/// What an amount is counted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageMeasure")]
pub enum Measure {
    /// The makers' list prices, in US dollars.
    Spend,
    Tokens,
}

/// A dollar is told apart to so many parts when amounts are ranked: adding
/// money up in another order changes its last digits.
const PARTS_OF_A_DOLLAR: f64 = 1e6;

/// One class of tokens in a sum.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsagePart")]
pub struct Part {
    pub tokens: f64,
    /// Of those with a known price; none when there are tokens and none of
    /// them has one.
    pub cost_usd: Option<f64>,
    /// Those without a known price, which the cost leaves out.
    pub unpriced: f64,
}

impl Part {
    fn new(tokens: f64, cost: f64, unpriced: f64) -> Part {
        Part { tokens, cost_usd: (tokens <= 0.0 || unpriced < tokens).then_some(cost), unpriced }
    }
}

/// What some usage adds up to.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageSum")]
pub struct Sum {
    pub classes: Classes<Part>,
    /// Everything the models were given: input, cache writes and cache reads.
    pub whole_input: Part,
    /// Input, output and cache writes.
    pub tokens: f64,
    /// All of it, the cache reads too.
    pub all: Part,
    /// What the cache reads saved against fresh input; none when `all` has no
    /// cost.
    pub saved_usd: Option<f64>,
    pub sessions: u32,
}

/// A sum while it is counted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally<'a> {
    rows: usize,
    tokens: Classes<f64>,
    costs: Classes<f64>,
    unpriced: Classes<f64>,
    saved: f64,
    sessions: BTreeSet<&'a Session>,
}

impl<'a> Tally<'a> {
    pub fn of(entries: impl IntoIterator<Item = &'a Entry>) -> Tally<'a> {
        let mut tally = Tally::default();
        entries.into_iter().for_each(|entry| tally.add(entry));
        tally
    }

    pub fn add(&mut self, entry: &'a Entry) {
        self.rows += 1;
        self.tokens = self.tokens.with(entry.tokens, |held, more| held + more);
        match &entry.cost {
            Some(cost) => {
                self.costs = self.costs.with(cost.classes, |held, more| held + more);
                self.saved += cost.saved;
            }
            None => self.unpriced = self.unpriced.with(entry.tokens, |held, more| held + more),
        }
        self.sessions.insert(&entry.session);
    }

    /// Both in one. A session in both is one session.
    pub fn join(&mut self, other: &Tally<'a>) {
        let add = |held: f64, more: f64| held + more;
        self.rows += other.rows;
        self.tokens = self.tokens.with(other.tokens, add);
        self.costs = self.costs.with(other.costs, add);
        self.unpriced = self.unpriced.with(other.unpriced, add);
        self.saved += other.saved;
        self.sessions.extend(&other.sessions);
    }

    /// Whether there was any usage at all: a row without tokens is some.
    pub fn is_used(&self) -> bool {
        self.rows > 0
    }

    /// Input, output and cache writes.
    pub fn tokens(&self) -> f64 {
        self.tokens.without_reads()
    }

    pub fn cache_reads(&self) -> f64 {
        self.tokens.cache_reads
    }

    pub fn all(&self) -> Part {
        Part::new(self.tokens.total(), self.costs.total(), self.unpriced.total())
    }

    /// None in money when none of it has a known price.
    pub fn amount(&self, measure: Measure) -> Option<f64> {
        match measure {
            Measure::Spend => self.all().cost_usd,
            Measure::Tokens => Some(self.tokens()),
        }
    }

    /// Its amount for telling which of two is larger, never to be shown.
    pub fn rank(&self, measure: Measure) -> f64 {
        let amount = self.amount(measure).unwrap_or(0.0);
        match measure {
            Measure::Spend => (amount * PARTS_OF_A_DOLLAR).round(),
            Measure::Tokens => amount,
        }
    }

    pub fn sum(&self) -> Sum {
        let priced = self.costs.with(self.unpriced, |cost, unpriced| (cost, unpriced));
        let all = self.all();
        Sum {
            classes: self.tokens.with(priced, |tokens, (cost, unpriced)| Part::new(tokens, cost, unpriced)),
            whole_input: Part::new(self.tokens.whole_input(), self.costs.whole_input(), self.unpriced.whole_input()),
            tokens: self.tokens(),
            all,
            saved_usd: all.cost_usd.map(|_| self.saved),
            sessions: u32::try_from(self.sessions.len()).unwrap_or(u32::MAX),
        }
    }
}

#[cfg(test)]
pub mod fixtures {
    use super::*;

    pub fn tokens(input: f64, output: f64, cache_writes: f64, cache_reads: f64) -> Classes<f64> {
        Classes { input, output, cache_writes, cache_reads }
    }

    /// One called `name`, or by its bare id.
    pub fn model(provider: &str, id: &str, name: Option<&str>) -> Model {
        let key = models::Key { provider: Some(provider.into()), id: id.into() };
        Model { key: Arc::new(key), name: models::Name { given: name.is_some(), text: name.unwrap_or(id).into() } }
    }

    /// A row of claude's, on a model that costs a dollar for a thousand
    /// tokens of any class.
    pub fn entry(at: i64, session: &str, tokens: Classes<f64>) -> Entry {
        let dollars = |count: f64, _: f64| count / 1_000.0;
        Entry {
            at,
            session: Arc::new(Session { agent: "claude".into(), id: session.into() }),
            model: Some(model("anthropic", "opus", Some("Opus"))),
            workspace: Arc::new(Identity::Token { id: "ws-a".into() }),
            pane: Arc::new(Pane { name: String::new(), team: Team::Unknown }),
            tokens,
            cost: Some(Cost { classes: tokens.with(tokens, dollars), saved: 0.0 }),
        }
    }

    /// The same row, of another agent.
    pub fn agent(agent: &str, entry: Entry) -> Entry {
        Entry { session: Arc::new(Session { agent: agent.into(), id: entry.session.id.clone() }), ..entry }
    }

    /// The same row, in another workspace.
    pub fn workspace(id: &str, entry: Entry) -> Entry {
        Entry { workspace: Arc::new(Identity::Token { id: id.into() }), ..entry }
    }

    /// The same row, in a pane of that name and team.
    pub fn in_pane(name: &str, team: Team, entry: Entry) -> Entry {
        Entry { pane: Arc::new(Pane { name: name.into(), team }), ..entry }
    }

    pub fn unpriced(at: i64, session: &str, tokens: Classes<f64>) -> Entry {
        Entry { cost: None, model: Some(model("acme", "new", None)), ..entry(at, session, tokens) }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{entry, tokens, unpriced};
    use super::*;

    #[test]
    fn every_class_is_counted_with_its_cost() {
        let mut second = entry(2, "a", tokens(10.0, 20.0, 30.0, 40.0));
        second.cost = second.cost.map(|cost| Cost { saved: 0.5, ..cost });
        let sum = Tally::of(&[entry(1, "a", tokens(1_000.0, 2_000.0, 3_000.0, 4_000.0)), second]).sum();
        let part = |tokens: f64| Part { tokens, cost_usd: Some(tokens / 1_000.0), unpriced: 0.0 };
        assert_eq!(sum.classes, Classes { input: part(1_010.0), output: part(2_020.0), cache_writes: part(3_030.0), cache_reads: part(4_040.0) });
        assert_eq!((sum.tokens, sum.all.tokens), (6_060.0, 10_100.0), "what was read from the cache is beside the tokens");
        assert!((sum.all.cost_usd.unwrap() - 10.1).abs() < 1e-9);
        assert_eq!(sum.whole_input.tokens, 8_080.0, "all but the output");
        assert!((sum.whole_input.cost_usd.unwrap() - 8.08).abs() < 1e-9);
        assert_eq!((sum.saved_usd, sum.sessions), (Some(0.5), 1));
    }

    #[test]
    fn each_part_says_for_itself_what_has_no_known_price() {
        let sum = Tally::of(&[entry(1, "a", tokens(100.0, 0.0, 0.0, 50.0)), unpriced(2, "b", tokens(0.0, 7.0, 0.0, 5.0))]).sum();
        assert_eq!(sum.classes.input, Part { tokens: 100.0, cost_usd: Some(0.1), unpriced: 0.0 });
        assert_eq!(sum.classes.cache_reads, Part { tokens: 55.0, cost_usd: Some(0.05), unpriced: 5.0 });
        assert_eq!(sum.classes.output, Part { tokens: 7.0, cost_usd: None, unpriced: 7.0 }, "not one of zero");
        assert_eq!(sum.classes.cache_writes, Part { tokens: 0.0, cost_usd: Some(0.0), unpriced: 0.0 }, "nothing costs nothing");
        assert_eq!((sum.all.unpriced, sum.saved_usd), (12.0, Some(0.0)));
        assert_eq!((sum.whole_input.tokens, sum.whole_input.unpriced), (155.0, 5.0), "the output's is not the input's");

        let rows = [unpriced(1, "a", tokens(1.0, 0.0, 0.0, 0.0))];
        let none = Tally::of(&rows);
        assert_eq!((none.sum().all.cost_usd, none.sum().saved_usd), (None, None));
        assert_eq!((none.amount(Measure::Spend), none.amount(Measure::Tokens)), (None, Some(1.0)));
    }

    #[test]
    fn a_session_counts_once_also_where_two_sums_become_one() {
        let rows = [entry(1, "a", tokens(1.0, 0.0, 0.0, 0.0)), entry(2, "b", tokens(1.0, 0.0, 0.0, 0.0)), entry(3, "a", tokens(1.0, 0.0, 0.0, 0.0))];
        let mut other = entry(4, "a", tokens(1.0, 0.0, 0.0, 0.0));
        other.session = Arc::new(Session { agent: "codex".into(), id: "a".into() });
        let mut both = Tally::of(&rows[..2]);
        both.join(&Tally::of([&rows[2], &other]));
        assert_eq!(both.sum().sessions, 3, "two agents may give a session the same id");
        assert_eq!(both, Tally::of(rows.iter().chain([&other])));
    }

    #[test]
    fn a_row_without_tokens_is_usage() {
        assert!(!Tally::default().is_used());
        assert!(Tally::of(&[unpriced(1, "a", tokens(0.0, 0.0, 0.0, 0.0))]).is_used());
    }
}

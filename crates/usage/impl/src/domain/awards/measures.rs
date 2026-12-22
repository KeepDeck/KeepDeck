//! How far the ledger has come on each ladder, and when it reached each step.
//!
//! - DAYS ARE THE READER'S. What the day ladders earn by days of UTC is told
//!   beside it: older builds counted in those.
//! - ALL ROWS COUNT, also one dated ahead of now.
//! - A WORKSPACE IS ITS STORED ID, not the identity the figures tell
//!   workspaces apart by: so it was when the awards were won.
//! - TOKENS HAVE THE CACHE READS IN, and it is said how many those are.
//! - A LEDGER WITH GAPS only earns less.

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_calendar::{Day, Zone};

use super::catalogue::{Ladder, Metric, Tier, LADDERS};
use crate::domain::model::TokenCounts;
use crate::domain::models;
use crate::domain::pricing::Usage;
use crate::domain::snapshot::Snapshot;

const HOUR_MS: f64 = 60.0 * 60.0 * 1_000.0;
const DAY_MS: f64 = 24.0 * HOUR_MS;

/// The ladders that count in days, but for the run of them.
pub const OF_A_DAY: [Metric; 3] = [Metric::DayTokens, Metric::DaySessions, Metric::DayProviders];

#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    /// One for each ladder, in their order.
    pub standings: Vec<Standing>,
    /// The awards of [`OF_A_DAY`] that days of UTC earn.
    pub by_utc: BTreeSet<String>,
}

/// How far one ladder was climbed.
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    pub metric: Metric,
    pub value: f64,
    /// How much of the value was read from the cache, where it counts tokens
    /// of every kind.
    pub cache_reads: Option<f64>,
    /// When each step was reached, unix ms, from the lowest on: the time of
    /// the row that did it. A step without one was not reached.
    pub reached: Vec<f64>,
}

impl Measured {
    /// The ids of what the ledger earns.
    pub fn earned(&self) -> BTreeSet<String> {
        let reached = |(ladder, standing): (&Ladder, &Standing)| ladder.tiers().into_iter().take(standing.reached.len());
        LADDERS.iter().zip(&self.standings).flat_map(reached).map(|tier| tier.id()).collect()
    }
}

pub fn measure(snapshot: &Snapshot, zone: &Zone) -> Measured {
    let mut so_far = SoFar::default();
    let mut climbs: Vec<(Vec<Tier>, Vec<f64>)> = LADDERS.iter().map(|ladder| (ladder.tiers(), Vec::new())).collect();
    for row in rows(snapshot) {
        so_far.add(&row, zone);
        for (ladder, (tiers, reached)) in LADDERS.iter().zip(&mut climbs) {
            let value = so_far.value(ladder.metric).0;
            while tiers.get(reached.len()).is_some_and(|tier| value >= tier.threshold as f64) {
                reached.push(row.at);
            }
        }
    }
    let standing = |(ladder, (_, reached)): (&Ladder, (Vec<Tier>, Vec<f64>))| {
        let (value, cache_reads) = so_far.value(ladder.metric);
        Standing { metric: ladder.metric, value, cache_reads, reached }
    };
    let of_a_day = LADDERS.iter().filter(|ladder| OF_A_DAY.contains(&ladder.metric)).flat_map(Ladder::tiers);
    let by_utc = of_a_day.filter(|tier| so_far.utc_days.value(tier.metric).is_some_and(|(value, _)| value >= tier.threshold as f64));
    Measured { by_utc: by_utc.map(|tier| tier.id()).collect(), standings: LADDERS.iter().zip(climbs).map(standing).collect() }
}

/// What the ladders count of a row.
struct Row<'a> {
    /// The instants of its first and of its last call.
    first_at: f64,
    at: f64,
    /// Told apart by a number: names are long, and compared for each row.
    session: usize,
    /// None when nobody said on which.
    model: Option<usize>,
    agent: &'a str,
    workspace: &'a str,
    tokens: Tokens,
    output: f64,
    calls: i64,
    /// None when its model has no known price.
    cost: Option<f64>,
}

/// In order of time.
fn rows(snapshot: &Snapshot) -> Vec<Row<'_>> {
    let journal = &snapshot.contents.journal;
    // Which model a key means is looked up in all the makers' lists, so once
    // for each.
    let mut keys: BTreeMap<&str, Option<usize>> = BTreeMap::new();
    let mut models: BTreeMap<models::Key, usize> = BTreeMap::new();
    let mut rows = Vec::new();
    for (session, (id, spent)) in snapshot.contents.sessions.iter().enumerate() {
        for (slot, bucket) in &spent.buckets {
            let model = *keys.entry(&slot.model).or_insert_with(|| {
                let next = models.len();
                models::key(&slot.model, slot.start(), journal).map(|key| *models.entry(key).or_insert(next))
            });
            let usage = Usage { model: &slot.model, mode: &slot.mode, tier: slot.tier, at: slot.start(), tokens: &bucket.tokens };
            rows.push(Row {
                first_at: bucket.first_at,
                at: bucket.last_at,
                session,
                model,
                agent: &id.agent,
                workspace: &bucket.place.workspace_id,
                tokens: Tokens::of(&bucket.tokens),
                output: bucket.tokens.output.unwrap_or(0.0),
                calls: bucket.calls,
                cost: journal.price(usage).cost_usd,
            });
        }
    }
    rows.sort_by(|a, b| a.at.total_cmp(&b.at));
    rows
}

#[derive(Clone, Copy, Debug, Default)]
struct Tokens {
    all: f64,
    cache_reads: f64,
}

impl Tokens {
    /// By the total that was booked; without one, by its classes.
    fn of(tokens: &TokenCounts) -> Tokens {
        let total = tokens.total.filter(|total| total.is_finite() && *total >= 0.0);
        Tokens { all: total.unwrap_or_else(|| tokens.billed()), cache_reads: tokens.cache_read.unwrap_or(0.0) }
    }

    fn add(&mut self, more: Tokens) {
        self.all += more.all;
        self.cache_reads += more.cache_reads;
    }

    fn at_least(&mut self, other: Tokens) {
        if other.all > self.all {
            *self = other;
        }
    }

    fn value(self) -> (f64, Option<f64>) {
        (self.all, Some(self.cache_reads))
    }
}

/// Of the rows up to one.
#[derive(Default)]
struct SoFar<'a> {
    tokens: Tokens,
    output: f64,
    spend: f64,
    sessions: BTreeMap<usize, OneSession>,
    agents: BTreeSet<&'a str>,
    models: BTreeSet<usize>,
    workspaces: BTreeSet<&'a str>,
    largest: Tokens,
    most_turns: i64,
    longest_ms: f64,
    dearest: f64,
    days: Days<'a, Day>,
    utc_days: Days<'a, i64>,
    streak: Streak,
}

struct OneSession {
    tokens: Tokens,
    turns: i64,
    first_at: f64,
    last_at: f64,
    spend: f64,
}

impl<'a> SoFar<'a> {
    fn add(&mut self, row: &Row<'a>, zone: &Zone) {
        self.tokens.add(row.tokens);
        self.output += row.output;
        self.agents.insert(row.agent);
        self.models.extend(row.model);
        self.workspaces.insert(row.workspace);

        let session = self.sessions.entry(row.session).or_insert(OneSession {
            tokens: Tokens::default(),
            turns: 0,
            first_at: row.first_at,
            last_at: row.at,
            spend: 0.0,
        });
        session.tokens.add(row.tokens);
        session.turns += row.calls;
        session.first_at = session.first_at.min(row.first_at);
        session.last_at = session.last_at.max(row.at);
        self.largest.at_least(session.tokens);
        self.most_turns = self.most_turns.max(session.turns);
        self.longest_ms = self.longest_ms.max(session.last_at - session.first_at);
        if let Some(cost) = row.cost {
            self.spend = add_money(self.spend, cost);
            session.spend = add_money(session.spend, cost);
            self.dearest = self.dearest.max(session.spend);
        }

        self.utc_days.add((row.at / DAY_MS).floor() as i64, row);
        // Past the years the calendar covers there are no days.
        if let Some(day) = Day::of(row.at as i64, zone) {
            self.days.add(day, row);
            self.streak.add(day);
        }
    }

    /// The value, and how much of it are cache reads.
    fn value(&self, metric: Metric) -> (f64, Option<f64>) {
        let count = |count: usize| (count as f64, None);
        match metric {
            Metric::Tokens => self.tokens.value(),
            Metric::OutputTokens => (self.output, None),
            Metric::CacheTokens => (self.tokens.cache_reads, None),
            Metric::Sessions => count(self.sessions.len()),
            Metric::SpendUsd => (self.spend, None),
            Metric::DayTokens | Metric::DaySessions | Metric::DayProviders => self.days.value(metric).unwrap_or_default(),
            Metric::SessionTokens => self.largest.value(),
            Metric::SessionTurns => (self.most_turns as f64, None),
            Metric::SessionHours => (self.longest_ms / HOUR_MS, None),
            Metric::SessionSpendUsd => (self.dearest, None),
            Metric::StreakDays => (f64::from(self.streak.longest), None),
            Metric::Providers => count(self.agents.len()),
            Metric::Models => count(self.models.len()),
            Metric::Workspaces => count(self.workspaces.len()),
        }
    }
}

/// A dollar in so many parts: as release 0.38.9 adds it up, so that the last
/// digits do not decide on an award.
fn add_money(held: f64, more: f64) -> f64 {
    const PARTS: f64 = 1e12;
    ((held + more) * PARTS).round() / PARTS
}

/// The most that one day held of each, by one way to tell days.
struct Days<'a, D> {
    days: BTreeMap<D, OneDay<'a>>,
    tokens: Tokens,
    sessions: usize,
    agents: usize,
}

impl<D> Default for Days<'_, D> {
    fn default() -> Self {
        Days { days: BTreeMap::new(), tokens: Tokens::default(), sessions: 0, agents: 0 }
    }
}

#[derive(Default)]
struct OneDay<'a> {
    tokens: Tokens,
    sessions: BTreeSet<usize>,
    agents: BTreeSet<&'a str>,
}

impl<'a, D: Ord> Days<'a, D> {
    fn add(&mut self, day: D, row: &Row<'a>) {
        let day = self.days.entry(day).or_default();
        day.tokens.add(row.tokens);
        day.sessions.insert(row.session);
        day.agents.insert(row.agent);
        self.tokens.at_least(day.tokens);
        self.sessions = self.sessions.max(day.sessions.len());
        self.agents = self.agents.max(day.agents.len());
    }

    /// None for what is not counted by days.
    fn value(&self, metric: Metric) -> Option<(f64, Option<f64>)> {
        match metric {
            Metric::DayTokens => Some(self.tokens.value()),
            Metric::DaySessions => Some((self.sessions as f64, None)),
            Metric::DayProviders => Some((self.agents as f64, None)),
            _ => None,
        }
    }
}

/// The longest run of days, in whatever order they come: a clock set back a
/// little after midnight shows the day before once more.
#[derive(Default)]
struct Streak {
    /// The length of its run, right at both ends of each.
    runs: BTreeMap<Day, u32>,
    longest: u32,
}

impl Streak {
    fn add(&mut self, day: Day) {
        if self.runs.contains_key(&day) {
            return;
        }
        let run_at = |day: Option<Day>| day.and_then(|day| self.runs.get(&day)).copied().unwrap_or(0);
        let (before, after) = (run_at(day.plus(-1)), run_at(day.plus(1)));
        let length = before + 1 + after;
        let ends = [day.plus(-(before as i32)), day.plus(after as i32)];
        self.runs.insert(day, length);
        self.runs.extend(ends.into_iter().flatten().map(|end| (end, length)));
        self.longest = self.longest.max(length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::bucket::{Bucket, Slot, BUCKET_MS};
    use crate::domain::ledger::disk::{place, Disk, MINUTE};
    use crate::domain::ledger::Session;
    use crate::domain::model::Place;
    use crate::domain::pricing::{Journal, Price, PriceRow, Rates};
    use keepdeck_calendar::Clock;

    const OPUS: &str = "anthropic/opus";
    /// Its price is known only from later on, and stands in until then.
    const EARLY: &str = "anthropic/early";
    /// Three hours ahead of UTC, all year.
    const MOSCOW: &str = "Europe/Moscow";

    fn zone(name: &str) -> Zone {
        Zone::named(name).unwrap()
    }

    fn at(zone_name: &str, month: i8, day: i8, hour: i8, minute: i8) -> f64 {
        Day::new(2026, month, day).unwrap().at(Clock::new(hour, minute).unwrap(), &zone(zone_name)).unwrap() as f64
    }

    fn utc(day: i8, hour: i8, minute: i8) -> f64 {
        at("UTC", 5, day, hour, minute)
    }

    struct Usage<'a> {
        agent: &'a str,
        session: &'a str,
        workspace: &'a str,
        workspace_name: &'a str,
        model: &'a str,
        first_at: f64,
        at: f64,
        input: f64,
        output: f64,
        reads: f64,
        calls: i64,
    }

    /// A thousand fresh tokens of one session at `at`.
    fn used(session: &str, at: f64) -> Usage<'_> {
        Usage { agent: "claude", session, workspace: "ws", workspace_name: "W", model: OPUS, first_at: at, at, input: 1_000.0, output: 0.0, reads: 0.0, calls: 1 }
    }

    fn measured(usage: &[Usage<'_>], zone_name: &str) -> Measured {
        let mut disk = Disk { journal: priced(), ..Disk::default() };
        for used in usage {
            let session = Session { agent: used.agent.into(), id: used.session.into() };
            let slot = Slot { quarter: (used.at / BUCKET_MS).floor() as i64, model: used.model.into(), mode: String::new(), tier: 0 };
            let tokens = TokenCounts {
                input: Some(used.input),
                output: Some(used.output),
                cache_read: Some(used.reads),
                total: Some(used.input + used.output + used.reads),
                ..TokenCounts::default()
            };
            let place = Place { workspace_id: used.workspace.into(), workspace_name: used.workspace_name.into(), ..place() };
            let bucket = Bucket { tokens, count: used.calls, calls: used.calls, first_at: used.first_at, last_at: used.at, place };
            disk.seen.entry(session.clone()).or_insert(used.first_at);
            assert!(disk.buckets.insert((session, slot), bucket).is_none(), "two rows in one place");
        }
        measure(&Snapshot::of(disk.contents(), f64::MAX), &zone(zone_name))
    }

    /// Each is a dollar for a million of whatever it is.
    fn priced() -> Journal {
        let rates = Rates { input: 1.0, output: 1.0, cache_read: Some(1.0), cache_write: None, cache_write_1h: None };
        let price = Price { rates, tiers: Vec::new(), modes: BTreeMap::new() };
        let row = |model: &str, from| PriceRow { model: model.into(), from, name: None, price: price.clone() };
        Journal::new([row(OPUS, 0.0), row(EARLY, at("UTC", 12, 1, 0, 0))], vec!["anthropic".into()], BTreeMap::new())
    }

    fn standing(measured: &Measured, metric: Metric) -> &Standing {
        measured.standings.iter().find(|standing| standing.metric == metric).unwrap()
    }

    fn value(measured: &Measured, metric: Metric) -> f64 {
        standing(measured, metric).value
    }

    #[test]
    fn every_ladder_counts_what_it_says_in_whatever_order_the_store_holds_it() {
        let ledger = |names: [&'static str; 3]| {
            let [long, short, other] = names;
            measured(
                &[
                    Usage { input: 3e6, output: 1e6, reads: 6e6, calls: 5, ..used(long, utc(4, 9, 0)) },
                    Usage { input: 1e6, reads: 9e6, calls: 7, workspace: "ws-b", ..used(long, utc(4, 11, 30)) },
                    Usage { input: 2e6, agent: "codex", ..used(short, utc(4, 12, 0)) },
                    Usage { input: 1e6, output: 1e6, agent: "codex", model: "openai/gpt", ..used(other, utc(5, 8, 0)) },
                ],
                "UTC",
            )
        };
        let told = ledger(["a", "b", "c"]);
        let values: Vec<(Metric, f64)> = told.standings.iter().map(|standing| (standing.metric, standing.value)).collect();
        let expected = [
            (Metric::Tokens, 24e6),
            (Metric::OutputTokens, 2e6),
            (Metric::CacheTokens, 15e6),
            (Metric::Sessions, 3.0),
            (Metric::SpendUsd, 22.0),
            (Metric::DayTokens, 22e6),
            (Metric::DaySessions, 2.0),
            (Metric::DayProviders, 2.0),
            (Metric::SessionTokens, 20e6),
            (Metric::SessionTurns, 12.0),
            (Metric::SessionHours, 2.5),
            (Metric::SessionSpendUsd, 20.0),
            (Metric::StreakDays, 2.0),
            (Metric::Providers, 2.0),
            (Metric::Models, 2.0),
            (Metric::Workspaces, 2.0),
        ];
        assert_eq!(values, expected);
        assert_eq!(ledger(["c", "b", "a"]), told);
        assert_eq!(ledger(["b", "c", "a"]), told);
    }

    #[test]
    fn a_step_is_reached_at_the_time_of_the_row_that_did_it() {
        let first = Usage { input: 1e6, ..used("s", utc(4, 9, 0)) };
        let told = measured(&[Usage { input: 24e6, ..used("s", utc(6, 9, 0)) }, first, used("t", utc(5, 9, 0))], "UTC");
        assert_eq!(standing(&told, Metric::Tokens).reached, [utc(4, 9, 0), utc(6, 9, 0)]);
        assert_eq!(standing(&told, Metric::StreakDays).reached, [utc(4, 9, 0), utc(6, 9, 0)]);
        assert_eq!(standing(&told, Metric::SpendUsd).reached, [utc(6, 9, 0)]);
        let of = |metric: &str| told.earned().into_iter().filter(|id| id.starts_with(metric)).collect::<Vec<_>>();
        assert_eq!((of("tokens-"), of("spendUsd-")), (vec!["tokens-1000000".to_string(), "tokens-25000000".into()], vec!["spendUsd-10".to_string()]));
        assert_eq!(measured(&[], "UTC").earned(), BTreeSet::new());
    }

    /// The figures take an old number under two names for two workspaces.
    #[test]
    fn a_workspace_is_its_id_whatever_the_figures_make_of_it() {
        let numbered = |workspace_name, at| Usage { workspace: "ws-3", workspace_name, ..used("s", at) };
        let renamed = [numbered("Old", utc(4, 9, 0)), numbered("New", utc(5, 9, 0))];
        assert_eq!(value(&measured(&renamed, "UTC"), Metric::Workspaces), 1.0);
        let two = [used("s", utc(4, 9, 0)), Usage { workspace: "ws-b", ..used("s", utc(4, 10, 0)) }];
        assert_eq!(value(&measured(&two, "UTC"), Metric::Workspaces), 2.0);
    }

    #[test]
    fn one_model_counts_once_however_it_was_booked_and_an_unknown_one_not_at_all() {
        let on = |model: &'static str, minute: i8| Usage { model, ..used("s", utc(4, 9, minute)) };
        assert_eq!(value(&measured(&[on("kimi-code/k3", 0), on("kimi-code/kimi-code/k3", 1)], "UTC"), Metric::Models), 1.0);
        assert_eq!(value(&measured(&[on("", 0), on("anthropic/", 1)], "UTC"), Metric::Models), 0.0);
    }

    #[test]
    fn a_session_lasts_from_the_first_call_of_its_first_row() {
        let from_nine = Usage { first_at: utc(4, 9, 0), ..used("s", utc(4, 9, 14)) };
        let told = measured(&[from_nine, used("s", utc(4, 17, 0))], "UTC");
        assert_eq!((value(&told, Metric::SessionHours), standing(&told, Metric::SessionHours).reached.len()), (8.0, 1));
    }

    #[test]
    fn it_says_how_many_of_the_tokens_are_cache_reads_and_of_which_day_or_session() {
        let rows = [
            Usage { input: 10.0, reads: 500.0, ..used("s", utc(4, 9, 0)) },
            Usage { input: 20.0, reads: 100.0, ..used("s", utc(5, 9, 0)) },
            Usage { input: 600.0, reads: 1.0, ..used("t", utc(5, 10, 0)) },
        ];
        let told = measured(&rows, "UTC");
        let of = |metric| (value(&told, metric), standing(&told, metric).cache_reads);
        assert_eq!(of(Metric::Tokens), (1_231.0, Some(601.0)));
        assert_eq!(of(Metric::DayTokens), (721.0, Some(101.0)));
        assert_eq!(of(Metric::SessionTokens), (630.0, Some(600.0)));
        assert!(told.standings.iter().filter(|standing| standing.cache_reads.is_some()).count() == 3);
    }

    #[test]
    fn what_has_no_known_price_costs_nothing_and_counts_all_the_same() {
        let told = measured(&[Usage { model: "somebody/new", input: 5e6, ..used("s", utc(4, 9, 0)) }], "UTC");
        assert_eq!((value(&told, Metric::SpendUsd), value(&told, Metric::Tokens), value(&told, Metric::Models)), (0.0, 5e6, 1.0));
    }

    #[test]
    fn a_price_that_stood_in_for_the_right_one_counts_as_spent() {
        let told = measured(&[Usage { model: EARLY, input: 6e6, ..used("s", utc(4, 9, 0)) }, Usage { input: 6e6, ..used("s", utc(5, 9, 0)) }], "UTC");
        assert_eq!((value(&told, Metric::SpendUsd), standing(&told, Metric::SpendUsd).reached.len()), (12.0, 1));
    }

    #[test]
    fn a_hundred_times_ten_cents_are_ten_dollars() {
        assert!((0..100).map(|_| 0.1).sum::<f64>() < 10.0, "or this shows nothing");
        let rows: Vec<Usage<'_>> = (0..100).map(|quarter| Usage { input: 100_000.0, ..used("s", utc(4, 0, 0) + f64::from(quarter) * BUCKET_MS) }).collect();
        let told = measured(&rows, "UTC");
        assert_eq!((value(&told, Metric::SpendUsd), value(&told, Metric::SessionSpendUsd)), (10.0, 10.0));
        assert_eq!(standing(&told, Metric::SpendUsd).reached, [rows[99].at]);
    }

    #[test]
    fn the_total_that_was_booked_counts_and_without_one_the_classes() {
        let classes = TokenCounts { input: Some(10.0), output: Some(6.0), cache_read: Some(4.0), reasoning: Some(5.0), ..TokenCounts::default() };
        let all = |total| Tokens::of(&TokenCounts { total, ..classes.clone() }).all;
        assert_eq!([all(Some(99.0)), all(None), all(Some(-1.0)), all(Some(f64::NAN))], [99.0, 20.0, 20.0, 20.0]);
    }

    #[test]
    fn a_row_dated_ahead_counts_as_well() {
        let told = measured(&[used("s", at("UTC", 12, 31, 9, 0))], "UTC");
        assert_eq!((value(&told, Metric::Sessions), value(&told, Metric::StreakDays)), (1.0, 1.0));
    }

    /// East of UTC the small hours belong to the day before by UTC: fifteen
    /// days with one between each look like thirty in a row there.
    #[test]
    fn days_are_the_readers() {
        let every_other = (1..=29).step_by(2).flat_map(|day| [at(MOSCOW, 3, day, 1, 0), at(MOSCOW, 3, day, 12, 0)]);
        let rows: Vec<Usage<'_>> = every_other.map(|at| used("s", at)).collect();
        let told = measured(&rows, MOSCOW);
        assert_eq!((value(&told, Metric::StreakDays), value(&told, Metric::DayTokens)), (1.0, 2_000.0));
        assert_eq!(value(&measured(&rows, "UTC"), Metric::StreakDays), 30.0);
    }

    #[test]
    fn what_only_days_of_utc_earn_is_told_beside_it_for_the_day_ladders_alone() {
        // One day by UTC, two in Moscow.
        let evening = |session, hour| Usage { input: 600_000.0, ..used(session, at("UTC", 3, 10, hour, 0)) };
        let told = measured(&[evening("s", 20), evening("t", 22)], MOSCOW);
        assert_eq!((value(&told, Metric::DayTokens), &told.by_utc), (600_000.0, &BTreeSet::from(["dayTokens-1000000".to_string()])));
        assert!(!told.earned().contains("dayTokens-1000000"));
        // And the other way round.
        let night = |session, hour| Usage { input: 600_000.0, ..used(session, at(MOSCOW, 3, 10, hour, 0)) };
        let told = measured(&[night("s", 1), night("t", 12)], MOSCOW);
        assert_eq!((told.earned().contains("dayTokens-1000000"), told.by_utc.len()), (true, 0));
    }

    #[test]
    fn a_run_of_days_is_as_long_whatever_order_they_come_in() {
        let day = |day| Day::new(2026, 5, day).unwrap();
        let longest = |days: [i8; 6]| {
            let mut streak = Streak::default();
            days.into_iter().for_each(|of| streak.add(day(of)));
            streak.longest
        };
        assert_eq!([longest([10, 11, 12, 12, 14, 15]), longest([14, 10, 15, 12, 11, 12]), longest([12, 14, 11, 15, 10, 13])], [3, 3, 6]);
    }

    /// The clocks of Newfoundland went back an hour a minute after midnight.
    #[test]
    fn a_day_the_clock_comes_back_to_is_one() {
        const ST_JOHNS: &str = "America/St_Johns";
        let midnight = Day::new(2010, 11, 7).unwrap().begins(&zone(ST_JOHNS)).unwrap() as f64;
        let instants = [0.5, 30.0, 90.0].map(|minutes| midnight + minutes * MINUTE);
        let days = instants.map(|at| Day::of(at as i64, &zone(ST_JOHNS)).unwrap().day());
        assert_eq!(days, [7, 6, 7]);
        assert_eq!(value(&measured(&instants.map(|at| used("s", at)), ST_JOHNS), Metric::StreakDays), 2.0);
    }
}

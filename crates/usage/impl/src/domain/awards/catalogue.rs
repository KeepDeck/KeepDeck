//! Every award there is. An award is a step of a ladder: a number of
//! something, and how rare it is to come that far. What it is called is the
//! page's.
//!
//! An award's id is on disk, in the file of those that were won. It is made
//! of the metric's name and the threshold, so neither can change without
//! taking the award from everybody who has it.

use serde::Serialize;
use ts_rs::TS;

/// What a ladder counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageMetric")]
pub enum Metric {
    /// All of them, cache reads too.
    Tokens,
    OutputTokens,
    CacheTokens,
    Sessions,
    SpendUsd,
    /// Of the best day, cache reads too.
    DayTokens,
    DaySessions,
    DayProviders,
    /// Of the largest session, cache reads too.
    SessionTokens,
    SessionTurns,
    SessionHours,
    SessionSpendUsd,
    /// The longest run of days, not the one that lasts.
    StreakDays,
    Providers,
    Models,
    Workspaces,
}

impl Metric {
    /// As it is in the ids.
    pub fn name(self) -> &'static str {
        match self {
            Metric::Tokens => "tokens",
            Metric::OutputTokens => "outputTokens",
            Metric::CacheTokens => "cacheTokens",
            Metric::Sessions => "sessions",
            Metric::SpendUsd => "spendUsd",
            Metric::DayTokens => "dayTokens",
            Metric::DaySessions => "daySessions",
            Metric::DayProviders => "dayProviders",
            Metric::SessionTokens => "sessionTokens",
            Metric::SessionTurns => "sessionTurns",
            Metric::SessionHours => "sessionHours",
            Metric::SessionSpendUsd => "sessionSpendUsd",
            Metric::StreakDays => "streakDays",
            Metric::Providers => "providers",
            Metric::Models => "models",
            Metric::Workspaces => "workspaces",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRarity")]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Epic,
    Legendary,
}

/// One award.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tier {
    pub metric: Metric,
    pub threshold: u64,
    pub rarity: Rarity,
    /// Which time the top of its ladder is won: it is won again at ten times
    /// as much, so that the heaviest user has somewhere to go.
    pub repeat: Option<u32>,
}

impl Tier {
    pub fn id(&self) -> String {
        format!("{}-{}", self.metric.name(), self.threshold)
    }
}

pub struct Ladder {
    pub metric: Metric,
    steps: Steps,
}

/// Its steps, the lowest first.
enum Steps {
    /// What adds up day by day. How rare a step is follows from how many days
    /// one agent takes to it that works a few hours on each.
    Paced { a_day: f64, thresholds: &'static [u64], again: &'static [u64] },
    /// What time does not bring: how many of something there are, and the
    /// best day or session. How rare that is was measured on a real ledger,
    /// and set higher where that one's user is no yardstick.
    Rated(&'static [(u64, Rarity)]),
}

use Rarity::{Common, Epic, Legendary, Rare, Uncommon};
use Steps::{Paced, Rated};

/// In the order in which awards won at once are told.
pub static LADDERS: [Ladder; 16] = [
    Ladder {
        metric: Metric::Tokens,
        steps: Paced {
            a_day: 5_860_000.0,
            thresholds: &[1_000_000, 25_000_000, 150_000_000, 500_000_000, 2_000_000_000],
            again: &[20_000_000_000, 200_000_000_000],
        },
    },
    Ladder {
        metric: Metric::OutputTokens,
        steps: Paced { a_day: 677_000.0, thresholds: &[100_000, 3_000_000, 15_000_000, 60_000_000, 200_000_000], again: &[2_000_000_000] },
    },
    Ladder {
        metric: Metric::CacheTokens,
        steps: Paced {
            a_day: 203_000_000.0,
            thresholds: &[100_000_000, 1_000_000_000, 5_000_000_000, 15_000_000_000, 60_000_000_000],
            again: &[600_000_000_000],
        },
    },
    Ladder { metric: Metric::Sessions, steps: Paced { a_day: 1.03, thresholds: &[1, 5, 25, 80, 250], again: &[2_500] } },
    // Money differs between users far more than work does, so its pace is one
    // of its own.
    Ladder { metric: Metric::SpendUsd, steps: Paced { a_day: 20.0, thresholds: &[10, 100, 500, 1_500, 5_000], again: &[50_000] } },
    Ladder { metric: Metric::DayTokens, steps: Rated(&[(1_000_000, Common), (10_000_000, Uncommon), (100_000_000, Epic), (1_000_000_000, Legendary)]) },
    Ladder { metric: Metric::DaySessions, steps: Rated(&[(5, Common), (15, Epic), (40, Legendary)]) },
    Ladder { metric: Metric::DayProviders, steps: Rated(&[(4, Rare)]) },
    Ladder { metric: Metric::SessionTokens, steps: Rated(&[(10_000_000, Rare), (100_000_000, Epic), (1_000_000_000, Legendary)]) },
    Ladder { metric: Metric::SessionTurns, steps: Rated(&[(100, Uncommon)]) },
    Ladder { metric: Metric::SessionHours, steps: Rated(&[(8, Rare)]) },
    Ladder { metric: Metric::SessionSpendUsd, steps: Rated(&[(100, Rare)]) },
    Ladder { metric: Metric::StreakDays, steps: Paced { a_day: 1.0, thresholds: &[1, 3, 14, 45, 90], again: &[] } },
    Ladder { metric: Metric::Providers, steps: Rated(&[(2, Common), (3, Uncommon), (4, Rare)]) },
    Ladder { metric: Metric::Models, steps: Rated(&[(3, Common), (10, Uncommon), (25, Epic)]) },
    Ladder { metric: Metric::Workspaces, steps: Rated(&[(2, Common), (5, Uncommon), (10, Rare)]) },
];

impl Ladder {
    /// The lowest first.
    pub fn tiers(&self) -> Vec<Tier> {
        let metric = self.metric;
        match &self.steps {
            Paced { a_day, thresholds, again } => {
                let first = thresholds.iter().map(|threshold| (*threshold, None));
                let again = again.iter().zip(2..).map(|(threshold, time)| (*threshold, Some(time)));
                let tier = |(threshold, repeat)| Tier { metric, threshold, rarity: after_days(threshold as f64 / a_day), repeat };
                first.chain(again).map(tier).collect()
            }
            Rated(steps) => steps.iter().map(|(threshold, rarity)| Tier { metric, threshold: *threshold, rarity: *rarity, repeat: None }).collect(),
        }
    }
}

fn after_days(days: f64) -> Rarity {
    match days {
        days if days < 2.0 => Common,
        days if days < 7.0 => Uncommon,
        days if days < 30.0 => Rare,
        days if days < 90.0 => Epic,
        _ => Legendary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiers() -> Vec<Tier> {
        LADDERS.iter().flat_map(Ladder::tiers).collect()
    }

    /// As release 0.38.9 writes them: they are in the files of those who won.
    #[test]
    fn the_ids_are_those_on_disk() {
        let on_disk = [
            "tokens-1000000", "tokens-25000000", "tokens-150000000", "tokens-500000000", "tokens-2000000000", "tokens-20000000000", "tokens-200000000000",
            "outputTokens-100000", "outputTokens-3000000", "outputTokens-15000000", "outputTokens-60000000", "outputTokens-200000000", "outputTokens-2000000000",
            "cacheTokens-100000000", "cacheTokens-1000000000", "cacheTokens-5000000000", "cacheTokens-15000000000", "cacheTokens-60000000000", "cacheTokens-600000000000",
            "sessions-1", "sessions-5", "sessions-25", "sessions-80", "sessions-250", "sessions-2500",
            "spendUsd-10", "spendUsd-100", "spendUsd-500", "spendUsd-1500", "spendUsd-5000", "spendUsd-50000",
            "dayTokens-1000000", "dayTokens-10000000", "dayTokens-100000000", "dayTokens-1000000000",
            "daySessions-5", "daySessions-15", "daySessions-40",
            "dayProviders-4",
            "sessionTokens-10000000", "sessionTokens-100000000", "sessionTokens-1000000000",
            "sessionTurns-100",
            "sessionHours-8",
            "sessionSpendUsd-100",
            "streakDays-1", "streakDays-3", "streakDays-14", "streakDays-45", "streakDays-90",
            "providers-2", "providers-3", "providers-4",
            "models-3", "models-10", "models-25",
            "workspaces-2", "workspaces-5", "workspaces-10",
        ];
        assert_eq!(tiers().iter().map(Tier::id).collect::<Vec<_>>(), on_disk);
    }

    #[test]
    fn a_ladder_climbs() {
        for ladder in &LADDERS {
            let tiers = ladder.tiers();
            assert!(tiers.windows(2).all(|pair| pair[0].threshold < pair[1].threshold), "{:?}", ladder.metric);
            assert!(tiers.windows(2).all(|pair| pair[0].rarity <= pair[1].rarity), "{:?}", ladder.metric);
        }
    }

    /// No pace tells how rare these are, so each says it for itself; how rare
    /// a streak is follows from its days.
    #[test]
    fn a_step_that_is_not_paced_is_as_rare_as_it_says() {
        let rarities = |metric: Metric| tiers().into_iter().filter(|tier| tier.metric == metric).map(|tier| tier.rarity).collect::<Vec<_>>();
        assert_eq!(rarities(Metric::DayTokens), [Common, Uncommon, Epic, Legendary]);
        assert_eq!(rarities(Metric::DaySessions), [Common, Epic, Legendary]);
        assert_eq!(rarities(Metric::SessionTokens), [Rare, Epic, Legendary]);
        assert_eq!(rarities(Metric::SessionTurns), [Uncommon]);
        for metric in [Metric::DayProviders, Metric::SessionHours, Metric::SessionSpendUsd] {
            assert_eq!(rarities(metric), [Rare], "{metric:?}");
        }
        assert_eq!(rarities(Metric::Providers), [Common, Uncommon, Rare], "it ends where there are no more of them");
        assert_eq!(rarities(Metric::Models), [Common, Uncommon, Epic]);
        assert_eq!(rarities(Metric::Workspaces), [Common, Uncommon, Rare]);
        assert_eq!(rarities(Metric::StreakDays), [Common, Uncommon, Rare, Epic, Legendary]);
    }

    /// A threshold that moves must not change how rare its step is unnoticed.
    #[test]
    fn what_adds_up_day_by_day_has_one_step_of_each_rarity_and_its_top_again() {
        for ladder in LADDERS.iter().filter(|ladder| matches!(ladder.steps, Paced { .. })) {
            let (first, again): (Vec<Tier>, Vec<Tier>) = ladder.tiers().into_iter().partition(|tier| tier.repeat.is_none());
            assert_eq!(first.iter().map(|tier| tier.rarity).collect::<Vec<_>>(), [Common, Uncommon, Rare, Epic, Legendary], "{:?}", ladder.metric);
            assert!(again.iter().all(|tier| tier.rarity == Legendary));
            assert_eq!(again.iter().filter_map(|tier| tier.repeat).collect::<Vec<_>>(), (2..2 + again.len() as u32).collect::<Vec<_>>());
        }
    }
}

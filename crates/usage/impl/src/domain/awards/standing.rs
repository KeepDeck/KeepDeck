//! How the awards stand, for whoever shows them: what was won, and how far it
//! is to the next one of each ladder.

use std::collections::BTreeSet;

use serde::Serialize;
use ts_rs::TS;

use super::catalogue::{Metric, Rarity, Tier, LADDERS};
use super::measures::Measured;

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageAwards")]
pub struct Awards {
    /// In their order.
    pub ladders: Vec<LadderStanding>,
    /// The next award of each ladder that has one, by id, the nearest first.
    pub nearest: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageLadder")]
pub struct LadderStanding {
    pub metric: Metric,
    pub value: f64,
    /// How much of the value was read from the cache, where it counts tokens
    /// of every kind.
    pub cache_reads: Option<f64>,
    /// The lowest first.
    pub tiers: Vec<TierStanding>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageTier")]
pub struct TierStanding {
    pub award: Award,
    pub stands: Stands,
}

/// An award as it is told: its words and its icon are the page's.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageAward")]
pub struct Award {
    pub id: String,
    pub metric: Metric,
    #[ts(type = "number")]
    pub threshold: u64,
    pub rarity: Rarity,
    /// Which time the top of its ladder is won.
    pub repeat: Option<u32>,
}

impl From<Tier> for Award {
    fn from(tier: Tier) -> Award {
        let Tier { metric, threshold, rarity, repeat } = tier;
        Award { id: tier.id(), metric, threshold, rarity, repeat }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageTierStands")]
pub enum Stands {
    /// `at` is when, unix ms; none where the ledger no longer says.
    Won { at: Option<f64> },
    /// The lowest one of its ladder that was not won.
    Next,
    Later,
}

/// `won` are the ids of all that was ever won: one the ledger no longer
/// earns is among them.
pub fn standing(measured: &Measured, won: &BTreeSet<String>) -> Awards {
    let mut nearest: Vec<(f64, String)> = Vec::new();
    let ladders = LADDERS.iter().zip(&measured.standings).map(|(ladder, standing)| {
        let mut is_next = true;
        let tiers = ladder.tiers().into_iter().enumerate().map(|(step, tier)| {
            let award = Award::from(tier);
            let stands = if won.contains(&award.id) {
                Stands::Won { at: standing.reached.get(step).copied() }
            } else if std::mem::take(&mut is_next) {
                nearest.push((standing.value / tier.threshold as f64, award.id.clone()));
                Stands::Next
            } else {
                Stands::Later
            };
            TierStanding { award, stands }
        });
        LadderStanding { metric: standing.metric, value: standing.value, cache_reads: standing.cache_reads, tiers: tiers.collect() }
    });
    let ladders = ladders.collect();
    // Of two as near as each other the one whose ladder comes first.
    nearest.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    Awards { ladders, nearest: nearest.into_iter().map(|(_, id)| id).collect() }
}

#[cfg(test)]
mod tests {
    use super::super::measures::Standing;
    use super::*;

    /// A ledger that has come this far on some ladders, and nowhere else.
    fn measured(so_far: &[(Metric, f64, &[f64])]) -> Measured {
        let standings = LADDERS.iter().map(|ladder| {
            let (value, reached) = so_far.iter().find(|(metric, ..)| *metric == ladder.metric).map_or((0.0, &[][..]), |(_, value, reached)| (*value, *reached));
            Standing { metric: ladder.metric, value, cache_reads: None, reached: reached.to_vec() }
        });
        Measured { standings: standings.collect(), by_utc: BTreeSet::new() }
    }

    fn of(awards: &Awards, metric: Metric) -> Vec<Stands> {
        awards.ladders.iter().find(|ladder| ladder.metric == metric).unwrap().tiers.iter().map(|tier| tier.stands).collect()
    }

    fn ids(of: &[&str]) -> BTreeSet<String> {
        of.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn what_was_won_is_what_the_machine_says_and_the_ledger_only_dates_it() {
        let measured = measured(&[(Metric::Models, 3.0, &[7.0]), (Metric::Sessions, 5.0, &[1.0, 2.0])]);
        let awards = standing(&measured, &ids(&["models-3", "models-10", "sessions-1"]));
        assert_eq!(of(&awards, Metric::Models), [Stands::Won { at: Some(7.0) }, Stands::Won { at: None }, Stands::Next]);
        assert_eq!(of(&awards, Metric::Sessions)[..3], [Stands::Won { at: Some(1.0) }, Stands::Next, Stands::Later], "not before it was recorded");
    }

    #[test]
    fn the_nearest_come_first_and_of_two_as_near_the_one_of_the_earlier_ladder() {
        let measured = measured(&[(Metric::Sessions, 10.0, &[1.0, 1.0]), (Metric::Providers, 1.0, &[]), (Metric::Workspaces, 1.0, &[]), (Metric::Models, 2.0, &[])]);
        let all: Vec<String> = LADDERS.iter().find(|ladder| ladder.metric == Metric::StreakDays).unwrap().tiers().iter().map(Tier::id).collect();
        let won = all.into_iter().chain(["sessions-1".into(), "sessions-5".into()]).collect();
        let nearest = standing(&measured, &won).nearest;
        assert_eq!(nearest[..4], ["models-3", "providers-2", "workspaces-2", "sessions-25"]);
        assert_eq!(nearest.len(), LADDERS.len() - 1, "a ladder that was climbed has no next one");
    }

    #[test]
    fn it_is_told_in_the_words_of_the_ids() {
        let told = serde_json::to_value(&standing(&measured(&[(Metric::DayTokens, 1e6, &[5.0])]), &ids(&["dayTokens-1000000"])).ladders[5]).unwrap();
        assert_eq!((&told["metric"], &told["cacheReads"]), (&"dayTokens".into(), &serde_json::Value::Null));
        let first = serde_json::json!({ "award": { "id": "dayTokens-1000000", "metric": "dayTokens", "threshold": 1_000_000, "rarity": "common", "repeat": null }, "stands": { "kind": "won", "at": 5.0 } });
        assert_eq!((&told["tiers"][0], &told["tiers"][1]["stands"]), (&first, &serde_json::json!({ "kind": "next" })));
        for ladder in &LADDERS {
            assert_eq!(serde_json::to_value(ladder.metric).unwrap(), ladder.metric.name());
        }
    }
}

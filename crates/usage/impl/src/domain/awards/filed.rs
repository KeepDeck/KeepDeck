//! What the file of the awards says, and what an older one means.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

/// The version this build writes.
///
/// FOR A LATER BUILD: what is new goes into a field beside. `notified` and
/// `kept` stay lists of ids, for this build drops anything else when it
/// writes, and keeps no copy of it.
pub const VERSION: u64 = 5;

/// From this version on the measures are those of today. What a later version
/// changed is how ids are spelt, which wins nothing.
pub const TODAYS_MEASURES: u64 = 4;

/// From this version on the day ladders count in the reader's days.
pub const LOCAL_DAYS: u64 = 3;

/// From this version on the ids are those of the thresholds of today.
const RECALIBRATED: u64 = 2;

/// One file, or a copy of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Filed {
    pub version: u64,
    /// The user was told of these.
    pub notified: BTreeSet<String>,
    /// Those that were won. A file from before this was written has none, and
    /// what the user was told of was won all the same.
    pub kept: BTreeSet<String>,
    /// What a newer build wrote beside it.
    pub beside: Map<String, Value>,
}

impl Filed {
    /// All that were won, by it.
    pub fn won(&self) -> BTreeSet<String> {
        self.kept.union(&self.notified).cloned().collect()
    }

    /// With the ids of today. A recalibrated step has to be carried over once,
    /// by the file's own version: some old ids are also ids of today, of
    /// another step. A renamed one is no id of today, so it is carried over
    /// wherever it stands, also where an older build added it to a newer file.
    pub fn carried(self) -> Filed {
        let recalibrate = self.version < RECALIBRATED;
        let carried = |ids: BTreeSet<String>| {
            ids.into_iter()
                .map(|id| {
                    let id = match recalibrate {
                        true => today(&id).map_or(id, str::to_string),
                        false => id,
                    };
                    renamed(&id).map_or(id, str::to_string)
                })
                .collect()
        };
        Filed { notified: carried(self.notified), kept: carried(self.kept), ..self }
    }
}

/// The ladder of workspaces is that of projects.
const RENAMED: [(&str, &str); 3] = [("workspaces-2", "projects-2"), ("workspaces-5", "projects-5"), ("workspaces-10", "projects-10")];

fn renamed(old: &str) -> Option<&'static str> {
    RENAMED.iter().find(|(from, _)| *from == old).map(|(_, to)| *to)
}

/// The step that took the place of an old one; none for one that stayed.
fn today(old: &str) -> Option<&'static str> {
    MOVED.iter().find(|(from, _)| *from == old).map(|(_, to)| *to)
}

/// The thresholds that moved with version 2. A later move needs a list of its
/// own: a file that went through this one must not go through it again.
const MOVED: [(&str, &str); 24] = [
    ("tokens-10000000", "tokens-25000000"),
    ("tokens-100000000", "tokens-150000000"),
    ("tokens-1000000000", "tokens-500000000"),
    ("tokens-10000000000", "tokens-2000000000"),
    ("tokens-100000000000", "tokens-20000000000"),
    ("tokens-1000000000000", "tokens-200000000000"),
    ("outputTokens-1000000", "outputTokens-100000"),
    ("outputTokens-10000000", "outputTokens-3000000"),
    ("outputTokens-100000000", "outputTokens-15000000"),
    ("outputTokens-1000000000", "outputTokens-60000000"),
    ("cacheTokens-10000000000", "cacheTokens-5000000000"),
    ("sessions-10", "sessions-5"),
    ("sessions-100", "sessions-25"),
    ("sessions-1000", "sessions-80"),
    ("sessions-10000", "sessions-250"),
    ("spendUsd-1", "spendUsd-10"),
    ("spendUsd-10", "spendUsd-100"),
    ("spendUsd-100", "spendUsd-500"),
    ("spendUsd-1000", "spendUsd-1500"),
    ("spendUsd-10000", "spendUsd-5000"),
    ("spendUsd-100000", "spendUsd-50000"),
    ("streakDays-7", "streakDays-1"),
    ("streakDays-30", "streakDays-45"),
    ("streakDays-100", "streakDays-90"),
];

#[cfg(test)]
mod tests {
    use super::super::catalogue::{Ladder, LADDERS};
    use super::*;

    /// Every award there was before version 2, as a file from then may have it.
    const BEFORE: [&str; 53] = [
        "tokens-1000000", "tokens-10000000", "tokens-100000000", "tokens-1000000000", "tokens-10000000000", "tokens-100000000000", "tokens-1000000000000",
        "outputTokens-1000000", "outputTokens-10000000", "outputTokens-100000000", "outputTokens-1000000000",
        "cacheTokens-100000000", "cacheTokens-1000000000", "cacheTokens-10000000000",
        "sessions-1", "sessions-10", "sessions-100", "sessions-1000", "sessions-10000",
        "spendUsd-1", "spendUsd-10", "spendUsd-100", "spendUsd-1000", "spendUsd-10000", "spendUsd-100000",
        "dayTokens-1000000", "dayTokens-10000000", "dayTokens-100000000", "dayTokens-1000000000",
        "daySessions-5", "daySessions-15", "daySessions-40",
        "dayProviders-4",
        "sessionTokens-10000000", "sessionTokens-100000000", "sessionTokens-1000000000",
        "sessionTurns-100",
        "sessionHours-8",
        "sessionSpendUsd-100",
        "streakDays-3", "streakDays-7", "streakDays-14", "streakDays-30", "streakDays-100",
        "providers-2", "providers-3", "providers-4",
        "models-3", "models-10", "models-25",
        "workspaces-2", "workspaces-5", "workspaces-10",
    ];

    fn ids(of: &[&str]) -> BTreeSet<String> {
        of.iter().map(|id| id.to_string()).collect()
    }

    fn filed(version: u64) -> Filed {
        Filed { version, notified: ids(&["spendUsd-10"]), kept: ids(&["spendUsd-1", "of-a-newer-build"]), beside: Map::new() }
    }

    #[test]
    fn an_old_file_has_its_ids_carried_over_by_one_step_and_a_later_one_keeps_them() {
        let old = filed(1).carried();
        assert_eq!((old.notified, old.kept), (ids(&["spendUsd-100"]), ids(&["spendUsd-10", "of-a-newer-build"])));
        assert_eq!(filed(2).carried(), filed(2));
        assert_eq!(filed(2).won(), ids(&["spendUsd-1", "spendUsd-10", "of-a-newer-build"]));
    }

    /// Of any version: an older build puts the old ids into a newer file.
    #[test]
    fn the_awards_of_workspaces_are_those_of_projects_in_both_lists() {
        for version in [1, 4, VERSION] {
            let old = Filed { notified: ids(&["workspaces-2", "workspaces-10", "workspaces-3"]), kept: ids(&["workspaces-5", "sessions-1"]), ..filed(version) };
            let new = old.carried();
            assert_eq!((new.notified, new.kept), (ids(&["projects-2", "projects-10", "workspaces-3"]), ids(&["projects-5", "sessions-1"])), "{version}");
        }
    }

    #[test]
    fn every_old_award_is_one_of_today_or_becomes_one_of_its_own_ladder() {
        let known: BTreeSet<String> = LADDERS.iter().flat_map(Ladder::tiers).map(|tier| tier.id()).collect();
        for id in BEFORE {
            let carried = Filed { notified: ids(&[id]), ..filed(1) }.carried().notified;
            assert!(carried.iter().all(|id| known.contains(id)), "{id} is lost");
        }
        let ladder = |id: &'static str| id.split_once('-').map(|(ladder, _)| ladder);
        for (from, to) in MOVED {
            assert!(BEFORE.contains(&from), "{from} never was one");
            assert_eq!(ladder(from), ladder(to));
        }
    }
}

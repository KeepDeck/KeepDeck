//! Which workspace a row of the ledger belongs to.
//!
//! A workspace's id is `ws-` and a random token, and never used twice. Until
//! 0.33.0 it was `ws-` and a number, and a closed workspace's number went to
//! the next new one: what is booked under one such id can be several
//! workspaces' usage. The folder and the name booked with it tell them apart.
//!
//! - A TOKEN IS THE WORKSPACE, whatever its name and folder.
//! - UNDER A NUMBER THE FOLDER ALWAYS COUNTS: usage of one project shown as
//!   another's is worse than a workspace that moved shown as two.
//! - THE NAME COUNTS ONLY WHILE NUMBERS WERE USED AGAIN. A row from then is
//!   the workspace's own if it has the name of the last such row under its
//!   number and folder; under another name it was an earlier holder's. A row
//!   from later is the workspace's own: a new name is a rename.
//!
//! What no row can tell, and is shown so: a number used again after
//! [`since`], in the same folder, is one workspace; so are two of one folder
//! and name before it; and one renamed before it is two.
//!
//! Nothing that is stored depends on the identity. What is stored of old
//! usage's team is [`teams`]'.

pub mod teams;

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use rpds::RedBlackTreeMapSync as Map;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::figures::index::{candidates, candidates_by, Blocks, Candidates, Change};
use super::model::Place;

/// 16 November 2026, 00:00 UTC, unix ms: the day 0.33.0 came out. No build
/// before it made ids that are never used again.
const TOKENS_CAME: f64 = 1_794_787_200_000.0;

/// What tells one workspace from every other. Its parts stay apart, as a
/// name may hold whatever would divide them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "WorkspaceIdentity")]
pub enum Identity {
    Token { id: String },
    /// The last workspace that had the number, in this folder.
    Number { id: String, folder: String },
    /// One that had the number, in this folder, before it.
    Earlier { id: String, folder: String, name: String },
}

/// A workspace as its rows show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    /// Name and folder, as the row used last has them.
    pub name: String,
    pub folder: String,
    pub first_used: f64,
    pub last_used: f64,
}

/// Keep the original fractional time for ties and the numeric-id boundary.
/// A signed zero has always compared equal to zero.
#[derive(Clone, Copy, Debug)]
struct At(f64);

impl Ord for At {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.partial_cmp(&other.0).unwrap_or_else(|| self.0.total_cmp(&other.0))
    }
}

impl PartialOrd for At {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for At {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for At {}

type Number = (String, String);
type Use = (At, Arc<(String, String)>);

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct IdentityKey<'a> {
    id: &'a str,
    folder: Option<&'a str>,
    earlier_name: Option<&'a str>,
}

impl IdentityKey<'_> {
    fn owned(&self) -> Identity {
        let id = self.id.to_owned();
        match (self.folder, self.earlier_name) {
            (None, _) => Identity::Token { id },
            (Some(folder), None) => Identity::Number { id, folder: folder.to_owned() },
            (Some(folder), Some(name)) => Identity::Earlier { id, folder: folder.to_owned(), name: name.to_owned() },
        }
    }
}

/// Borrow the ledger's strings while assigning one identity to all its rows.
#[derive(Default)]
pub(super) struct Identities<'a>(BTreeMap<IdentityKey<'a>, Arc<Identity>>);

impl<'a> Identities<'a> {
    pub(super) fn get(&self, workspaces: &Workspaces, place: &'a Place, at: f64) -> Arc<Identity> {
        self.0[&workspaces.identity_key(place, at)].clone()
    }
}

/// Every workspace the ledger knows, worked out once for all its rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspaces {
    since: f64,
    holders: Candidates<Number, (At, String)>,
    uses: Candidates<Identity, Use>,
    known: Map<Identity, Workspace>,
}

impl Workspaces {
    pub fn of<'a, I: Iterator<Item = (&'a Place, f64)>>(rows: impl Fn() -> I, totals_since: f64, now: f64) -> Workspaces {
        Self::indexed(rows, totals_since, now).0
    }

    pub(super) fn indexed<'a, I: Iterator<Item = (&'a Place, f64)>>(
        rows: impl Fn() -> I,
        totals_since: f64,
        now: f64,
    ) -> (Self, Identities<'a>) {
        let since = since(totals_since, now);
        let holders = candidates(rows().filter_map(|(place, at)| holder_candidate(place, at, since)));
        let mut workspaces = Workspaces { since, holders, uses: Map::default(), known: Map::default() };
        let mut identities = Identities::default();
        let mut previous = None;
        let uses = rows().map(|(place, at)| {
            let key = workspaces.identity_key(place, at);
            let value = usage(place, at, previous.as_ref());
            previous = Some(value.1.clone());
            (key, value)
        });
        workspaces.uses = candidates_by(uses, |key| {
            let identity = key.owned();
            identities.0.insert(key, Arc::new(identity.clone()));
            identity
        });
        workspaces.known = workspaces.uses.iter().map(|(key, uses)| (key.clone(), workspace(uses))).collect();
        (workspaces, identities)
    }

    /// The newest name before the cutoff owns the number. If it changes,
    /// even untouched rows can change workspace and need to be read again.
    pub(super) fn updated<'a>(
        &self,
        changes: impl Iterator<Item = (Change, &'a Place, f64)> + Clone,
        totals_since: f64,
        now: f64,
    ) -> Option<Self> {
        if self.since != since(totals_since, now) {
            return None;
        }
        let mut next = self.clone();
        let numbers = changes.clone().filter_map(|(change, place, at)| next.holder_changed(change, place, at)).collect::<Vec<_>>();
        for number in numbers {
            if self.holder(&number).is_some_and(|before| Some(before) != next.holder(&number)) {
                return None;
            }
        }
        for (change, place, at) in changes {
            next.usage_changed(change, place, at);
        }
        Some(next)
    }

    fn holder_changed(&mut self, change: Change, place: &Place, at: f64) -> Option<Number> {
        let (key, value) = holder_candidate(place, at, self.since)?;
        change.apply(&mut self.holders, key.clone(), value);
        Some(key)
    }

    fn holder(&self, number: &Number) -> Option<&str> {
        let ((_, name), _) = self.holders.get(number)?.last()?;
        Some(name)
    }

    fn usage_changed(&mut self, change: Change, place: &Place, at: f64) {
        let identity = self.identity(place, at);
        change.apply(&mut self.uses, identity.clone(), usage(place, at, None));
        if let Some(uses) = self.uses.get(&identity) {
            self.known.insert_mut(identity, workspace(uses));
        } else {
            self.known.remove_mut(&identity);
        }
    }

    /// Whose the row is that happened at `place` at `at`.
    pub fn identity(&self, place: &Place, at: f64) -> Identity {
        let id = place.workspace_id.clone();
        if !is_number(&id) {
            return Identity::Token { id };
        }
        let number = (id, place.workspace_cwd.clone());
        let earlier = at < self.since && self.was_held_by_another(&number, &place.workspace_name);
        let (id, folder) = number;
        if earlier {
            Identity::Earlier { id, folder, name: place.workspace_name.clone() }
        } else {
            Identity::Number { id, folder }
        }
    }

    fn identity_key<'a>(&self, place: &'a Place, at: f64) -> IdentityKey<'a> {
        let id = place.workspace_id.as_str();
        if !is_number(id) {
            return IdentityKey { id, folder: None, earlier_name: None };
        }
        let earlier = at < self.since
            && self.was_held_by_another(&(place.workspace_id.clone(), place.workspace_cwd.clone()), &place.workspace_name);
        IdentityKey { id, folder: Some(&place.workspace_cwd), earlier_name: earlier.then_some(place.workspace_name.as_str()) }
    }

    fn was_held_by_another(&self, number: &Number, name: &str) -> bool {
        self.holder(number).is_some_and(|holder| holder != name)
    }

    pub fn known(&self) -> &Map<Identity, Workspace> {
        &self.known
    }
}

fn holder_candidate(place: &Place, at: f64, since: f64) -> Option<(Number, (At, String))> {
    (at < since && is_number(&place.workspace_id)).then(|| {
        let number = (place.workspace_id.clone(), place.workspace_cwd.clone());
        (number, (At(at), place.workspace_name.clone()))
    })
}

fn usage(place: &Place, at: f64, previous: Option<&Arc<(String, String)>>) -> Use {
    let details = match previous {
        Some(held) if held.0 == place.workspace_cwd && held.1 == place.workspace_name => held.clone(),
        _ => Arc::new((place.workspace_cwd.clone(), place.workspace_name.clone())),
    };
    (At(at), details)
}

fn workspace(uses: &Blocks<Use, usize>) -> Workspace {
    let ((first, _), _) = uses.first().expect("non-empty uses");
    let ((last, details), _) = uses.last().expect("non-empty uses");
    let (folder, name) = details.as_ref();
    Workspace { name: name.clone(), folder: folder.clone(), first_used: first.0, last_used: last.0 }
}

/// From when on a number is no longer used again: the day tokens came, or
/// the day this store was first opened by a build that keeps running totals,
/// if that was later — whoever came from an older build got tokens no sooner.
/// One that lies ahead of the clock says nothing.
fn since(totals_since: f64, now: f64) -> f64 {
    match totals_since <= now {
        true => TOKENS_CAME.max(totals_since),
        false => TOKENS_CAME,
    }
}

/// `ws-` and digits only. A token can come out so by chance, and is then told
/// by its folder too.
fn is_number(id: &str) -> bool {
    id.strip_prefix("ws-").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
    /// The clock: 22 December.
    const NOW: f64 = nov(52);
    /// A store that kept running totals before tokens came.
    const EARLY: f64 = nov(1);

    /// The start of a day of November 2026; the 31st is 1 December.
    const fn nov(day: i32) -> f64 {
        TOKENS_CAME + (day - 16) as f64 * DAY
    }

    type Used<'a> = (&'a str, &'a str, &'a str, f64);

    fn place((id, folder, name, _): Used) -> Place {
        Place {
            workspace_id: id.into(),
            workspace_name: name.into(),
            workspace_cwd: folder.into(),
            pane_id: "pane-1".into(),
            pane_name: "claude".into(),
            worktree: None,
            team: None,
        }
    }

    fn told(rows: &[Used], totals_since: f64) -> Workspaces {
        let places: Vec<(Place, f64)> = rows.iter().map(|row| (place(*row), row.3)).collect();
        Workspaces::of(|| places.iter().map(|(place, at)| (place, *at)), totals_since, NOW)
    }

    fn count(rows: &[Used]) -> usize {
        told(rows, EARLY).known().size()
    }

    fn number(id: &str, folder: &str) -> Identity {
        Identity::Number { id: id.into(), folder: folder.into() }
    }

    fn earlier(id: &str, folder: &str, name: &str) -> Identity {
        Identity::Earlier { id: id.into(), folder: folder.into(), name: name.into() }
    }

    fn workspace(name: &str, folder: &str, first_used: f64, last_used: f64) -> Workspace {
        Workspace { name: name.into(), folder: folder.into(), first_used, last_used }
    }

    #[test]
    fn a_token_is_one_workspace_whatever_its_name_and_folder() {
        assert_eq!(count(&[("ws-k3x9", "/a", "A", nov(20)), ("ws-p7q2", "/a", "A", nov(20))]), 2, "two of one name");
        assert_eq!(count(&[("ws-k3x9", "/a", "A", nov(20)), ("ws-p7q2", "/a", "A", nov(25))]), 2, "closed and made again");
        assert_eq!(count(&[("ws-k3x9", "/a", "A", nov(20)), ("ws-k3x9", "/a", "B", nov(21))]), 1, "renamed");
        assert_eq!(count(&[("ws-k3x9", "/a", "A", nov(20)), ("ws-k3x9", "/b", "A", nov(21))]), 1, "moved");
        assert_eq!(count(&[("ws-k3x9", "/a", "A", nov(2)), ("ws-k3x9", "/b", "B", nov(3))]), 1, "whatever the clock said");
    }

    #[test]
    fn only_digits_alone_are_a_number() {
        assert!(is_number("ws-3") && is_number("ws-41720935"));
        assert!(!["ws-", "ws-3a", "ws-a3", "ws-3-4", "ws-٣", "3", "team-3", ""].into_iter().any(is_number));
    }

    #[test]
    fn two_folders_under_one_number_are_two_workspaces() {
        assert_eq!(count(&[("ws-3", "/a", "A", nov(20)), ("ws-3", "/b", "A", nov(21))]), 2);
        assert_eq!(count(&[("ws-3", "/a", "A", nov(10)), ("ws-3", "/b", "A", nov(11))]), 2);
    }

    #[test]
    fn a_workspace_not_used_since_and_then_renamed_is_one() {
        let workspaces = told(&[("ws-3", "/a", "A", nov(10)), ("ws-3", "/a", "B", nov(20))], EARLY);
        assert_eq!(workspaces.known(), &[(number("ws-3", "/a"), workspace("B", "/a", nov(10), nov(20)))].into_iter().collect::<Map<_, _>>());
    }

    /// Two of one name are shown as one, and that is known: nothing in the rows
    /// tells them apart.
    #[test]
    fn each_that_had_the_number_before_is_a_workspace_of_its_own() {
        let workspaces = told(
            &[
                ("ws-3", "/a", "A", nov(1)),
                ("ws-3", "/a", "A", nov(2)),
                ("ws-3", "/a", "B", nov(3)),
                ("ws-3", "/a", "C", nov(4)),
                ("ws-3", "/a", "D", nov(20)),
            ],
            EARLY,
        );
        let known: Map<_, _> = [
            (earlier("ws-3", "/a", "A"), workspace("A", "/a", nov(1), nov(2))),
            (earlier("ws-3", "/a", "B"), workspace("B", "/a", nov(3), nov(3))),
            (number("ws-3", "/a"), workspace("D", "/a", nov(4), nov(20))),
        ].into_iter().collect();
        assert_eq!(workspaces.known(), &known);
        let of = |name, at| workspaces.identity(&place(("ws-3", "/a", name, at)), at);
        assert_eq!([of("A", nov(1)), of("C", nov(4)), of("A", nov(20))], [earlier("ws-3", "/a", "A"), number("ws-3", "/a"), number("ws-3", "/a")]);
    }

    #[test]
    fn numbers_were_used_again_until_the_store_was_opened_by_a_build_with_tokens() {
        let rows = [("ws-3", "/a", "A", nov(20)), ("ws-3", "/a", "B", nov(35))];
        assert_eq!(told(&rows, nov(40)).known().size(), 2, "updated on 10 December");
        let rows = [("ws-3", "/a", "A", nov(17)), ("ws-3", "/a", "B", nov(18))];
        assert_eq!(told(&rows, EARLY).known().size(), 1, "never before tokens came");
        assert_eq!(told(&[("ws-3", "/a", "A", nov(10)), ("ws-3", "/a", "B", nov(12))], EARLY).known().size(), 2, "and not only until the totals");
    }

    #[test]
    fn without_a_day_the_store_was_opened_it_is_the_day_tokens_came() {
        let rows = [("ws-3", "/a", "A", nov(10)), ("ws-3", "/a", "B", nov(11)), ("ws-3", "/a", "C", nov(20)), ("ws-3", "/a", "D", nov(35))];
        // One that is missing or cannot be read comes as 0.
        for unknown in [0.0, NOW + 1.0, f64::INFINITY, f64::NAN] {
            assert_eq!(told(&rows, unknown).known().size(), 2, "{unknown}");
        }
        assert_eq!(told(&rows, NOW).known().size(), 4, "today is a day like any other");
    }

    #[test]
    fn a_row_of_that_very_instant_is_from_later() {
        assert_eq!(count(&[("ws-3", "/a", "A", TOKENS_CAME - 1.0), ("ws-3", "/a", "B", TOKENS_CAME)]), 1);
        assert_eq!(count(&[("ws-3", "/a", "A", TOKENS_CAME - 2.0), ("ws-3", "/a", "B", TOKENS_CAME - 1.0)]), 2);
    }

    #[test]
    fn the_order_of_the_rows_does_not_matter() {
        let mut rows = vec![
            ("ws-3", "/a", "A", nov(5)),
            // Two last ones at one instant.
            ("ws-3", "/a", "B", nov(9)),
            ("ws-3", "/a", "C", nov(9)),
            // And three at one instant under a token.
            ("ws-k3x9", "/a", "X", nov(20)),
            ("ws-k3x9", "/b", "W", nov(20)),
            ("ws-k3x9", "/b", "V", nov(20)),
        ];
        let expected = told(&rows, EARLY);
        assert_eq!(expected.identity(&place(rows[2]), nov(9)), number("ws-3", "/a"));
        assert_eq!(expected.identity(&place(rows[1]), nov(9)), earlier("ws-3", "/a", "B"));
        assert_eq!(expected.known()[&Identity::Token { id: "ws-k3x9".into() }], workspace("W", "/b", nov(20), nov(20)));
        for _ in 0..rows.len() {
            rows.rotate_left(1);
            assert_eq!(told(&rows, EARLY), expected);
            let reversed: Vec<Used> = rows.iter().rev().copied().collect();
            assert_eq!(told(&reversed, EARLY), expected);
        }
    }

    #[test]
    fn a_name_that_holds_what_would_divide_the_parts_is_still_another() {
        for mark in ["|", "/", " ", ":", "\n", "\0", "\u{1f}"] {
            let (folder, name) = (format!("/a{mark}b"), format!("b{mark}c"));
            let rows = [
                ("ws-3", folder.as_str(), "c", nov(1)),
                ("ws-3", folder.as_str(), "last", nov(2)),
                ("ws-3", "/a", name.as_str(), nov(3)),
                ("ws-3", "/a", "last", nov(4)),
            ];
            assert_eq!(count(&rows), 4, "{mark:?}");
        }
    }
}

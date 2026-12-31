//! The teams' members, rows and forks' arrivals, as the machine changes
//! them: a team's members told, and its row and arrivals reconciled with
//! them; joined with what the file keeps; forgotten with a deck that loaded
//! whole — and what of them goes to disk.

use keepdeck_lifecycle_api::{PaneId, TeamId};

use super::store::Doc;
use super::{Roster, Row, State};
use crate::domain::lead::resize_is_gone;
use crate::domain::shape::{Change, Shape, Step};

impl Row {
    /// Once the last effect of a Focus resize leaves, its Undo target is the
    /// arrangement again. That target retains the order of forks that landed
    /// since the gesture.
    pub(super) fn shape_for(&self, members: &[PaneId]) -> &Shape {
        match (&self.shape, &self.undo) {
            (
                Shape::Custom(tree),
                Some(Step::Shape {
                    before,
                    by: Change::ResizedFocus { original },
                }),
            ) if resize_is_gone(tree, original, members) => before,
            _ => &self.shape,
        }
    }
}

/// What of `state` goes to disk: each team's shape that is not the even
/// grid, and the arrivals.
pub(super) fn doc_of(state: &State) -> Doc {
    Doc {
        teams: state
            .rows
            .iter()
            .filter(|(_, row)| row.shape != Shape::Even)
            .map(|(team, row)| (team.clone(), row.shape.clone()))
            .collect(),
        arrivals: state
            .arrivals
            .iter()
            .filter(|(_, panes)| !panes.is_empty())
            .map(|(team, panes)| (team.clone(), panes.clone()))
            .collect(),
    }
}

/// While the file is unavailable, keep a fork's source until its saved
/// tree can place it. A fork that already joined and then left no longer
/// needs a place. A partial deck says nothing about an omitted team.
pub(super) fn forget_departed(state: &mut State, rosters: &[Roster], whole_deck: bool) {
    if state.store.settled() {
        return;
    }
    state.arrivals.retain(|team, panes| {
        let Some(before) = state.rosters.get(team) else {
            return true;
        };
        let now = rosters.iter().find(|r| r.team == *team);
        if whole_deck || now.is_some() {
            panes.retain(|pane, _| {
                !before.iter().any(|m| m.pane == *pane)
                    || now.is_some_and(|r| r.members.iter().any(|m| m.pane == *pane))
            });
        }
        !panes.is_empty()
    });
}

/// `roster` told: its team's members now, held — none, the team is gone,
/// and held no more — and its row reconciled with them.
pub(super) fn told(state: &mut State, roster: Roster) {
    let Roster { team, members } = roster;
    if state.rosters.get(&team) != Some(&members)
        && state
            .visibility
            .get_mut(&team)
            .is_some_and(|attempt| !attempt.retain_for_roster(&members))
    {
        state.visibility.remove(&team);
    }
    if members.is_empty() {
        state.rosters.remove(&team);
    } else {
        state.rosters.insert(team.clone(), members);
    }
    // A fork can join the roster before its saved tree is available.
    // Keep its source until read_doc can place it in that tree.
    if state.store.settled() {
        reconcile_team(state, &team);
    }
}

/// `team`'s row reconciled with its members as `state` holds them — its
/// shape, and its step: a previous shape kept if it still differs from the
/// current one, and the members a gesture minimised kept to those still
/// members — and the arrivals of its members taken off: they stand now.
pub(super) fn reconcile_team(state: &mut State, team: &TeamId) {
    let members = state.panes_of(team);
    if let Some(row) = state.rows.get(team).cloned() {
        let shape = state.shape_of(team, &members);
        let undo = match row.undo {
            Some(Step::Shape { before, by }) => {
                let before = state.reconciled(team, &before, &members);
                (before != shape).then_some(Step::Shape { before, by })
            }
            Some(Step::Minimized(panes)) => {
                let kept: Vec<PaneId> = panes
                    .into_iter()
                    .filter(|pane| members.contains(pane))
                    .collect();
                (!kept.is_empty()).then_some(Step::Minimized(kept))
            }
            None => None,
        };
        put(state, team, Row { shape, undo });
    }
    if let Some(panes) = state.arrivals.get_mut(team) {
        panes.retain(|pane, _| !members.contains(pane));
        if panes.is_empty() {
            state.arrivals.remove(team);
        }
    }
}

/// `row` as `team`'s row — none, when it is the even grid with nothing to
/// undo.
pub(super) fn put(state: &mut State, team: &TeamId, row: Row) {
    if row.shape == Shape::Even && row.undo.is_none() {
        state.rows.remove(team);
    } else {
        state.rows.insert(team.clone(), row);
    }
}

/// What the file keeps, `doc`, joined with `state`: a team's row, or an
/// arrival, that `state` holds already is the one that stays.
pub(super) fn join(state: &mut State, doc: &Doc) {
    for (team, shape) in &doc.teams {
        state.rows.entry(team.clone()).or_insert_with(|| Row {
            shape: shape.clone(),
            undo: None,
        });
    }
    for (team, panes) in doc.arrivals.iter().filter(|(_, panes)| !panes.is_empty()) {
        let held = state.arrivals.entry(team.clone()).or_default();
        for (&pane, &after) in panes {
            held.entry(pane).or_insert(after);
        }
    }
}

/// What the deck `state` holds lacks, forgotten: the rows of the teams it
/// does not hold, and the arrivals whose team does not hold their pane —
/// but those `keep` holds to.
pub(super) fn forget(state: &mut State, keep: impl Fn(&TeamId, PaneId) -> bool) {
    let rosters = &state.rosters;
    state.rows.retain(|team, _| rosters.contains_key(team));
    for (team, panes) in &mut state.arrivals {
        let members = rosters.get(team).map_or(&[][..], Vec::as_slice);
        panes.retain(|&pane, _| {
            members.iter().any(|member| member.pane == pane) || keep(team, pane)
        });
    }
    state.arrivals.retain(|_, panes| !panes.is_empty());
}

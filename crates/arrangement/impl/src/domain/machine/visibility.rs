//! A visibility command is provisional until the page's deck write lands.
//! Keep the accepted fact and its reply until a retry would be stale.

use super::{rows, unchanged, AskId, Effect, Member, Outcome, Row, Shape, State, Step, UndoKind};
use keepdeck_fsm::{stay, to, Next};
use keepdeck_lifecycle_api::{PaneId, TeamId};
use serde::Serialize;
use std::collections::BTreeSet;
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Visibility {
    Hide,
    Show,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct VisibilityCommand {
    #[ts(type = "number")]
    pub attempt: u64,
    pub change: Visibility,
    pub panes: Vec<PaneId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisibilityAttempt {
    Pending(VisibilityCommand),
    Written {
        attempt: u64,
        panes: Vec<PaneId>,
        outcome: Outcome,
    },
}

impl VisibilityAttempt {
    /// A pending write can still land for the members who stayed. A completed
    /// write answered for the old roster, so its reply can no longer be replayed.
    pub(super) fn retain_for_roster(&mut self, members: &[Member]) -> bool {
        match self {
            Self::Pending(command) => {
                command
                    .panes
                    .retain(|pane| members.iter().any(|m| m.pane == *pane));
                !command.panes.is_empty()
            }
            Self::Written { .. } => false,
        }
    }
}

pub(super) fn request(
    state: &State,
    ask: AskId,
    team: &TeamId,
    change: Visibility,
    mut panes: Vec<PaneId>,
) -> Next<State, Effect> {
    let members = state.panes_of(team);
    let mut seen = BTreeSet::new();
    panes.retain(|pane| members.contains(pane) && seen.insert(*pane));
    if panes.is_empty() {
        return unchanged(ask, None);
    }
    let command = VisibilityCommand {
        attempt: ask.0,
        change,
        panes,
    };
    let mut next = state.clone();
    next.visibility
        .insert(team.clone(), VisibilityAttempt::Pending(command.clone()));
    to(next).run(Effect::Answer {
        ask,
        outcome: Outcome::Visibility(command),
    })
}

pub(super) fn written(
    state: &State,
    ask: AskId,
    team: &TeamId,
    attempt: u64,
    panes: Vec<PaneId>,
) -> Next<State, Effect> {
    let command = match state.visibility.get(team) {
        Some(VisibilityAttempt::Pending(command)) if command.attempt == attempt => command,
        Some(VisibilityAttempt::Written {
            attempt: accepted,
            panes: fact,
            outcome,
        }) if *accepted == attempt && *fact == panes => {
            return stay().run(Effect::Answer {
                ask,
                outcome: outcome.clone(),
            });
        }
        _ => return unchanged(ask, None),
    };
    let (confirmed, remaining): (Vec<_>, Vec<_>) = command
        .panes
        .iter()
        .copied()
        .partition(|p| panes.contains(p));
    let mut next = state.clone();
    if confirmed.is_empty() {
        next.visibility.remove(team);
        return to(next).run(Effect::Answer {
            ask,
            outcome: Outcome::Unchanged { lead: None },
        });
    }
    let mut row = state.rows.get(team).cloned().unwrap_or(Row {
        shape: Shape::Even,
        undo: None,
    });
    let outcome = match command.change {
        Visibility::Hide => {
            row.undo = Some(Step::Minimized(confirmed.clone()));
            Outcome::Applied {
                step: UndoKind::Minimized { panes: confirmed },
            }
        }
        Visibility::Show => {
            row.undo = (!remaining.is_empty()).then_some(Step::Minimized(remaining));
            Outcome::Undone { unhide: confirmed }
        }
    };
    next.visibility.insert(
        team.clone(),
        VisibilityAttempt::Written {
            attempt,
            panes,
            outcome: outcome.clone(),
        },
    );
    rows::put(&mut next, team, row);
    to(next).run(Effect::Answer { ask, outcome })
}

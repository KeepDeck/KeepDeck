//! A visibility command is provisional until the page's deck write lands.
//! A newer attempt replaces an unanswered one. A new deck handshake or a
//! change of the team's Undo step invalidates any outstanding command.

use super::{rows, unchanged, AskId, Effect, Outcome, Row, Shape, State, Step, UndoKind};
use keepdeck_fsm::{to, Next};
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
    next.visibility.insert(team.clone(), command.clone());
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
    panes: &[PaneId],
) -> Next<State, Effect> {
    let Some(command) = state.visibility.get(team).filter(|c| c.attempt == attempt) else {
        return unchanged(ask, None);
    };
    let (confirmed, remaining): (Vec<_>, Vec<_>) = command
        .panes
        .iter()
        .copied()
        .partition(|p| panes.contains(p));
    let mut next = state.clone();
    next.visibility.remove(team);
    let mut row = state.rows.get(team).cloned().unwrap_or(Row {
        shape: Shape::Even,
        undo: None,
    });
    let outcome = match command.change {
        Visibility::Hide if !confirmed.is_empty() => {
            row.undo = Some(Step::Minimized(confirmed.clone()));
            Outcome::Applied {
                step: UndoKind::Minimized { panes: confirmed },
            }
        }
        Visibility::Show if !confirmed.is_empty() => {
            row.undo = (!remaining.is_empty()).then_some(Step::Minimized(remaining));
            Outcome::Undone { unhide: confirmed }
        }
        _ => Outcome::Unchanged { lead: None },
    };
    rows::put(&mut next, team, row);
    to(next).run(Effect::Answer { ask, outcome })
}

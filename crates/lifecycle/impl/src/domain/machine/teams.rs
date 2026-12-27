//! Team controls are decided together from one lifecycle snapshot. The
//! projection and the command both use these same per-member decisions.
use super::snapshot::{team_phase, TeamPhase};
use super::start::{AgentLifecycle, StartFacts, StartView, SuspendBlock};
use super::{capture, start, Fx, PaneId, State, TeamId};
use crate::domain::model::{MemberDecision, Refusal, StartIdle, TeamAction};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamControls {
    pub suspend: Cohort<SuspendBlock>,
    pub resume: Cohort<ResumeBlock>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Cohort<T> {
    pub take: Vec<PaneId>,
    pub skip: Vec<MemberBlock<T>>,
}

impl<T> Default for Cohort<T> {
    fn default() -> Self {
        Self { take: Vec::new(), skip: Vec::new() }
    }
}

impl<T> Cohort<T> {
    fn include(&mut self, pane: PaneId, refusal: Option<T>) {
        match refusal {
            None => self.take.push(pane),
            Some(reason) => self.skip.push(MemberBlock::Pane(reason)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "lifecycle/")]
pub enum MemberBlock<T> {
    Team(TeamWait),
    Pane(T),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamWait {
    Settling,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum ResumeBlock {
    Archived,
    Provisioning,
    Running,
    Unavailable,
    Blocked,
    Waking,
    Remote,
}

fn changing(status: AgentLifecycle) -> bool {
    use AgentLifecycle::*;
    matches!(status, Starting | Restarting | Stopping | Suspending | Closing | Unconfirmed)
}

pub(super) fn controls(state: &State, facts: &StartFacts, views: &BTreeMap<PaneId, StartView>) -> BTreeMap<TeamId, TeamControls> {
    // Group once, retaining the lifecycle's stable member order.
    let mut groups = BTreeMap::<&TeamId, BTreeSet<PaneId>>::new();
    for (&id, pane) in &state.world.panes {
        groups.entry(&pane.team).or_default().insert(id);
    }
    for (&id, fact) in &facts.panes {
        groups.entry(&fact.team).or_default().insert(id);
    }
    let mut result = BTreeMap::new();
    for (team, owner) in &state.world.teams {
        let members = groups.remove(team).unwrap_or_default();
        let provisioning = matches!(team_phase(state, team), Some(TeamPhase::Creating | TeamPhase::Failed));
        let archived = capture::put_away(state, &owner.workspace);
        let mut actions = TeamControls::default();
        // Wait for both owners to agree on membership. A partial snapshot
        // must never offer a command for a seat that has moved elsewhere.
        let settling = members.iter().any(|id| {
            let (Some(row), Some(fact), Some(view)) = (state.world.panes.get(id), facts.panes.get(id), views.get(id)) else { return true };
            row.team != *team || fact.team != *team || row.workspace != owner.workspace || fact.workspace != owner.workspace || fact.remote != row.remote
                || (!provisioning && changing(view.status))
        });
        for id in members {
            if settling {
                actions.suspend.skip.push(MemberBlock::Team(TeamWait::Settling));
                actions.resume.skip.push(MemberBlock::Team(TeamWait::Settling));
                continue;
            }
            let fact = &facts.panes[&id];
            let view = &views[&id];
            actions.suspend.include(id, view.actions.suspend_block);
            let block = match fact.idle {
                _ if archived => Some(ResumeBlock::Archived),
                _ if provisioning => Some(ResumeBlock::Provisioning),
                StartIdle::Ready => Some(ResumeBlock::Running),
                _ if !facts.catalog_ready => {
                    actions.resume.skip.push(MemberBlock::Team(TeamWait::Settling));
                    continue;
                }
                _ if !fact.available => Some(ResumeBlock::Unavailable),
                _ if view.missing_dir.is_some() => Some(ResumeBlock::Blocked),
                StartIdle::Waking { .. } => Some(ResumeBlock::Waking),
                _ if fact.remote => Some(ResumeBlock::Remote),
                _ if !view.actions.can_wake => {
                    actions.resume.skip.push(MemberBlock::Team(TeamWait::Settling));
                    continue;
                }
                _ => None,
            };
            actions.resume.include(id, block);
        }
        result.insert(team.clone(), actions);
    }
    result
}

/// Decide the whole group before changing its first member. The newly
/// accepted transition would otherwise make its siblings wait. No other
/// event can enter the machine during this decision.
pub(super) fn apply(state: &mut State, instance: &str, team: &TeamId, action: TeamAction, named: Vec<PaneId>, fx: &mut Fx) -> Vec<MemberDecision> {
    let eligible = start::projection(state)
        .and_then(|mut projection| projection.teams.remove(team))
        .map(|controls| match action {
            TeamAction::Suspend => controls.suspend.take,
            TeamAction::Resume => controls.resume.take,
        })
        .unwrap_or_default()
        .into_iter()
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let mut decisions = Vec::new();
    for pane in named {
        if !seen.insert(pane) {
            continue;
        }
        let current = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane));
        let member = state.world.panes.get(&pane).filter(|row| row.team == *team);
        let refusal = match member {
            None => Some(Refusal::NotFound),
            Some(_) if !current.is_some_and(|fact| fact.instance == instance && fact.team == *team) => Some(Refusal::NotFound),
            Some(_) if !eligible.contains(&pane) => Some(Refusal::Busy),
            Some(row) => match action {
                TeamAction::Suspend => {
                    capture::suspend_member(state, row.workspace.clone(), pane);
                    None
                }
                TeamAction::Resume => capture::wake(state, row.workspace.clone(), pane, fx).err(),
            },
        };
        decisions.push(MemberDecision { pane, refusal });
    }
    decisions
}

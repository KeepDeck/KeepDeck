//! Team controls are decided together from one lifecycle snapshot. The
//! projection and the command both use these same per-member decisions.
use super::snapshot::{team_phase, TeamPhase};
use super::start::{AgentLifecycle, StartFacts, StartView, SuspendBlock};
use super::{capture, PaneId, State, TeamId};
use crate::domain::model::StartIdle;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    matches!(status, Starting | Restarting | Suspending | Closing | Unconfirmed)
}

pub(super) fn controls(state: &State, facts: &StartFacts, views: &BTreeMap<PaneId, StartView>) -> BTreeMap<TeamId, TeamControls> {
    // Group once, retaining the lifecycle's stable member order.
    let mut groups = BTreeMap::<&TeamId, Vec<PaneId>>::new();
    for (&id, pane) in &state.world.panes {
        groups.entry(&pane.team).or_default().push(id);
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
            let (Some(fact), Some(view)) = (facts.panes.get(id), views.get(id)) else { return true };
            fact.team != *team || fact.workspace != owner.workspace || fact.remote != state.world.panes[id].remote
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

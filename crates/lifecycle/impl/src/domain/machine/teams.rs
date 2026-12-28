//! Team controls are decided together from one lifecycle snapshot. The
//! projection and the command both use these same per-member decisions.
use super::snapshot::{Reading, TeamPhase};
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

// A member moving between teams counts on both sides until the facts agree.
fn membership<'a>(state: &'a State, facts: &'a StartFacts) -> impl Iterator<Item = (&'a TeamId, PaneId)> {
    state.world.panes.iter().map(|(&id, row)| (&row.team, id))
        .chain(facts.panes.iter().map(|(&id, fact)| (&fact.team, id)))
}

pub(super) fn controls(read: &Reading, facts: &StartFacts, views: &BTreeMap<PaneId, StartView>) -> BTreeMap<TeamId, TeamControls> {
    let mut groups = BTreeMap::<&TeamId, BTreeSet<PaneId>>::new();
    for (team, id) in membership(read.state, facts) {
        groups.entry(team).or_default().insert(id);
    }
    read.state.world.teams.keys().map(|team| {
        let members = groups.remove(team).unwrap_or_default();
        (team.clone(), for_team(read, facts, views, team, members))
    }).collect()
}

fn for_team(read: &Reading, facts: &StartFacts, views: &BTreeMap<PaneId, StartView>, team: &TeamId, members: BTreeSet<PaneId>) -> TeamControls {
    let state = read.state;
    let owner = &state.world.teams[team];
    let provisioning = matches!(read.team_phase(team), Some(TeamPhase::Creating | TeamPhase::Failed));
    let archived = capture::put_away(read, &owner.workspace);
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
    actions
}

/// Recheck all current members, including those omitted by the request,
/// without computing starts or actions for unrelated teams.
fn current_controls(state: &State, team: &TeamId) -> Option<TeamControls> {
    let facts = state.starts.facts.as_ref()?;
    state.world.teams.get(team)?;
    let read = Reading::batch(state);
    let members: BTreeSet<_> = membership(state, facts).filter_map(|(id, pane)| (id == team).then_some(pane)).collect();
    let views = members.iter().filter_map(|&pane| Some((pane, start::pane_view(&read, facts, pane)?))).collect();
    Some(for_team(&read, facts, &views, team, members))
}

/// Decide the whole group before changing its first member. The newly
/// accepted transition would otherwise make its siblings wait. No other
/// event can enter the machine during this decision.
pub(super) fn apply(state: &mut State, instance: &str, team: &TeamId, action: TeamAction, named: Vec<PaneId>, fx: &mut Fx) -> Vec<MemberDecision> {
    let eligible = current_controls(state, team)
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

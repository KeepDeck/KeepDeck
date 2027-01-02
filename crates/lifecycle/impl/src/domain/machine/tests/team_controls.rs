use super::*;
use crate::domain::machine::teams::{MemberBlock, ResumeBlock, TeamControls, TeamWait};

fn controls(sim: &Sim) -> TeamControls {
    snapshot(&sim.state).starts.unwrap().teams.remove(&team("1")).unwrap()
}

fn parked_pair() -> Sim {
    let mut facts = start_facts();
    for pane in facts.panes.values_mut() {
        pane.idle = StartIdle::Parked;
    }
    Sim::starting(facts)
}

#[test]
fn a_team_offers_only_its_own_stable_members_and_uses_their_individual_gates() {
    let mut sim = parked_pair();
    let up = live(&mut sim, 2);
    sim.pane_facts(2, |fact| {
        fact.idle = StartIdle::Ready;
        fact.slot = up;
    });
    let acts = controls(&sim);
    assert_eq!(acts.suspend.take, [PaneId(2)]);
    assert_eq!(acts.resume.take, [PaneId(1)]);
    assert_eq!(acts.suspend.skip, [MemberBlock::Pane(start::SuspendBlock::Stopped)]);
    assert_eq!(acts.resume.skip, [MemberBlock::Pane(ResumeBlock::Running)]);
    sim.pane_facts(1, |fact| fact.available = false);
    assert_eq!(controls(&sim).resume.skip[0], MemberBlock::Pane(ResumeBlock::Unavailable));
    assert_eq!(controls(&sim).suspend.take, [PaneId(2)]);
    sim.state.world.projects.get_mut(&test_project_id()).unwrap().archived = true;
    assert_eq!(controls(&sim).resume.skip, vec![MemberBlock::Pane(ResumeBlock::Archived); 2]);
    assert!(controls(&sim).suspend.take.is_empty());
}

#[test]
fn a_team_resume_leaves_remote_clients_and_missing_folders_to_their_own_controls() {
    let mut sim = parked_pair();
    sim.state.world.panes.get_mut(&PaneId(1)).unwrap().remote = true;
    sim.pane_facts(1, |fact| fact.remote = true);
    let acts = controls(&sim);
    assert_eq!(acts.resume.take, [PaneId(2)]);
    assert_eq!(acts.resume.skip, [MemberBlock::Pane(ResumeBlock::Remote)]);
    let mut missing = held_for_its_folder(1);
    missing.pane_facts(2, |fact| fact.idle = StartIdle::Parked);
    assert_eq!(controls(&missing).resume.skip, [MemberBlock::Pane(ResumeBlock::Blocked)]);
    let mut suspended = suspended_one();
    suspended.pane_facts(2, |fact| fact.idle = StartIdle::Parked);
    assert_eq!(controls(&suspended).resume.take, [PaneId(1), PaneId(2)]);
}

#[test]
fn a_team_waits_for_an_unsettled_member_even_when_its_sibling_is_ready() {
    for case in ["restarting", "unconfirmed", "closing", "starting", "moving", "suspending"] {
        let mut sim = parked_pair();
        match case {
            "moving" => sim.pane_facts(1, |fact| fact.team = team("r")),
            "suspending" => sim = suspending_one(),
            "closing" => { sim.close(close_agent(1)); }
            "starting" => { sim.intent(wake(1)); }
            _ => {
                let (running, _, session) = fresh_and_running();
                sim = running;
                sim.pane_facts(2, |fact| fact.idle = StartIdle::Parked);
                sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
                if case == "unconfirmed" {
                    sim.send(Event::SessionUnconfirmed { session });
                }
            }
        }
        let acts = controls(&sim);
        assert!(acts.resume.take.is_empty() && acts.suspend.take.is_empty(), "{case}: {acts:?}");
        assert_eq!(acts.suspend.skip, vec![MemberBlock::Team(TeamWait::Settling); 2], "{case}");
        assert_eq!(acts.resume.skip, vec![MemberBlock::Team(TeamWait::Settling); 2], "{case}");
        // The unsettled sibling is absent from the request, but the
        // command must still wait for it just as the offer did.
        let answers = act(&mut sim, model::TeamAction::Resume, "ws-a#1", &[2]);
        assert_eq!(answers[0].refusal, Some(Refusal::Busy), "{case}");
    }
}

#[test]
fn an_accepted_resume_is_already_starting_while_the_screen_still_says_suspended() {
    let mut sim = suspended_one();
    let first = sim.intent(wake(1));
    let op = sim.accepted_op(first);
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Starting));
    assert!(controls(&sim).resume.take.is_empty());
    let again = sim.intent(wake(1));
    assert_eq!(sim.accepted_op(again), op);
}

fn act(sim: &mut Sim, action: model::TeamAction, instance: &str, members: &[u64]) -> Vec<model::MemberDecision> {
    let ask = sim.intent(Intent::ControlTeam {
        project: test_project_id(),
        instance: instance.into(),
        team: team("1"),
        action,
        named: members.iter().copied().map(PaneId).collect(),
    });
    let Some(Answer::Members { decisions }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
    decisions
}

#[test]
fn the_group_request_is_bounded_by_its_original_project_and_confirmed_seats() {
    let mut sim = parked_pair();
    let stale = act(&mut sim, model::TeamAction::Resume, "old", &[1, 2]);
    assert!(stale.iter().all(|d| d.refusal == Some(Refusal::NotFound)));
    assert!(sim.steps(1).is_empty() && sim.steps(2).is_empty());
    let result = act(&mut sim, model::TeamAction::Resume, "ws-a#1", &[1, 3, 1, 99]);
    assert_eq!(result.len(), 3);
    assert_eq!(result[0].refusal, None);
    assert_eq!(result[1].refusal, Some(Refusal::NotFound));
    assert_eq!(result[2].refusal, Some(Refusal::NotFound));
    assert!(sim.steps(2).is_empty() && sim.steps(3).is_empty());
    let started = sim.steps(1);
    assert_eq!(started.len(), 1);
    let joined = sim.intent(wake(1));
    assert_eq!(sim.accepted_op(joined), started[0].id.op);
    assert_eq!(sim.steps(1), started);
}

#[test]
fn the_first_member_does_not_make_its_siblings_wait_in_the_same_request() {
    for action in [model::TeamAction::Suspend, model::TeamAction::Resume] {
        let mut sim = parked_pair();
        if action == model::TeamAction::Suspend {
            for id in [1, 2] {
                let up = live(&mut sim, id);
                sim.pane_facts(id, |fact| {
                    fact.slot = up;
                    fact.idle = StartIdle::Ready;
                });
            }
        }
        let answers = act(&mut sim, action, "ws-a#1", &[1, 2]);
        assert_eq!(answers.len(), 2);
        assert!(answers.iter().all(|d| d.refusal.is_none()), "{action:?}: {answers:?}");
        for id in [1, 2] {
            let expected = if action == model::TeamAction::Suspend { AgentLifecycle::Suspending } else { AgentLifecycle::Starting };
            assert_eq!(status_of(&sim, id), Some(expected));
        }
        let again = act(&mut sim, action, "ws-a#1", &[1, 2]);
        assert!(again.iter().all(|d| d.refusal == Some(Refusal::Busy)));
    }
}

#[test]
fn a_member_that_became_unavailable_is_skipped_when_the_request_arrives() {
    let mut sim = parked_pair();
    assert_eq!(controls(&sim).resume.take.len(), 2);
    sim.pane_facts(2, |pane| pane.available = false);
    let answers = act(&mut sim, model::TeamAction::Resume, "ws-a#1", &[2, 1]);
    assert_eq!(answers[0].refusal, Some(Refusal::Busy));
    assert_eq!(answers[1].refusal, None);
    assert!(sim.steps(2).is_empty());
}

#[test]
fn an_arrival_the_world_has_not_seen_yet_holds_both_team_controls() {
    for id in [PaneId(3), PaneId(4)] {
        let mut sim = parked_pair();
        sim.facts(|facts| {
            facts.panes.insert(id, start_pane("1", "/wt/kd-app-1"));
        });
        let team = controls(&sim);
        assert!(team.resume.take.is_empty() && team.suspend.take.is_empty());
        assert_eq!(team.resume.skip.len(), 3);
        let answers = act(&mut sim, model::TeamAction::Resume, "ws-a#1", &[1, 2]);
        assert!(answers.iter().all(|d| d.refusal == Some(Refusal::Busy)));
        assert!(sim.steps(1).is_empty() && sim.steps(2).is_empty());
    }
}

#[test]
fn an_accepted_wake_cannot_hide_a_lost_session_watcher() {
    for mut sim in [parked_pair(), suspended_one()] {
        sim.intent(wake(1));
        assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Starting));
        sim.send(Event::SessionsGone);
        assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Unconfirmed));
        assert!(controls(&sim).resume.take.is_empty());
    }
}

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
    sim.state.world.workspaces.get_mut(&ws()).unwrap().archived = true;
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
                let up = live(&mut sim, 1);
                let Slot::Live { session, .. } = up else { unreachable!() };
                sim.pane_facts(1, |fact| {
                    fact.slot = up;
                    fact.idle = StartIdle::Ready;
                });
                sim.intent(Intent::Restart { workspace: ws(), pane: PaneId(1), mode: RestartMode::Fresh });
                if case == "unconfirmed" {
                    sim.send(Event::SessionUnconfirmed { session });
                }
            }
        }
        let acts = controls(&sim);
        assert!(acts.resume.take.is_empty() && acts.suspend.take.is_empty(), "{case}: {acts:?}");
        assert_eq!(acts.suspend.skip, vec![MemberBlock::Team(TeamWait::Settling); 2], "{case}");
        assert_eq!(acts.resume.skip, vec![MemberBlock::Team(TeamWait::Settling); 2], "{case}");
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

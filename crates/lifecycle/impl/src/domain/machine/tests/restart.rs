use super::*;

fn retire(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::Retire { pane: PaneId(1), .. })
}

#[test]
fn the_exact_running_target_and_a_supported_conversation_are_required_for_resume() {
    for case in ["instance", "run", "input", "slot", "session", "conversation", "unavailable", "unsupported", "unbound", "another process"] {
        let (mut sim, _, session) = resumed_and_running(WakeOrigin::Manual);
        let mut request = sim.restart_request(PaneId(1), RestartMode::Resume);
        let Intent::Restart { target, .. } = &mut request else { unreachable!() };
        assert!(target.can_resume);
        match case {
            "instance" => target.instance.push('x'),
            "run" => target.run = RunId(OpId(999)),
            "input" => target.input += 1,
            "slot" => target.slot = Slot::Empty,
            "session" => {
                let Slot::Live { session, .. } = &mut target.slot else { unreachable!() };
                *session = SessionId(999);
            }
            "conversation" => target.conversation = None,
            "unavailable" => sim.pane_facts(1, |fact| fact.available = false),
            "unsupported" | "unbound" => {
                sim.pane_facts(1, |fact| {
                    if case == "unsupported" { fact.supports_resume = false; } else { fact.conversation = None; }
                });
                request = sim.restart_request(PaneId(1), RestartMode::Resume);
            }
            _ => { sim.appear(own(1), None, Some("/wt/kd-app-1")); }
        }
        let ask = sim.intent(request);
        assert!(sim.refusal(ask).is_some(), "{case}");
        assert!(sim.pending_matching(retire).is_empty(), "{case}");
        assert!(!sim.owed().contains(&Effect::Stop { session }), "{case}");
    }
}

#[test]
fn restart_reappears_only_after_the_extra_session_has_a_confirmed_exit() {
    let (mut sim, _, session) = fresh_and_running();
    let target = view(&sim, 1).unwrap().actions.restart.unwrap();
    let other = sim.appear(own(1), None, Some("/wt/kd-app-1"));
    assert!(view(&sim, 1).unwrap().actions.restart.is_none());
    sim.send(Event::SessionUnconfirmed { session: other });
    assert!(view(&sim, 1).unwrap().actions.restart.is_none());
    for _ in 0..2 {
        sim.send(Event::SessionEnded { session: other });
        assert_eq!(view(&sim, 1).unwrap().actions.restart.as_ref(), Some(&target));
    }
    sim.send(Event::SessionEnded { session });
    assert!(view(&sim, 1).unwrap().actions.restart.is_none());
}

#[test]
fn committing_before_retire_never_leaves_a_process_running_without_its_reports() {
    for case in ["rejected", "timeout", "new input", "unsupported", "new binding", "new process", "unconfirmed"] {
        let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
        let request = sim.restart_request(PaneId(1), RestartMode::Resume);
        let ask = sim.intent(request.clone());
        let op = sim.accepted_op(ask);
        let again = sim.intent(request);
        assert_eq!(sim.refusal(again), Some(Refusal::Busy));
        let due = sim.pending_matching(retire).remove(0);
        assert!(matches!(due.cmd, Cmd::Retire { expected_open: Some(open), .. } if open == launch.open));
        let mut replacement = None;
        match case {
            "rejected" => sim.reply(retire, Outcome::Rejected { why: why("gone") }),
            "timeout" => sim.send(Event::Timer(Timer::Retire { op })),
            "new input" => sim.pane_facts(1, |fact| fact.input += 1),
            "unsupported" => sim.pane_facts(1, |fact| fact.supports_resume = false),
            "new binding" => sim.pane_facts(1, |fact| fact.conversation = None),
            "new process" => replacement = Some(sim.appear(own(1), None, Some("/wt/kd-app-1"))),
            _ => sim.send(Event::SessionUnconfirmed { session }),
        }
        if case == "timeout" {
            assert!(sim.owed().contains(&Effect::Stop { session }));
        }
        sim.send(Event::Answered { id: due.id, outcome: Outcome::Applied { revision: None } });
        assert_eq!(sim.accepted_op(ask), op);
        assert!(sim.owed().contains(&Effect::Stop { session }), "{case}");
        if let Some(session) = replacement {
            assert!(!sim.owed().contains(&Effect::Stop { session }));
        }
        if matches!(case, "new input" | "new binding" | "unsupported") {
            assert!(matches!(sim.stage(1), Some(Stage::Held { cause: Hold::Choose { .. } })));
            assert_eq!(sim.row(1).unwrap().debt, None);
        }
    }
}

#[test]
fn a_role_change_cannot_claim_a_turn_or_an_unknown_activity() {
    use model::SeatActivity::{Started, Working, Waiting};
    let (mut sim, _, session) = fresh_and_running();
    for state in [Some(Started), Some(Working), Some(Waiting), None] {
        let mut change = assign(Some(session));
        let Intent::Reassign { assignment, .. } = &mut change else { unreachable!() };
        assignment.activity = state;
        let ask = sim.intent(change);
        assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
        assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Running));
        assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::RetireSeat { .. })).is_empty());
    }
}

#[test]
fn the_original_run_remains_owned_until_the_page_has_retired_that_exact_seat() {
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    let original = sim.row(1).unwrap().clone();
    let ask = sim.intent(assign(Some(session)));
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::RetireSeat { .. })).remove(0);
    assert!(matches!(due.cmd, Cmd::RetireSeat { terminal, expected_open, .. } if terminal == session && expected_open == launch.open));
    sim.send(Event::Timer(Timer::Retire { op: due.id.op }));
    assert_eq!(sim.answer(ask), None);
    assert!(!sim.owed().contains(&Effect::Stop { session }));
    sim.send(Event::Answered { id: due.id, outcome: Outcome::Rejected { why: why("busy") } });
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    assert_eq!(sim.row(1), Some(&original));
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Running));
    assert!(!sim.owed().contains(&Effect::Stop { session }));
    assert!(sim.pending_matching(|cmd| assigning(cmd) || matches!(cmd, Cmd::Release { .. })).is_empty());
}

#[test]
fn reassigning_the_live_seat_expects_its_inputs_to_change_on_either_side_of_save() {
    for facts_first in [true, false] {
        let (mut sim, _, session) = resumed_and_running(WakeOrigin::Manual);
        let ask = sim.intent(assign(Some(session)));
        sim.drive_leaving(&assigning);
        let changed = |sim: &mut Sim| sim.pane_facts(1, |fact| {
            fact.input += 1;
            fact.conversation = None;
            fact.plan = None;
            fact.slot = Slot::Empty;
        });
        sim.apply(assigning);
        if facts_first { changed(&mut sim); }
        sim.save();
        sim.accepted_op(ask);
        if !facts_first { changed(&mut sim); }
        assert!(matches!(&sim.steps(1)[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "{facts_first}: {:?}", sim.stage(1));
    }
}

#[test]
fn only_explicit_fresh_can_discard_a_conversation_on_the_exit_card() {
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    ended(&mut sim, &launch, session);
    sim.pane_facts(1, |fact| fact.supports_resume = false);
    assert!(!view(&sim, 1).unwrap().actions.can_wake);
    let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Resume));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Starting));
    sim.apply(retire);
    sim.accepted_op(ask);
    let release = |cmd: &Cmd| matches!(cmd, Cmd::Release { expected_open: Some(open), .. } if *open == launch.open);
    sim.drive_leaving(&release);
    sim.apply(release);
    assert!(sim.steps(1).is_empty());
    sim.pane_facts(1, |fact| fact.slot = Slot::Empty);
    assert!(matches!(sim.steps(1)[0].cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, .. }));
}

#[test]
fn rejection_of_release_abandons_the_restart_even_when_the_slot_later_clears() {
    let (mut sim, launch, _) = resumed_and_running(WakeOrigin::Manual);
    sim.intent(sim.restart_request(PaneId(1), RestartMode::Resume));
    let release = |cmd: &Cmd| matches!(cmd, Cmd::Release { expected_open: Some(open), .. } if *open == launch.open);
    sim.drive_leaving(&release);
    sim.reply(release, Outcome::Rejected { why: why("replaced") });
    sim.pane_facts(1, |fact| fact.slot = Slot::Empty);
    assert_eq!(sim.cause(1), Cause::Choose);
    assert!(sim.steps(1).is_empty());
}

#[test]
fn a_replacement_excludes_the_ended_terminal_before_its_own_id_is_known() {
    let (mut sim, _) = restarting_bound(RestartMode::Resume);
    let previous = sim.state.sessions.latest().unwrap();
    let plan = sim.steps(1).remove(0).id;
    sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| pane.plan = Some(plan));
    for _ in 0..2 {
        sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
    }
    assert!(matches!(sim.steps(1)[0].cmd, Cmd::OpenPane { after_terminal: Some(last), .. } if last == previous));
}

#[test]
fn a_failed_resume_cannot_be_retried_as_fresh_or_with_a_different_binding() {
    let (mut sim, _) = restarting_bound(RestartMode::Resume);
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Failed));
    let retry = retry_of(&sim, 1, sim.row(1).unwrap().run);
    sim.pane_facts(1, |fact| {
        fact.conversation = None;
        fact.input += 1;
    });
    let ask = sim.intent(retry);
    assert!(sim.refusal(ask).is_some());
    let ask = sim.intent(wake(1));
    assert!(sim.refusal(ask).is_some());
    assert!(sim.steps(1).is_empty());
}

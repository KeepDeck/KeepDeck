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
fn an_unconfirmed_retirement_or_a_change_before_stopping_leaves_the_process_alone() {
    for case in ["rejected", "timeout", "new input", "unsupported", "new binding", "new slot", "unconfirmed"] {
        let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
        let request = sim.restart_request(PaneId(1), RestartMode::Resume);
        let ask = sim.intent(request.clone());
        assert!(sim.answer(ask).is_none());
        let again = sim.intent(request);
        assert_eq!(sim.refusal(again), Some(Refusal::Busy));
        let due = sim.pending_matching(retire).remove(0);
        assert!(matches!(due.cmd, Cmd::Retire { expected_open: Some(open), .. } if open == launch.open));
        match case {
            "rejected" => sim.reply(retire, Outcome::Rejected { why: why("gone") }),
            "timeout" => sim.send(Event::Timer(Timer::Retire { op: due.id.op })),
            "new input" => sim.pane_facts(1, |fact| fact.input += 1),
            "unsupported" => sim.pane_facts(1, |fact| fact.supports_resume = false),
            "new binding" => sim.pane_facts(1, |fact| fact.conversation = None),
            "new slot" => sim.pane_facts(1, |fact| fact.slot = Slot::Empty),
            _ => sim.send(Event::SessionUnconfirmed { session }),
        }
        sim.send(Event::Answered { id: due.id, outcome: Outcome::Applied { revision: None } });
        assert_eq!(sim.refusal(ask), Some(Refusal::Busy), "{case}");
        assert!(!sim.owed().contains(&Effect::Stop { session }), "{case}");
        assert!(sim.state.ops.values().all(|op| op.teardown().is_none()));
        assert!(sim.row(1).is_none_or(|row| !matches!(row.debt, Some(Debt::Restart { .. }))));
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

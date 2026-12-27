use super::*;

const FOLDER: &str = "/wt/kd-app-1";

fn lease_arm(sim: &mut Sim) -> PermitId {
    let ask = sim.next_ask();
    sim.send(Event::Lease {
        ask,
        lease: LeaseAsk::Arm {
            workspace: ws(),
            dir: Dir::new(FOLDER),
        },
    });
    let Some(Answer::Leased { permit }) = sim.answer(ask) else {
        panic!("{:?}", sim.answer(ask))
    };
    permit
}

fn begin(
    sim: &mut Sim,
    permit: PermitId,
    command: CommandId,
    workspace: WorkspaceId,
    path: &str,
) -> Answer {
    let ask = sim.next_ask();
    sim.send(Event::BeginArm {
        ask,
        permit,
        command,
        workspace,
        dir: Dir::new(path),
    });
    sim.answer(ask).expect("a planting decision")
}

#[test]
fn only_the_current_command_can_spend_a_planting_lease_for_its_own_workspace_and_folder() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(on_screen);
    let command = sim.steps(1).remove(0).id;
    let permit = lease_arm(&mut sim);
    assert!(matches!(
        begin(&mut sim, permit, command, elsewhere(), FOLDER),
        Answer::Refused { .. }
    ));
    assert!(matches!(
        begin(&mut sim, permit, command, ws(), "/repo"),
        Answer::Refused { .. }
    ));
    assert!(matches!(
        admit(&mut sim, permit, 1, FOLDER),
        Answer::Refused { .. }
    ));
    assert_eq!(
        begin(&mut sim, permit, command, ws(), FOLDER),
        Answer::Leased { permit }
    );
    assert!(matches!(
        begin(&mut sim, permit, command, ws(), FOLDER),
        Answer::Refused { .. }
    ));
    sim.send(Event::ArmEnded { permit });
    assert!(matches!(
        begin(&mut sim, permit, command, ws(), FOLDER),
        Answer::Refused { .. }
    ));

    let (mut sim, _, launch) = leased_on_screen();
    let command = sim.steps(1).remove(0).id;
    assert!(matches!(
        begin(&mut sim, launch, command, ws(), FOLDER),
        Answer::Refused { .. }
    ));
    assert!(sim.state.permits.contains_key(&launch));
}

#[test]
fn an_expired_lease_or_a_cancelled_or_replaced_plan_plants_nothing() {
    for case in ["release", "expiry", "plan", "owner", "command", "close"] {
        let (mut sim, _) = built_on_screen(false);
        let mut command = sim.steps(1).remove(0).id;
        let permit = lease_arm(&mut sim);
        match case {
            "release" => sim.send(Event::Release { permit }),
            "expiry" => sim.send(Event::Timer(Timer::Permit { permit })),
            "plan" => sim.pane_facts(1, |fact| fact.plan = None),
            "owner" => sim.pane_facts(1, |fact| fact.input += 1),
            "command" => command.index += 1,
            _ => {
                sim.close(disband("1", consent_for_team_1()));
            }
        }
        assert!(
            matches!(
                begin(&mut sim, permit, command, ws(), FOLDER),
                Answer::Refused { .. }
            ),
            "{case}"
        );
        assert!(sim.state.plantings.is_empty(), "{case}");
    }
}

#[test]
fn a_write_holds_the_checkout_until_the_native_writer_finishes() {
    let (mut sim, _) = built_on_screen(false);
    let command = sim.steps(1).remove(0).id;
    let permit = lease_arm(&mut sim);
    assert_eq!(
        begin(&mut sim, permit, command, ws(), FOLDER),
        Answer::Leased { permit }
    );
    let close = sim.close(disband("1", consent_for_team_1()));
    sim.send(Event::Release { permit });
    sim.send(Event::Timer(Timer::Permit { permit }));
    let leave = |cmd: &Cmd| is_plan(cmd) || is_measure(cmd) || is_open(cmd);
    sim.drive_leaving(&leave);
    let Some(Answer::Accepted { op, .. }) = sim.answer(close) else {
        panic!("{:?}", sim.answer(close))
    };
    sim.send(Event::Timer(Timer::Leases { op }));
    sim.drive_leaving(&leave);
    let deleted = |sim: &Sim| {
        sim.cleaned
            .iter()
            .any(|how| matches!(how, Clean::Checkout { path, .. } if path.as_str() == FOLDER))
    };
    assert!(sim.state.plantings.contains_key(&permit));
    assert!(!deleted(&sim));
    sim.send(Event::ArmEnded { permit });
    sim.drive_leaving(&leave);
    assert!(deleted(&sim));
}

#[test]
fn a_missing_pane_cannot_reclaim_its_old_open_after_handoff() {
    let (mut sim, _, permit, _) = opening_on_screen();
    sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
    let fact = sim.state.starts.facts.as_ref().unwrap().panes[&PaneId(1)].clone();
    sim.facts(|facts| {
        facts.panes.remove(&PaneId(1));
    });
    sim.facts(|facts| {
        facts.panes.insert(PaneId(1), fact);
    });
    assert!(matches!(
        admit(&mut sim, permit, 1, FOLDER),
        Answer::Refused { .. }
    ));
    assert!(sim.state.attempts.is_empty() && sim.steps(1).is_empty());
}

#[test]
fn a_move_blocks_admission_while_unanswered_and_revokes_the_old_placement_on_arrival() {
    for pending in [true, false] {
        let (mut sim, _, permit, _) = opening_on_screen();
        sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
        let ask = sim.intent(relocate(1));
        assert!(sim.state.permits.contains_key(&permit));
        if !pending {
            sim.apply(is_move);
            assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
            assert_eq!(sim.state.world.panes[&PaneId(1)].team, team("r"));
            assert!(!sim.state.permits.contains_key(&permit));
        }
        assert!(matches!(admit(&mut sim, permit, 1, FOLDER), Answer::Refused { .. }));
        assert!(sim.state.attempts.is_empty() && sim.steps(1).is_empty());
    }
}

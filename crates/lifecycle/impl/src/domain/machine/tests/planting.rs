use super::*;

const FOLDER: &str = "/wt/kd-app-1";

fn lease_arm(sim: &mut Sim) -> PermitId {
    let ask = sim.next_ask();
    sim.send(Event::Lease {
        ask,
        lease: LeaseAsk::Arm {
            project: test_project_id(),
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
    project: ProjectId,
    path: &str,
) -> Answer {
    let ask = sim.next_ask();
    sim.send(Event::BeginArm {
        ask,
        permit,
        command,
        project,
        dir: Dir::new(path),
    });
    sim.answer(ask).expect("a planting decision")
}

#[test]
fn only_the_current_command_can_spend_a_planting_lease_for_its_own_project_and_folder() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(on_screen);
    let command = sim.steps(1).remove(0).id;
    let permit = lease_arm(&mut sim);
    assert!(matches!(
        begin(&mut sim, permit, command, elsewhere(), FOLDER),
        Answer::Refused { .. }
    ));
    assert!(matches!(
        begin(&mut sim, permit, command, test_project_id(), "/repo"),
        Answer::Refused { .. }
    ));
    assert!(matches!(
        admit(&mut sim, permit, 1, FOLDER),
        Answer::Refused { .. }
    ));
    assert_eq!(
        begin(&mut sim, permit, command, test_project_id(), FOLDER),
        Answer::Leased { permit }
    );
    assert!(matches!(
        begin(&mut sim, permit, command, test_project_id(), FOLDER),
        Answer::Refused { .. }
    ));
    sim.send(Event::WriteEnded { permit });
    assert!(matches!(
        begin(&mut sim, permit, command, test_project_id(), FOLDER),
        Answer::Refused { .. }
    ));

    let (mut sim, _, launch) = leased_on_screen();
    let command = sim.steps(1).remove(0).id;
    assert!(matches!(
        begin(&mut sim, launch, command, test_project_id(), FOLDER),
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
                begin(&mut sim, permit, command, test_project_id(), FOLDER),
                Answer::Refused { .. }
            ),
            "{case}"
        );
        assert!(sim.state.writers.is_empty(), "{case}");
    }
}

#[test]
fn a_write_holds_the_checkout_until_the_native_writer_finishes() {
    let (mut sim, _) = built_on_screen(false);
    let command = sim.steps(1).remove(0).id;
    let permit = lease_arm(&mut sim);
    assert_eq!(
        begin(&mut sim, permit, command, test_project_id(), FOLDER),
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
            .any(|how| matches!(how, Clean::Checkout { ticket, .. } if ticket.path.as_str() == FOLDER))
    };
    assert!(sim.state.writers.contains_key(&permit));
    assert!(!deleted(&sim));
    sim.send(Event::WriteEnded { permit });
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
        assert!(matches!(
            admit(&mut sim, permit, 1, FOLDER),
            Answer::Refused { .. }
        ));
        assert!(sim.state.attempts.is_empty() && sim.steps(1).is_empty());
    }
}

#[test]
fn the_remote_client_keeps_its_directory_without_claiming_it_for_the_agent() {
    let (mut sim, _) = built_on_screen(true);
    sim.state.world.teams.get_mut(&team("1")).unwrap().at = TeamAt::Attached { cwd: Dir::new("/other"), branch: None };
    for _ in 0..2 {
        sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
    }
    let Some(Stage::Opening {
        permit: Some(permit),
        ..
    }) = sim.stage(1).cloned()
    else {
        panic!("{:?}", sim.stage(1))
    };
    let client = |sim: &mut Sim, dir: Option<Dir>| {
        let ask = sim.next_ask();
        sim.send(Event::Admit {
            ask,
            permit,
            owner: LaunchOwner::Remote { pane: PaneId(1) },
            dir,
        });
        sim.answer(ask).expect("a decision")
    };
    assert!(matches!(client(&mut sim, None), Answer::Refused { .. }));
    assert!(matches!(
        client(&mut sim, Some(Dir::new("/other"))),
        Answer::Refused { .. }
    ));
    let Answer::Admitted { attempt } = client(&mut sim, Some(Dir::new(FOLDER))) else {
        panic!("the remote client")
    };
    assert_eq!(sim.state.attempts[&attempt].dir, None);
    assert!(matches!(
        client(&mut sim, Some(Dir::new(FOLDER))),
        Answer::Refused { .. }
    ));
}

#[test]
fn a_direct_lease_cannot_put_a_pane_in_another_folder_or_claim_someone_elses_project() {
    let mut sim = Sim::booted();
    let Answer::Leased { permit } = lease(&mut sim, 1, "/repo") else {
        panic!()
    };
    assert!(matches!(
        admit(&mut sim, permit, 1, "/repo"),
        Answer::Refused { .. }
    ));
    let ask = sim.next_ask();
    let owner = LaunchOwner::Plugin {
        project: elsewhere(),
        plugin: "run".into(),
    };
    sim.send(Event::Lease {
        ask,
        lease: LeaseAsk::Launch {
            project: test_project_id(),
            owner,
            dir: None,
        },
    });
    assert!(matches!(sim.answer(ask), Some(Answer::Refused { .. })));
    assert!(sim.state.attempts.is_empty());
}

#[test]
fn a_forks_placement_comes_from_its_own_seat_on_both_landings() {
    for new_team in [true, false] {
        let mut sim = Sim::booted();
        sim.intent(if new_team {
            fork_onto_a_new_team()
        } else {
            fork_into("r")
        });
        sim.write_journals();
        let op = *sim.state.ops.keys().next().unwrap();
        let pane = fork_pane(&sim, op);
        if !new_team {
            sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
            sim.send(Event::HookEnded { op });
            sim.flush_journals();
        }
        sim.reply(
            |cmd| matches!(cmd, Cmd::AddPane { .. } | Cmd::AddTeam { .. }),
            Outcome::Seated {
                revision: Some(Revision(1)),
                panes: vec![pane],
                remote: vec![pane],
            },
        );
        assert!(sim.state.world.panes[&pane].remote);
        assert!(sim.state.world.pane_cwd(&pane).is_none());
    }
}

#[test]
fn a_reopened_member_and_a_new_seat_launch_only_in_their_own_folders() {
    let old = "/wt/old";
    let mut deck = start_deck();
    deck.projects[0].panes[0].start = Some(Dir::new(old));
    deck.projects[0].panes[1].start = Some(Dir::new("/offline"));
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(start_facts()) });
    sim.drive();
    sim.facts(on_screen);
    assert_eq!(sim.cause(1), Cause::Placement, "the team's path is stale for this member");
    assert!(sim.steps(1).is_empty());

    sim.pane_facts(1, |pane| pane.cwd = Some(Dir::new(old)));
    assert!(matches!(&sim.steps(1)[0].cmd, Cmd::ProbeDir { dir, .. } if *dir == Dir::new(old)));
    sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
    sim.pane_facts(2, |pane| {
        pane.cwd = Some(Dir::new("/offline"));
        pane.conversation = Some(conversation());
        pane.bound = true;
    });
    sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 2), probed(ProbeResult::Missing));
    assert_eq!(sim.stage(2), Some(&Stage::Held { cause: Hold::MissingDir { dir: Dir::new("/offline") } }));
    assert!(sim.steps(2).is_empty());

    // The page can publish the replacement before it has saved the deck.
    let run = sim.row(2).unwrap().run;
    let ask = sim.intent(Intent::StartFresh { project: test_project_id(), pane: PaneId(2), run: Some(run) });
    assert!(matches!(&sim.steps(2)[0].cmd, Cmd::ProbeDir { dir, .. } if *dir == Dir::new(FOLDER)));
    sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 2));
    sim.apply(|cmd| matches!(cmd, Cmd::BeginFresh { .. }));
    sim.pane_facts(2, |pane| {
        pane.input += 1;
        pane.cwd = Some(Dir::new(FOLDER));
        pane.conversation = None;
        pane.bound = false;
    });
    assert_eq!(sim.answer(ask), None);
    assert_eq!(sim.state.world.panes[&PaneId(2)].start, Some(Dir::new("/offline")));
    assert!(!sim.steps(2).iter().any(|due| is_plan(&due.cmd)));
    sim.save();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    assert!(matches!(&sim.steps(2)[0].cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { .. }, .. }));

    sim.intent(seat("1"));
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    sim.save();
    sim.facts(|facts| {
        facts.panes.insert(PaneId(4), start_pane("1", FOLDER));
    });

    for (n, expected, other) in [(1, old, FOLDER), (2, FOLDER, "/offline"), (4, FOLDER, old)] {
        let prepare = sim.steps(n).remove(0);
        assert!(matches!(&prepare.cmd, Cmd::PreparePlan { cwd, .. } if *cwd == Dir::new(expected)), "{prepare:?}");
        sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, n));
        sim.pane_facts(n, |pane| pane.plan = Some(prepare.id));
        for _ in 0..2 {
            sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, n));
        }
        let open = sim.steps(n).remove(0);
        let Cmd::OpenPane { permit, dir, .. } = open.cmd else { panic!("{open:?}") };
        assert_eq!(dir, Some(Dir::new(expected)));
        assert!(matches!(admit(&mut sim, permit, n, other), Answer::Refused { .. }));
        assert!(matches!(admit(&mut sim, permit, n, expected), Answer::Admitted { .. }));
    }
}

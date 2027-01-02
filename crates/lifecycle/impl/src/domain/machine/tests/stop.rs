use super::*;

fn stop(instance: &str) -> Intent {
    Intent::Stop { project: test_project_id(), instance: instance.into(), pane: PaneId(1) }
}

#[test]
fn stop_waits_for_the_process_and_the_parked_marker_and_preserves_the_conversation() {
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 1);
    let Slot::Live { session, .. } = slot else { unreachable!() };
    sim.pane_facts(1, |pane| {
        pane.slot = slot;
        pane.conversation = Some(conversation());
    });
    let stale = sim.intent(stop("old"));
    assert_eq!(sim.refusal(stale), Some(Refusal::NotFound));
    assert!(view(&sim, 1).unwrap().actions.can_stop);
    let ask = sim.intent(stop("ws-a#1"));
    sim.accepted_op(ask);
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Stopping));
    assert!(!view(&sim, 1).unwrap().actions.can_stop);
    let duplicate = sim.intent(stop("ws-a#1"));
    assert!(sim.refusal(duplicate).is_some());
    sim.send(Event::SessionEnded { session });
    sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
    sim.drive();
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Stopping));
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
    sim.drive();
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Stopped));
    assert!(view(&sim, 1).unwrap().actions.can_wake);
    assert!(!view(&sim, 1).unwrap().actions.can_stop);
    assert_eq!(sim.state.starts.facts.as_ref().unwrap().panes[&PaneId(1)].conversation, Some(conversation()));
    assert!(!sim.state.world.panes[&PaneId(1)].suspended);
}

#[test]
fn stop_follows_only_its_panes_open_terminals_including_late_unconfirmed_ones() {
    let (mut sim, _, first) = fresh_and_running();
    let neighbour = sim.appear(own(2), None, Some("/wt/kd-app-1"));
    let ask = sim.intent(stop("ws-a#1"));
    sim.accepted_op(ask);
    sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
    let late = sim.appear(own(1), None, Some("/wt/kd-app-1"));
    sim.send(Event::SessionUnconfirmed { session: late });
    let stops = |sim: &Sim| sim.owed().into_iter().filter_map(|effect| match effect {
        Effect::Stop { session } => Some(session),
        _ => None,
    }).collect::<Vec<_>>();
    assert_eq!(stops(&sim), [first, late]);
    sim.send(Event::SessionEnded { session: first });
    assert_eq!(stops(&sim), [late]);
    sim.send(Event::SessionEnded { session: late });
    assert!(stops(&sim).is_empty());
    assert!(!sim.state.sessions[&neighbour].ended());
}

#[test]
fn a_single_pane_does_not_narrow_the_project_or_folder_of_a_teardown() {
    for (intent, dir) in [(Intent::Archive { project: test_project_id() }, "/repo"), (disband("1", consent_for_team_1()), "/wt/kd-app-1")] {
        let mut deck = deck();
        deck.projects[0].panes.truncate(1);
        let mut sim = Sim::booted_with(deck, vec![]);
        sim.drive();
        let session = sim.appear(LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() }, None, Some(dir));
        sim.close(intent);
        for _ in 0..4 {
            sim.write_journals();
            sim.apply(|_| true);
            sim.save();
        }
        assert!(sim.owed().contains(&Effect::Stop { session }));
        assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::Clean { .. })));
        sim.send(Event::SessionEnded { session });
        sim.drive();
        assert!(sim.state.ops.is_empty());
    }
}

#[test]
fn stop_cancels_the_start_and_a_late_open_cannot_spend_its_permit() {
    let (mut sim, _, permit, _) = opening_on_screen();
    assert!(view(&sim, 1).unwrap().actions.can_stop);
    let ask = sim.intent(stop("ws-a#1"));
    sim.accepted_op(ask);
    sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
    assert!(!matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Admitted { .. }));
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
    sim.drive();
    // A parked marker from before our write does not prove that the manual
    // wake has been cancelled, even when the command receipt arrived.
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Stopping));
    sim.pane_facts(1, |pane| pane.instance = "replacement".into());
    sim.drive();
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Stopping));
    sim.pane_facts(1, |pane| pane.instance = "ws-a#1".into());
    sim.drive();
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Stopped));
}

#[test]
fn stop_cannot_take_a_remote_client_or_an_already_parked_pane() {
    for remote in [false, true] {
        let (mut sim, _) = built_on_screen(remote);
        if !remote {
            sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
        }
        assert!(!view(&sim, 1).unwrap().actions.can_stop);
        let ask = sim.intent(stop("ws-a#1"));
        assert_eq!(sim.refusal(ask), Some(Refusal::CannotStop));
    }
}

#[test]
fn no_stop_is_offered_while_the_pane_has_no_instance_in_the_facts() {
    let mut facts = start_facts();
    facts.panes.remove(&PaneId(1));
    let mut sim = Sim::starting(facts);
    assert!(!view(&sim, 1).unwrap().actions.can_stop);
    let ask = sim.intent(stop("ws-a#1"));
    assert_eq!(sim.refusal(ask), Some(Refusal::NotFound));
}

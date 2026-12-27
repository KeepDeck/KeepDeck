use super::*;

fn stop(instance: &str) -> Intent {
    Intent::Stop { workspace: ws(), instance: instance.into(), pane: PaneId(1) }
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

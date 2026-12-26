use super::*;

fn update(state: &State, event: Event) -> Next<State, Delivery> {
    super::update(state, (event, false))
}

#[test]
fn a_confirmed_service_thread_needs_only_a_reminder_after_compaction() {
    let mut state = State::launch(Coverage::History);
    for id in ["first", "new"] {
        let hook = Event::Observe {
            conversation: Some(id.into()),
            installed: None,
            can_deliver: true,
            compacted: false,
            tokens: None,
        };
        let result = super::update(&state, (hook, true));
        assert!(result.effects.is_empty());
        state = result.state.unwrap();
        assert_eq!(
            send(
                &mut state,
                Event::Bound {
                    conversation: id.into()
                }
            ),
            None
        );
        let offer = ask(&mut state, true, None).unwrap();
        assert_eq!(offer.form, Form::Core);
        reply(&mut state, offer, true);
    }
    send(
        &mut state,
        Event::Bound {
            conversation: "unconfirmed".into(),
        },
    );
    assert_eq!(ask(&mut state, false, None).unwrap().form, Form::Full);
}

fn send(state: &mut State, event: Event) -> Option<Delivery> {
    let step = update(state, event);
    if let Some(new) = step.state {
        *state = new;
    }
    assert!(step.effects.len() <= 1);
    step.effects.into_iter().next()
}

fn ask(state: &mut State, compacted: bool, tokens: Option<u32>) -> Option<Delivery> {
    let conversation = state.conversation.clone();
    send(
        state,
        Event::Observe {
            conversation,
            compacted,
            tokens,
            installed: None,
            can_deliver: true,
        },
    )
}

fn reply(state: &mut State, delivery: Delivery, delivered: bool) {
    assert_eq!(
        send(
            state,
            Event::Replied {
                number: delivery.number,
                delivered
            }
        ),
        None
    );
}

#[test]
fn the_first_binding_keeps_a_launch_delivery_and_a_new_binding_rechecks_coverage() {
    for coverage in [Coverage::Process, Coverage::Conversation, Coverage::History] {
        let mut state = State::launch(coverage);
        let first = ask(&mut state, false, None);
        assert_eq!(
            first.map(|d| d.form),
            (coverage == Coverage::History).then_some(Form::Full)
        );
        send(
            &mut state,
            Event::Bound {
                conversation: "a".into(),
            },
        );
        if let Some(first) = first {
            reply(&mut state, first, true);
        }
        send(
            &mut state,
            Event::Bound {
                conversation: "a".into(),
            },
        );
        assert_eq!(ask(&mut state, false, Some(10_000)), None);
        send(
            &mut state,
            Event::Bound {
                conversation: "b".into(),
            },
        );
        let second = ask(&mut state, false, Some(80_000));
        assert_eq!(
            second.map(|d| d.form),
            (coverage != Coverage::Process).then_some(Form::Full)
        );
    }
}

#[test]
fn only_live_growth_counts_and_a_jump_earns_one_offer_until_the_reply_lands() {
    let mut state = State::launch(Coverage::Process);
    for size in [
        None,
        Some(0),
        Some(90_000),
        Some(91_000),
        None,
        Some(139_999),
    ] {
        assert_eq!(ask(&mut state, false, size), None);
    }
    let first = ask(&mut state, false, Some(140_000)).unwrap();
    assert_eq!(first.form, Form::Core);
    assert_eq!(ask(&mut state, false, Some(140_001)), None);
    reply(&mut state, first, false);
    let retry = ask(&mut state, false, Some(290_000)).unwrap();
    assert_ne!(retry.number, first.number);
    reply(&mut state, first, true);
    assert_eq!(ask(&mut state, false, None), None);
    reply(&mut state, retry, true);
    assert_eq!(ask(&mut state, false, Some(339_999)), None);
    assert_eq!(
        ask(&mut state, false, Some(340_001)).unwrap().form,
        Form::Core
    );
}

#[test]
fn a_smaller_window_can_grow_again_even_if_the_cli_did_not_report_compaction() {
    let mut state = State::launch(Coverage::Process);
    for size in [150_000, 20_000, 0, 69_999] {
        assert_eq!(ask(&mut state, false, Some(size)), None);
    }
    assert_eq!(
        ask(&mut state, false, Some(70_000)).unwrap().form,
        Form::Core
    );
}

#[test]
fn compaction_replaces_any_older_offer_and_resets_the_baseline() {
    for coverage in [Coverage::History, Coverage::Conversation, Coverage::Process] {
        let mut state = State::launch(coverage);
        if let Some(first) = ask(&mut state, false, Some(10_000)) {
            reply(&mut state, first, true);
        }
        let old = ask(&mut state, false, Some(60_000)).unwrap();
        let fresh = ask(&mut state, true, None).unwrap();
        assert_eq!(
            fresh.form,
            if coverage == Coverage::History {
                Form::Full
            } else {
                Form::Core
            }
        );
        reply(&mut state, old, true);
        reply(&mut state, fresh, false);
        let retry = ask(&mut state, false, None).unwrap();
        assert_eq!(retry.form, fresh.form);
        reply(&mut state, retry, true);
        assert_eq!(ask(&mut state, false, Some(5_000)), None);
        assert_eq!(
            ask(&mut state, false, Some(55_000)).unwrap().form,
            Form::Core
        );
    }
}

#[test]
fn an_observation_alone_waits_for_a_channel_and_never_downgrades_a_full_role() {
    let mut state = State::launch(Coverage::History);
    for tokens in [Some(1), Some(100_000)] {
        assert_eq!(
            send(
                &mut state,
                Event::Observe {
                    conversation: None,
                    compacted: false,
                    tokens,
                    installed: None,
                    can_deliver: false
                }
            ),
            None
        );
    }
    let full = ask(&mut state, false, None).unwrap();
    assert_eq!(full.form, Form::Full);
    reply(&mut state, full, true);
    assert_eq!(ask(&mut state, false, Some(100_000)), None);
}

#[test]
fn a_foreign_observation_or_a_late_ack_cannot_take_the_new_conversations_role() {
    let mut state = State::launch(Coverage::History);
    send(
        &mut state,
        Event::Bound {
            conversation: "a".into(),
        },
    );
    let old = ask(&mut state, false, None).unwrap();
    send(
        &mut state,
        Event::Bound {
            conversation: "b".into(),
        },
    );
    for conversation in [None, Some("a".into()), Some("child".into())] {
        let step = update(
            &state,
            Event::Observe {
                conversation,
                compacted: true,
                tokens: Some(44_000),
                installed: None,
                can_deliver: true,
            },
        );
        assert_eq!(step, stay());
    }
    let fresh = ask(&mut state, false, None).unwrap();
    reply(&mut state, old, true);
    reply(&mut state, fresh, false);
    assert_eq!(ask(&mut state, false, None).unwrap().form, Form::Full);
}

#[test]
fn the_first_admitted_hook_may_beat_binding_but_usage_cannot_claim_the_launch() {
    for accepted in ["a", "b"] {
        let mut state = State::launch(Coverage::History);
        let observation = |id: &str, can_deliver| Event::Observe {
            conversation: Some(id.into()),
            compacted: false,
            tokens: None,
            installed: None,
            can_deliver,
        };
        assert_eq!(update(&state, observation("foreign", false)), stay());
        let first = send(&mut state, observation("a", true)).unwrap();
        assert_eq!(first.form, Form::Full);
        assert_eq!(update(&state, observation("other", true)), stay());
        send(
            &mut state,
            Event::Bound {
                conversation: accepted.into(),
            },
        );
        reply(&mut state, first, true);
        let next = send(&mut state, observation(accepted, true));
        assert_eq!(
            next.map(|d| d.form),
            (accepted != "a").then_some(Form::Full)
        );
    }
}

#[test]
fn an_unavailable_system_hook_falls_back_once_per_conversation_and_after_compaction() {
    let mut state = State::launch(Coverage::Process);
    let absent = |id: &str| Event::Observe {
        conversation: Some(id.into()),
        compacted: false,
        tokens: None,
        can_deliver: true,
        installed: Some(false),
    };
    let full = send(&mut state, absent("a")).unwrap();
    assert_eq!(full.form, Form::Full);
    reply(&mut state, full, true);
    assert_eq!(send(&mut state, absent("a")), None);
    assert_eq!(ask(&mut state, true, None).unwrap().form, Form::Full);
    send(
        &mut state,
        Event::Bound {
            conversation: "b".into(),
        },
    );
    assert_eq!(send(&mut state, absent("a")), None);
    assert_eq!(ask(&mut state, false, None), None);
    let core = ask(&mut state, true, None).unwrap();
    assert_eq!(core.form, Form::Core);
    assert_eq!(send(&mut state, absent("b")), None);
    reply(&mut state, core, true);
    assert_eq!(ask(&mut state, false, None).unwrap().form, Form::Full);
}

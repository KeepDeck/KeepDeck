//! The stop rule and the caller rules, on plain `update`, `work` and
//! `judge_caller`.

use super::*;
use crate::domain::mode::{Refused, SessionMode, Writer};
use keepdeck_fsm::Work;

/// The grace these machines start with: not the app's own.
const GRACE: Duration = Duration::from_secs(7);

fn step(
    sessions: &Sessions<&'static str>,
    event: Event<&'static str>,
) -> (Sessions<&'static str>, Vec<Effect>) {
    let next = update(sessions, event);
    (next.state.unwrap_or_else(|| sessions.clone()), next.effects)
}

fn registered() -> Sessions<&'static str> {
    step(
        &Sessions::new(GRACE),
        Event::Registered {
            id: 1,
            tag: "pane-1",
            secrets: pair("p-mcp", "p-bridge"),
            mode: SessionMode::Bytes,
        },
    )
    .0
}

fn secret(value: &str) -> Secret {
    Secret::new(value)
}

fn pair(mcp: &str, bridge: &str) -> PaneSecrets {
    PaneSecrets {
        mcp: Some(secret(mcp)),
        bridge: Some(secret(bridge)),
    }
}

fn phase(sessions: &Sessions<&'static str>) -> Phase {
    sessions.rows[&1].phase
}

#[test]
fn a_stop_is_term_then_after_the_grace_a_kill_request() {
    let (stopping, effects) = step(&registered(), Event::Stop { id: 1 });
    assert_eq!(effects, [Effect::Term { id: 1 }]);
    assert_eq!(phase(&stopping), Phase::Stopping);
    let timers: Vec<_> = work(&stopping).into_iter().collect();
    assert_eq!(timers, [Work::After(GRACE, Event::Grace { id: 1 })]);
    let (killing, effects) = step(&stopping, Event::Grace { id: 1 });
    assert_eq!(effects, [Effect::Kill { id: 1 }]);
    let timers: Vec<_> = work(&killing).into_iter().collect();
    assert_eq!(
        timers,
        [Work::After(KILL_BOUND, Event::Bound { id: 1 })],
        "the bound counts from the request"
    );
}

/// Nobody hearing a Bytes session's output any more stops it, by the stop
/// rule; a Pane session runs on; one already stopping is not stopped again.
#[test]
fn an_unheard_bytes_session_is_stopped_and_a_pane_session_runs_on() {
    let (stopping, effects) = step(&registered(), Event::Unheard { id: 1 });
    assert_eq!(effects, [Effect::Term { id: 1 }]);
    assert_eq!(phase(&stopping), Phase::Stopping);
    let (again, effects) = step(&stopping, Event::Unheard { id: 1 });
    assert!(effects.is_empty(), "no second TERM");
    assert_eq!(again, stopping);

    let pane = step(
        &Sessions::new(GRACE),
        Event::Registered {
            id: 1,
            tag: "pane-1",
            secrets: PaneSecrets::default(),
            mode: SessionMode::Pane,
        },
    )
    .0;
    let (unheard, effects) = step(&pane, Event::Unheard { id: 1 });
    assert!(effects.is_empty(), "no TERM");
    assert_eq!(phase(&unheard), Phase::Live);
}

/// The page gone stops every live session of either mode, each by the stop
/// rule, and touches none already stopping or over; with none live it
/// changes nothing.
#[test]
fn a_page_gone_stops_every_live_session_of_either_mode() {
    let register = |sessions: &Sessions<&'static str>, id, mode| {
        let registered = Event::Registered {
            id,
            tag: "pane",
            secrets: pair("mcp", "bridge"),
            mode,
        };
        step(sessions, registered).0
    };
    let mut sessions = register(&Sessions::new(GRACE), 1, SessionMode::Bytes);
    sessions = register(&sessions, 2, SessionMode::Pane);
    sessions = register(&sessions, 3, SessionMode::Pane);
    sessions = register(&sessions, 4, SessionMode::Bytes);
    sessions = step(&sessions, Event::Stop { id: 3 }).0;
    sessions = step(&sessions, Event::Exited { id: 4, served_on: false }).0;
    let (gone, effects) = step(&sessions, Event::PageGone);
    assert_eq!(effects, [Effect::Term { id: 1 }, Effect::Term { id: 2 }]);
    for id in [1, 2, 3] {
        assert_eq!(gone.rows[&id].phase, Phase::Stopping, "{id}");
        assert_eq!(gone.rows[&id].secrets, PaneSecrets::default(), "{id}");
    }
    assert_eq!(gone.rows[&4].phase, Phase::Over(Over::Exited));
    let again = update(&gone, Event::PageGone);
    assert_eq!(again.state, None, "none live: nothing changes");
    assert!(again.effects.is_empty());
}

#[test]
fn an_exit_during_the_grace_is_exited_and_after_the_kill_forced() {
    let (stopping, _) = step(&registered(), Event::Stop { id: 1 });
    assert_eq!(
        phase(&step(&stopping, Event::Exited { id: 1, served_on: false }).0),
        Phase::Over(Over::Exited)
    );
    let (killing, _) = step(&stopping, Event::Grace { id: 1 });
    assert_eq!(
        phase(&step(&killing, Event::Exited { id: 1, served_on: false }).0),
        Phase::Over(Over::Forced)
    );
    assert!(!stopping.rows[&1].has_written_all() && !killing.rows[&1].has_written_all());
    assert!([&stopping, &killing].iter().all(|asked| step(asked, Event::Exited { id: 1, served_on: false }).0.rows[&1].has_written_all()));
}

#[test]
fn an_exit_whose_shared_server_goes_on_is_over_and_has_not_written_all() {
    let (stopping, _) = step(&registered(), Event::Stop { id: 1 });
    let (killing, _) = step(&stopping, Event::Grace { id: 1 });
    for (asked, over) in [(&registered(), Over::Exited), (&stopping, Over::Exited), (&killing, Over::Forced)] {
        let ended = step(asked, Event::Exited { id: 1, served_on: true }).0;
        assert_eq!(phase(&ended), Phase::Over(over));
        assert!(!ended.rows[&1].has_written_all());
    }
}

#[test]
fn a_kill_that_could_not_be_sent_is_unconfirmed_at_once_and_a_silent_one_at_the_bound() {
    let (stopping, _) = step(&registered(), Event::Stop { id: 1 });
    let (killing, _) = step(&stopping, Event::Grace { id: 1 });
    let failed = step(&killing, Event::Killed { id: 1, sent: false }).0;
    assert_eq!(
        phase(&failed),
        Phase::Over(Over::Unconfirmed { exited_late: false })
    );
    let sent = step(&killing, Event::Killed { id: 1, sent: true }).0;
    assert_eq!(
        phase(&sent),
        Phase::Killing,
        "sent: the exit is still awaited"
    );
    let silent = step(&sent, Event::Bound { id: 1 }).0;
    assert_eq!(
        phase(&silent),
        Phase::Over(Over::Unconfirmed { exited_late: false })
    );
    // The handler's late word changes nothing; a late exit is noted.
    assert_eq!(step(&silent, Event::Killed { id: 1, sent: true }).0, silent);
    let late = step(&silent, Event::Exited { id: 1, served_on: false }).0;
    assert_eq!(
        phase(&late),
        Phase::Over(Over::Unconfirmed { exited_late: true })
    );
    assert!(!late.rows[&1].live(), "no input, no reports");
    assert!(!silent.rows[&1].has_written_all() && !late.rows[&1].has_written_all(), "nor is a late one seen in time");
}

#[test]
fn over_never_comes_back_and_a_stop_again_is_safe() {
    let (stopping, _) = step(&registered(), Event::Stop { id: 1 });
    let (again, effects) = step(&stopping, Event::Stop { id: 1 });
    assert!(effects.is_empty(), "no second TERM");
    assert_eq!(again, stopping);
    let over = step(&stopping, Event::Exited { id: 1, served_on: false }).0;
    for event in [
        Event::Stop { id: 1 },
        Event::Grace { id: 1 },
        Event::Bound { id: 1 },
        Event::Registered {
            id: 1,
            tag: "pane-1",
            secrets: PaneSecrets::default(),
            mode: SessionMode::Bytes,
        },
    ] {
        assert_eq!(step(&over, event).0, over);
    }
    assert!(
        work(&over).into_iter().next().is_none(),
        "an ended row needs nothing"
    );
}

#[test]
fn a_session_seen_first_as_over_stays_a_row_with_its_end() {
    let (over, _) = step(&registered(), Event::Exited { id: 1, served_on: false });
    assert_eq!(over.rows[&1].phase, Phase::Over(Over::Exited));
    assert_eq!(over.rows[&1].tag, "pane-1");
}

#[test]
fn a_stop_by_id_never_touches_another_session() {
    let both = step(
        &registered(),
        Event::Registered {
            id: 2,
            tag: "pane-1",
            secrets: PaneSecrets::default(),
            mode: SessionMode::Bytes,
        },
    )
    .0;
    let (stopped, effects) = step(&both, Event::Stop { id: 1 });
    assert_eq!(effects, [Effect::Term { id: 1 }]);
    assert_eq!(
        stopped.rows[&2].phase,
        Phase::Live,
        "a new session of the same pane goes on"
    );
    assert_eq!(
        step(&both, Event::Stop { id: 9 }).0,
        both,
        "an unknown id stops nothing"
    );
}

/// Session 1 (secrets p-mcp, p-bridge) registered, and session 2 of
/// another pane (secrets q-mcp, q-bridge).
fn two_panes() -> Sessions<&'static str> {
    step(
        &registered(),
        Event::Registered {
            id: 2,
            tag: "pane-2",
            secrets: pair("q-mcp", "q-bridge"),
            mode: SessionMode::Bytes,
        },
    )
    .0
}

const DOORS: [Door; 2] = [Door::Mcp, Door::Bridge];

/// A process standing `standing` to the terminal that is session `id`,
/// of the pane numbered the same.
fn at(id: Id, standing: Standing) -> CallerPlace<Id> {
    CallerPlace::Terminal {
        id,
        pane: id,
        standing,
    }
}

fn in_terminal(id: Id) -> CallerPlace<Id> {
    at(id, Standing::InTerminal)
}

/// The rule for a caller at `place` that names `named` as its secret and
/// no process.
fn judge(
    sessions: &Sessions<&'static str>,
    place: CallerPlace<Id>,
    named: Option<&str>,
    door: Door,
) -> CallerVerdict<Id> {
    judge_caller(
        sessions,
        &place,
        named.map(secret).as_ref(),
        &Named::None,
        door,
    )
}

#[test]
fn the_mcp_door_admits_the_terminals_own_processes_by_either_secret_and_no_hook() {
    let sessions = two_panes();
    for standing in [Standing::InTerminal, Standing::ChildOfTerminal] {
        for named in ["p-mcp", "p-bridge"] {
            assert_eq!(
                judge(&sessions, at(1, standing), Some(named), Door::Mcp),
                CallerVerdict::Admit(1),
                "{standing:?} {named}"
            );
        }
    }
    assert_eq!(
        judge(&sessions, in_terminal(2), Some("q-mcp"), Door::Mcp),
        CallerVerdict::Admit(2)
    );
    // One session further out: a hook, and as much a daemon's worker
    // whose daemon's starter still runs here. Commands are not theirs.
    for named in ["p-mcp", "p-bridge"] {
        assert_eq!(
            judge(
                &sessions,
                at(1, Standing::SessionFromTerminal),
                Some(named),
                Door::Mcp
            ),
            CallerVerdict::Refuse(CallerRefusal::OutsideTerminal),
            "{named}",
        );
    }
}

#[test]
fn the_bridge_door_admits_a_hook_one_session_out_by_its_own_secret_only() {
    let sessions = two_panes();
    for standing in [
        Standing::InTerminal,
        Standing::ChildOfTerminal,
        Standing::SessionFromTerminal,
    ] {
        assert_eq!(
            judge(&sessions, at(1, standing), Some("p-bridge"), Door::Bridge),
            CallerVerdict::Admit(1),
            "{standing:?}"
        );
        // The MCP secret stands in an argv some agents are given, where
        // any process can read it: it opens no bridge.
        assert_eq!(
            judge(&sessions, at(1, standing), Some("p-mcp"), Door::Bridge),
            CallerVerdict::Refuse(CallerRefusal::WrongSecret),
            "{standing:?}",
        );
    }
}

#[test]
fn the_terminal_decides_the_pane_and_another_panes_secret_names_none() {
    // A process of pane 2's terminal that names pane 1's secret is not
    // pane 1: the terminal comes first.
    let sessions = two_panes();
    for door in DOORS {
        assert_eq!(
            judge(&sessions, in_terminal(2), Some("p-bridge"), door),
            CallerVerdict::Refuse(CallerRefusal::WrongSecret),
            "{door:?}"
        );
        assert_eq!(
            judge(&sessions, in_terminal(1), Some("stale"), door),
            CallerVerdict::Refuse(CallerRefusal::WrongSecret),
            "{door:?}"
        );
    }
}

#[test]
fn a_named_process_must_belong_to_the_callers_own_terminal_itself_at_either_door() {
    let sessions = two_panes();
    let named = |peer: CallerPlace<Id>, place: CallerPlace<Id>, door: Door| {
        judge_caller(
            &sessions,
            &peer,
            Some(&secret("p-bridge")),
            &Named::Process(place),
            door,
        )
    };
    // A hook naming its agent's group: the agent runs in the terminal, or
    // was started from it.
    let hook = at(1, Standing::SessionFromTerminal);
    assert_eq!(
        named(hook, in_terminal(1), Door::Bridge),
        CallerVerdict::Admit(1)
    );
    assert_eq!(
        named(hook, at(1, Standing::ChildOfTerminal), Door::Bridge),
        CallerVerdict::Admit(1)
    );
    for door in DOORS {
        let peer = in_terminal(1);
        assert_eq!(
            named(peer, at(1, Standing::ChildOfTerminal), door),
            CallerVerdict::Admit(1),
            "{door:?}"
        );
        // A daemon's worker naming itself stands one session out, as a
        // hook does; the process a sender names may not.
        assert_eq!(
            named(peer, at(1, Standing::SessionFromTerminal), door),
            CallerVerdict::Refuse(CallerRefusal::NamedOutside),
            "{door:?}"
        );
        // Another pane's process, a process of no pane, one not placed.
        for place in [
            in_terminal(2),
            CallerPlace::Outside,
            CallerPlace::OutsideWhileSpawning,
        ] {
            assert_eq!(
                named(peer, place, door),
                CallerVerdict::Refuse(CallerRefusal::NamedOutside),
                "{door:?} {place:?}"
            );
        }
    }
    assert_eq!(
        named(hook, at(1, Standing::SessionFromTerminal), Door::Bridge),
        CallerVerdict::Refuse(CallerRefusal::NamedOutside)
    );
}

#[test]
fn a_name_that_is_not_a_process_is_refused_at_once_wherever_the_caller_is() {
    let sessions = two_panes();
    for place in [
        CallerPlace::Outside,
        CallerPlace::OutsideWhileSpawning,
        in_terminal(1),
        in_terminal(3),
    ] {
        assert_eq!(
            judge_caller(
                &sessions,
                &place,
                Some(&secret("p-bridge")),
                &Named::NotAProcess,
                Door::Bridge
            ),
            CallerVerdict::Refuse(CallerRefusal::NamedNotAProcess),
            "{place:?}",
        );
    }
}

#[test]
fn a_caller_in_no_terminal_or_in_one_that_is_not_live_is_outside() {
    let sessions = two_panes();
    let (stopping, _) = step(&sessions, Event::Stop { id: 1 });
    let (killing, _) = step(&stopping, Event::Grace { id: 1 });
    let over = step(&killing, Event::Exited { id: 1, served_on: false }).0;
    for door in DOORS {
        // A leftover of a closed pane: in no pane's terminal.
        assert_eq!(
            judge(&sessions, CallerPlace::Outside, Some("p-bridge"), door),
            CallerVerdict::Refuse(CallerRefusal::OutsideTerminal)
        );
        // A closing session's row exists and is not live, whatever it is in.
        for closing in [&stopping, &killing, &over] {
            assert_eq!(
                judge(closing, in_terminal(1), Some("p-bridge"), door),
                CallerVerdict::Refuse(CallerRefusal::OutsideTerminal)
            );
        }
    }
}

#[test]
fn a_terminal_not_yet_registered_is_too_early_to_judge() {
    for door in DOORS {
        assert_eq!(
            judge(&two_panes(), in_terminal(3), Some("r"), door),
            CallerVerdict::NotRegistered(3),
            "{door:?}"
        );
    }
}

#[test]
fn a_caller_in_no_terminal_while_a_spawn_is_under_way_is_too_early_to_judge() {
    // Its own terminal may be the one not handed to the table yet.
    for door in DOORS {
        assert_eq!(
            judge(
                &two_panes(),
                CallerPlace::OutsideWhileSpawning,
                Some("p-bridge"),
                door
            ),
            CallerVerdict::NotPlaced,
            "{door:?}"
        );
    }
}

#[test]
fn no_secret_is_refused_at_once_wherever_the_caller_is() {
    // Never waited for, not even in a terminal not registered yet or
    // while a spawn is under way.
    let sessions = two_panes();
    for door in DOORS {
        for place in [
            CallerPlace::Outside,
            CallerPlace::OutsideWhileSpawning,
            in_terminal(1),
            in_terminal(3),
        ] {
            assert_eq!(
                judge(&sessions, place, None, door),
                CallerVerdict::Refuse(CallerRefusal::NoSecret),
                "{door:?} {place:?}"
            );
        }
    }
}

#[test]
fn a_spent_wait_refuses_what_is_still_too_early_and_keeps_every_other_verdict() {
    assert_eq!(
        after_caller_wait::<Id>(CallerVerdict::NotPlaced),
        Err(CallerRefusal::OutsideTerminal)
    );
    assert_eq!(
        after_caller_wait::<Id>(CallerVerdict::NotRegistered(3)),
        Err(CallerRefusal::NeverRegistered)
    );
    assert_eq!(after_caller_wait(CallerVerdict::Admit(1)), Ok(1));
    for refusal in [
        CallerRefusal::NoSecret,
        CallerRefusal::OutsideTerminal,
        CallerRefusal::WrongSecret,
        CallerRefusal::NamedNotAProcess,
        CallerRefusal::NamedOutside,
    ] {
        assert_eq!(
            after_caller_wait::<Id>(CallerVerdict::Refuse(refusal)),
            Err(refusal)
        );
    }
}

#[test]
fn a_session_holds_its_secrets_only_while_it_is_live() {
    let live = registered();
    assert_eq!(live.rows[&1].secrets, pair("p-mcp", "p-bridge"));
    let (stopping, _) = step(&live, Event::Stop { id: 1 });
    assert_eq!(
        stopping.rows[&1].secrets,
        PaneSecrets::default(),
        "stopping"
    );
    let over = step(&live, Event::Exited { id: 1, served_on: false }).0;
    assert_eq!(over.rows[&1].secrets, PaneSecrets::default(), "over");
}

#[test]
fn a_secret_never_shows_in_a_debug_print() {
    let printed = format!("{:?}", two_panes());
    for value in ["p-mcp", "p-bridge", "q-mcp", "q-bridge"] {
        assert!(!printed.contains(value), "{printed}");
    }
    assert_eq!(secret("p-mcp").expose(), "p-mcp");
}

/// A session is driven by its one writer only, and by none once it is not
/// live: the page for Bytes, the terminal engine for Pane. Each refusal says
/// which it is: not live, or not its writer.
#[test]
fn a_live_session_takes_its_one_writer_only() {
    let opened = |id, mode| Event::Registered {
        id,
        tag: "pane-1",
        secrets: PaneSecrets::default(),
        mode,
    };
    let (bytes, _) = step(&Sessions::new(GRACE), opened(1, SessionMode::Bytes));
    let (both, _) = step(&bytes, opened(2, SessionMode::Pane));
    assert_eq!(both.accepts(1, Writer::Page), Ok(()));
    assert_eq!(both.accepts(1, Writer::Core), Err(Refused::NotItsWriter));
    assert_eq!(both.accepts(2, Writer::Core), Ok(()));
    assert_eq!(both.accepts(2, Writer::Page), Err(Refused::NotItsWriter));
    assert_eq!(
        both.accepts(3, Writer::Page),
        Err(Refused::NotLive),
        "a session never registered"
    );
    let (stopping, _) = step(&both, Event::Stop { id: 1 });
    let (stopping, _) = step(&stopping, Event::Stop { id: 2 });
    assert_eq!(
        stopping.accepts(1, Writer::Page),
        Err(Refused::NotLive),
        "a Bytes session not live"
    );
    assert_eq!(
        stopping.accepts(2, Writer::Core),
        Err(Refused::NotLive),
        "a Pane session not live"
    );
    assert_eq!(
        stopping.accepts(2, Writer::Page),
        Err(Refused::NotLive),
        "not live comes first"
    );
}

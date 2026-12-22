use super::*;
use keepdeck_fsm::Work;

const HOUR: f64 = 60.0 * MINUTE_MS;
const NOW: f64 = 1_000.0 * DAY_MS;

/// The machine beside a clock, a list and a ledger that writes what it is
/// handed.
struct Run {
    state: State,
    now: f64,
    /// The list answers.
    online: bool,
    /// The ledger writes.
    writes: bool,
    unlisted: Option<f64>,
    looks: Vec<(f64, Option<String>)>,
}

impl Run {
    fn started(looked: Looked, unlisted: Option<f64>) -> Run {
        let mut run = Run { state: State::default(), now: NOW, online: true, writes: true, unlisted, looks: Vec::new() };
        run.send(Event::Ledger { looked, unlisted });
        run
    }

    fn send(&mut self, event: Event) {
        let next = update(&self.state, event);
        self.state = next.state.unwrap_or_else(|| self.state.clone());
        for effect in next.effects {
            let Effect::HandOver { answer, at } = effect else { panic!("not work: {effect:?}") };
            if self.writes {
                let looked = Looked { etag: answer.etag, at: Some(at) };
                self.send(Event::Ledger { looked, unlisted: self.unlisted });
            }
        }
    }

    fn step(&mut self) {
        let owed: Vec<_> = work(&self.state).into_iter().collect();
        let effect = owed.iter().find_map(|work| match work {
            Work::Run(effect) => Some(effect.clone()),
            Work::After(..) => None,
        });
        match effect {
            Some(Effect::ReadClock { ticket }) => self.send(Event::Clock { ticket, now: self.now }),
            Some(Effect::Look { ticket, etag }) => {
                self.looks.push((self.now, etag));
                let answer = Answer { entries: None, etag: Some(format!("tag {}", self.looks.len())) };
                match self.online {
                    true => self.send(Event::Looked { ticket, answer, at: self.now }),
                    false => self.send(Event::Failed(ticket)),
                }
            }
            Some(effect) => panic!("not work: {effect:?}"),
            None => {
                let Some(Work::After(pause, event)) = owed.into_iter().next() else { panic!("it waits for nothing") };
                self.now += pause.as_secs_f64() * 1000.0;
                self.send(event);
            }
        }
    }

    /// The looks of the next `ms`, in hours from its start.
    fn looks_for(&mut self, ms: f64) -> Vec<f64> {
        let start = self.now;
        self.looks.clear();
        while self.now < start + ms {
            self.step();
        }
        self.looks.iter().map(|(at, _)| (at - start) / HOUR).collect()
    }
}

fn looked(at: f64) -> Looked {
    Looked { etag: Some("kept".into()), at: Some(at) }
}

#[test]
fn nothing_is_looked_at_before_the_ledger_has_spoken() {
    assert_eq!(work(&State::default()).into_iter().count(), 0);
}

#[test]
fn a_list_never_looked_at_is_looked_at_a_minute_after_the_start() {
    let mut run = Run::started(Looked::default(), None);
    assert_eq!(run.looks_for(HOUR), [1.0 / 60.0]);
    assert_eq!(run.looks, [(NOW + MINUTE_MS, None)]);
}

#[test]
fn it_is_looked_at_a_day_after_the_last_look_and_not_before() {
    let mut run = Run::started(looked(NOW - 20.0 * HOUR), None);
    let looks = run.looks_for(60.0 * HOUR);
    assert_eq!(looks.len(), 3, "{looks:?}");
    for (look, due) in looks.iter().zip([4.0, looks[0] + 24.0, looks[1] + 24.0]) {
        assert!((due..due + 0.2).contains(look), "{looks:?}");
    }
    assert_eq!(run.looks[0].1.as_deref(), Some("kept"), "with the validator the ledger holds");
    assert_eq!(run.looks[1].1.as_deref(), Some("tag 1"));
}

#[test]
fn a_model_new_to_the_list_is_asked_for_within_the_hour() {
    for minutes_ago in [0.0, 30.0, 300.0] {
        let mut run = Run::started(looked(NOW - minutes_ago * MINUTE_MS), None);
        run.looks_for(5.0 * MINUTE_MS);
        assert!(run.looks.is_empty());
        let (ledger, used) = (looked(NOW - minutes_ago * MINUTE_MS), run.now);
        run.unlisted = Some(used);
        run.send(Event::Ledger { looked: ledger, unlisted: run.unlisted });
        let looks = run.looks_for(HOUR);
        assert!(!looks.is_empty(), "looked at {minutes_ago} minutes before: {looks:?}");
    }
}

#[test]
fn a_model_that_stays_unlisted_is_asked_for_ever_more_rarely_down_to_once_a_day() {
    let mut run = Run::started(looked(NOW - 2.0 * HOUR), Some(NOW));
    let looks = run.looks_for(10.0 * DAY_MS);
    let pauses: Vec<f64> = looks.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(pauses.windows(2).all(|pair| pair[1] >= pair[0] - 0.2), "{pauses:?}");
    assert!(pauses.iter().all(|pause| (0.75..24.2).contains(pause)), "{pauses:?}");
    assert!((13..=16).contains(&looks.len()), "{looks:?}");
}

#[test]
fn a_restart_does_not_begin_the_pauses_anew() {
    let mut run = Run::started(looked(NOW - HOUR), Some(NOW - 9.0 * HOUR));
    let looks = run.looks_for(8.0 * HOUR);
    assert!(matches!(looks[..], [at] if (7.0..7.2).contains(&at)), "in use for eight hours at the last look: {looks:?}");
}

#[test]
fn a_look_that_fails_or_is_never_answered_is_tried_again_after_an_hour() {
    let mut run = Run::started(Looked::default(), None);
    run.online = false;
    let looks = run.looks_for(3.5 * HOUR);
    assert_eq!(looks.len(), 4, "{looks:?}");
    while !matches!(run.state.step, Step::Looking { .. }) {
        run.step();
    }
    let lost = work(&run.state).into_iter().find_map(|work| match work {
        Work::After(pause, event) => Some((pause, event)),
        Work::Run(_) => None,
    });
    let (pause, event) = lost.expect("it is given up on");
    assert_eq!(pause, DEADLINE);
    run.send(event);
    assert!(matches!(run.state.step, Step::Waiting { pause: AFTER_FAILURE, .. }));
}

#[test]
fn a_list_the_ledger_never_wrote_is_not_fetched_again_and_again_and_then_whole() {
    let mut run = Run::started(looked(NOW - 2.0 * DAY_MS), None);
    run.writes = false;
    assert_eq!(run.looks_for(30.0 * HOUR).len(), 2);
    assert!(run.looks.iter().all(|(_, etag)| etag.as_deref() == Some("kept")), "{:?}", run.looks);
}

#[test]
fn a_look_dated_by_a_clock_that_was_ahead_does_not_stop_the_next() {
    let mut run = Run::started(looked(NOW + 300.0 * DAY_MS), None);
    assert_eq!(run.looks_for(HOUR).len(), 1);
}

#[test]
fn what_the_ledger_says_meanwhile_does_not_put_the_next_look_off() {
    let mut run = Run::started(looked(NOW - 2.0 * DAY_MS), None);
    let waiting = run.state.step.clone();
    run.send(Event::Ledger { looked: looked(NOW - 2.0 * DAY_MS), unlisted: Some(NOW) });
    assert_eq!(run.state.step, waiting);
}

#[test]
fn what_belongs_to_a_ticket_that_is_over_changes_nothing() {
    let mut run = Run::started(Looked::default(), None);
    let answer = || Answer { entries: None, etag: None };
    let events = |ticket: u64| {
        [
            Event::ClockDue(ticket),
            Event::Clock { ticket, now: NOW },
            Event::Looked { ticket, answer: answer(), at: NOW },
            Event::Failed(ticket),
            Event::NoAnswer(ticket),
        ]
    };
    let mut steps = 0;
    while steps < 3 {
        let awaited = match run.state.step {
            Step::Unknown => panic!("the ledger has spoken"),
            Step::Waiting { ticket, .. } | Step::ReadingClock { ticket } | Step::Looking { ticket, .. } => ticket,
        };
        for event in (0..awaited).chain([awaited + 1]).flat_map(events) {
            let next = update(&run.state, event.clone());
            assert!(next.state.is_none() && next.effects.is_empty(), "{event:?} at {:?}", run.state.step);
        }
        run.step();
        steps += 1;
    }
    assert_eq!(run.looks.len(), 1, "it went through all three steps");
}

//! The peaks' rules on plain `update` and `work`, one test per rule.

use keepdeck_fsm::Work;

use super::*;
use crate::domain::reading::Filed;

/// Long after every reading here.
const NOW: i64 = 1_000_000;

fn meter(name: &str) -> LimitWindow {
    LimitWindow { filed: Filed::Meter(name.into()), ..window("codex") }
}

fn at_meter(name: &str, on: u8, used_pct: f64, at: i64) -> Reading {
    Reading { window: meter(name), ..reading(on, used_pct, at) }
}

/// The limit went on under "primary" after "secondary".
fn moved_at(at: i64) -> Move {
    Move { from: meter("secondary"), to: meter("primary"), at }
}

fn window(agent: &str) -> LimitWindow {
    LimitWindow {
        agent: agent.into(),
        length_ms: Some(18_000_000),
        scope: None,
        filed: Filed::Position(0),
    }
}

fn day(day: u8) -> Day {
    Day { year: 2026, month: 12, day }
}

fn peak(used_pct: f64, at: i64) -> Peak {
    Peak { used_pct, at, resets_at: None }
}

fn reading(on: u8, used_pct: f64, at: i64) -> Reading {
    Reading { window: window("claude"), day: day(on), peak: peak(used_pct, at) }
}

fn covered(since: i64) -> Line {
    Line::Covered { window: window("claude"), since }
}

fn highest(on: u8, used_pct: f64, at: i64) -> Line {
    Line::Highest { window: window("claude"), day: day(on), peak: peak(used_pct, at) }
}

/// The machine, what it was asked to do and has not been told the end of,
/// and the callers it answered.
struct Run {
    state: State,
    taken: Vec<Ask>,
}

impl Run {
    fn new() -> Run {
        Run { state: State::default(), taken: Vec::new() }
    }

    fn send(&mut self, event: Event) {
        let next = update(&self.state, event);
        self.state = next.state.unwrap_or_else(|| self.state.clone());
        for effect in next.effects {
            match effect {
                Effect::Taken(ask) => self.taken.push(ask),
                other => panic!("work asked for by an event: {other:?}"),
            }
        }
    }

    fn load_attempt(&self) -> Option<u64> {
        work(&self.state).into_iter().find_map(|work| match work {
            Work::Run(Effect::Load { attempt }) => Some(attempt),
            _ => None,
        })
    }

    fn loaded(&mut self, contents: Option<Contents>) {
        let attempt = self.load_attempt().expect("the file is being read");
        self.send(Event::Loaded { attempt, contents });
    }

    fn kept(&mut self, ask: u64, readings: Vec<Reading>) {
        self.send(Event::Kept { ask: Ask(ask), readings, now: NOW });
    }

    fn writing(&self) -> Option<(u64, Save)> {
        work(&self.state).into_iter().find_map(|work| match work {
            Work::Run(Effect::Write { attempt, write }) => Some((attempt, write)),
            _ => None,
        })
    }

    /// End the write under way, and say what it was.
    fn written(&mut self, landed: bool) -> Save {
        let (attempt, write) = self.writing().expect("a write is under way");
        self.send(Event::Written { attempt, landed });
        write
    }

    /// Let the one timer go off, and say how long it was.
    fn wait(&mut self) -> u64 {
        let timers: Vec<_> = work(&self.state)
            .into_iter()
            .filter_map(|work| match work {
                Work::After(delay, event) => Some((delay, event)),
                Work::Run(_) => None,
            })
            .collect();
        let [(delay, event)] = timers.as_slice() else { panic!("one timer: {timers:?}") };
        self.send(event.clone());
        delay.as_secs()
    }

    /// Let the pause after a failed write end.
    fn wait_to_write(&mut self) {
        let due = work(&self.state).into_iter().find_map(|work| match work {
            Work::After(_, event @ Event::WriteDue(_)) => Some(event),
            _ => None,
        });
        self.send(due.expect("a write waits"));
    }

    fn week(&self) -> Vec<(f64, i64)> {
        self.state.between(day(21), day(27)).iter().map(|top| (top.peak.used_pct, top.since)).collect()
    }
}

fn file(lines: Vec<Line>) -> Option<Contents> {
    Some(Contents { lines, foreign: Vec::new() })
}

fn rewrite(lines: Vec<Line>) -> Save {
    Save::Rewrite(Contents { lines, foreign: Vec::new() })
}

#[test]
fn a_reading_raises_its_days_highest_or_changes_nothing() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    run.kept(1, vec![reading(21, 40.0, 100), reading(21, 90.0, 200), reading(21, 60.0, 300), reading(22, 10.0, 400)]);
    assert_eq!(run.written(true), rewrite(vec![covered(100), highest(21, 90.0, 200), highest(22, 10.0, 400)]));
    assert_eq!(run.week(), [(90.0, 100)]);
    assert_eq!(run.state.between(day(22), day(27))[0].peak, peak(10.0, 400));
    assert_eq!(run.state.between(day(23), day(27)), [], "a window not read in those days is not told of");
}

#[test]
fn the_same_lines_twice_change_nothing() {
    let mut run = Run::new();
    let readings = vec![reading(21, 40.0, 100), reading(21, 90.0, 200), reading(21, 90.0, 300)];
    run.loaded(file(vec![]));
    run.kept(1, readings.clone());
    run.written(true);
    let before = run.state.clone();
    run.kept(2, readings);
    assert_eq!(run.state, before);
    assert_eq!(run.taken, [Ask(1), Ask(2)]);
}

#[test]
fn a_raise_after_the_start_is_added_to_the_file() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    run.kept(1, vec![reading(21, 40.0, 100)]);
    run.written(true);
    run.kept(2, vec![reading(21, 40.0, 100), reading(21, 41.0, 200)]);
    assert_eq!(run.written(true), Save::Append(vec![highest(21, 41.0, 200)]));
}

#[test]
fn a_restart_keeps_every_peak_and_leaves_one_line_per_window_and_day() {
    let mut run = Run::new();
    // The readings of the 21st are gone; the 22nd's go on.
    run.kept(1, vec![reading(22, 30.0, 500), reading(22, 35.0, 600)]);
    assert_eq!(run.writing(), None, "nothing is written before the file was read");
    run.loaded(file(vec![covered(100), highest(21, 40.0, 100), highest(21, 90.0, 200), highest(22, 30.0, 500)]));
    assert_eq!(
        run.written(true),
        rewrite(vec![covered(100), highest(21, 90.0, 200), highest(22, 35.0, 600)])
    );
    assert_eq!(run.week(), [(90.0, 100)]);
    assert_eq!(run.writing(), None);
}

#[test]
fn a_window_is_covered_from_its_earliest_reading_when_first_seen() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    run.kept(1, vec![reading(23, 10.0, 300), reading(22, 5.0, 200)]);
    run.written(true);
    run.kept(2, vec![reading(21, 1.0, 100)]);
    assert_eq!(run.week(), [(10.0, 200)], "one older reading does not cover the time after it");
}

#[test]
fn the_earlier_start_stays_whichever_came_first() {
    let of = |agent: &str, at| Reading { window: window(agent), ..reading(21, 10.0, at) };
    let line = |agent: &str, since| Line::Covered { window: window(agent), since };
    // The file knows codex longer than the readings kept, and pi shorter; of
    // claude it knows nothing.
    let held = || file(vec![line("codex", 50), line("pi", 400)]);
    let kept = || vec![of("claude", 100), of("codex", 200), of("pi", 300)];
    let since = |run: &Run| run.week().into_iter().map(|(_, since)| since).collect::<Vec<_>>();
    let mut file_first = Run::new();
    file_first.loaded(held());
    file_first.kept(1, kept());
    assert_eq!(since(&file_first), [100, 50, 300]);
    let mut kept_first = Run::new();
    kept_first.kept(1, kept());
    kept_first.loaded(held());
    assert_eq!(since(&kept_first), [100, 50, 300]);
    let (Some((_, one)), Some((_, other))) = (file_first.writing(), kept_first.writing()) else { panic!("both are written") };
    assert_eq!(one, other);
}

#[test]
fn a_week_half_covered_says_since_when_and_one_not_covered_is_not_told_of() {
    let mut run = Run::new();
    run.loaded(file(vec![covered(300), highest(24, 40.0, 300), highest(30, 90.0, 900)]));
    let [week] = &run.state.between(day(21), day(27))[..] else { panic!("one window") };
    assert_eq!((week.peak, week.since), (peak(40.0, 300), 300));
    assert_eq!(run.state.between(day(14), day(20)), []);
}

#[test]
fn a_window_whose_first_line_was_lost_is_covered_from_its_first_peak() {
    let mut run = Run::new();
    run.loaded(file(vec![highest(22, 5.0, 200), highest(21, 9.0, 100)]));
    assert_eq!(run.week(), [(9.0, 100)]);
}

#[test]
fn a_failed_write_is_owed_and_lands_later() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    run.kept(1, vec![reading(21, 40.0, 100)]);
    assert!(run.state.owes(), "not in the file before the write landed");
    assert_eq!(run.taken, []);
    let first = run.written(false);
    assert_eq!(run.taken, [Ask(1)], "who waits is not held up by a disk that refuses");
    assert_eq!(run.week(), [(40.0, 100)], "the answer is right meanwhile");
    let mut waited = Vec::new();
    for _ in 0..5 {
        assert!(run.state.owes());
        assert_eq!(run.writing(), None);
        waited.push(run.wait());
        assert_eq!(run.written(false), first);
    }
    assert_eq!(waited, [5, 15, 30, 60, 60]);
    run.wait();
    run.written(true);
    assert!(!run.state.owes());
    assert_eq!(work(&run.state), Owed::nothing());
}

#[test]
fn readings_not_handed_in_are_owed() {
    let mut run = Run::new();
    assert!(run.state.owes());
    run.loaded(file(vec![covered(100), highest(21, 40.0, 100)]));
    assert!(run.state.owes(), "the readings kept may hold a higher one");
    run.kept(1, vec![]);
    run.written(true);
    assert!(!run.state.owes());
}

#[test]
fn a_raise_during_a_write_goes_into_the_next() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    run.kept(1, vec![reading(21, 40.0, 100)]);
    let under_way = run.writing();
    run.kept(2, vec![reading(21, 50.0, 200)]);
    assert_eq!(run.writing(), under_way, "one write at a time");
    run.written(true);
    assert_eq!(run.taken, [], "the second's reading is still to land");
    assert_eq!(run.written(true), Save::Append(vec![highest(21, 50.0, 200)]));
    assert_eq!(run.taken, [Ask(1), Ask(2)]);
}

#[test]
fn a_file_that_could_not_be_read_is_never_written_anew() {
    let mut run = Run::new();
    run.kept(1, vec![reading(22, 30.0, 500)]);
    assert!(run.state.owes());
    run.loaded(None);
    assert_eq!(run.wait(), 5);
    assert_eq!(run.load_attempt(), None, "it is not read again while it is written");
    assert_eq!(run.written(true), Save::Append(vec![covered(500), highest(22, 30.0, 500)]));
    assert_eq!(run.taken, [Ask(1)]);
    run.loaded(None);
    assert_eq!(run.wait(), 15);
    // Read at last: the older peaks are there, and only now it is tidied.
    run.loaded(file(vec![covered(100), highest(21, 90.0, 200), covered(500), highest(22, 30.0, 500)]));
    assert_eq!(
        run.written(true),
        rewrite(vec![covered(100), highest(21, 90.0, 200), highest(22, 30.0, 500)])
    );
    assert_eq!(run.week(), [(90.0, 100)]);
}

#[test]
fn an_unreadable_line_survives_the_rewrite() {
    let mut run = Run::new();
    let foreign = vec!["{\"kind\":\"of a newer build\"}".to_string()];
    run.loaded(Some(Contents { lines: vec![], foreign: foreign.clone() }));
    run.kept(1, vec![reading(21, 40.0, 100)]);
    assert_eq!(
        run.written(true),
        Save::Rewrite(Contents { lines: vec![covered(100), highest(21, 40.0, 100)], foreign })
    );
}

#[test]
fn with_nothing_known_no_file_is_made() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    run.kept(1, vec![]);
    assert_eq!(run.writing(), None);
    assert!(!run.state.owes());
    assert_eq!(run.taken, [Ask(1)]);
}

#[test]
fn a_reading_stamped_ahead_of_the_clock_is_not_believed() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    run.kept(1, vec![reading(21, 40.0, NOW + AHEAD_MS), reading(22, 99.0, NOW + AHEAD_MS + 1)]);
    assert_eq!(run.week(), [(40.0, NOW + AHEAD_MS)]);
}

#[test]
fn what_ends_after_its_attempt_is_over_changes_nothing() {
    let mut run = Run::new();
    let read = run.load_attempt().unwrap();
    run.loaded(None);
    let before = run.state.clone();
    run.send(Event::Loaded { attempt: read, contents: file(vec![highest(21, 90.0, 200)]) });
    assert_eq!(run.state, before);
    run.kept(1, vec![reading(21, 40.0, 100)]);
    let (attempt, _) = run.writing().unwrap();
    run.written(false);
    run.wait_to_write();
    let before = run.state.clone();
    run.send(Event::Written { attempt, landed: true });
    assert_eq!(run.state, before, "the write under way is another one");
}

#[test]
fn like_windows_are_kept_apart() {
    let other = |filed| Reading { window: LimitWindow { filed, ..window("codex") }, ..reading(21, 70.0, 100) };
    let mut run = Run::new();
    run.loaded(file(vec![]));
    run.kept(1, vec![
        reading(21, 40.0, 100),
        other(Filed::Position(0)),
        other(Filed::Position(1)),
        other(Filed::Meter("primary".into())),
    ]);
    assert_eq!(run.week().len(), 4);
}

#[test]
fn a_portion_is_settled_once_the_file_has_it_and_stays_so() {
    let mut run = Run::new();
    let hand = |portion, readings| Event::Handed { portion, readings, moves: vec![], now: NOW };
    run.loaded(file(vec![]));
    assert_eq!(run.state.settled(), 0);
    run.send(hand(1, vec![reading(21, 40.0, 100)]));
    assert_eq!(run.state.settled(), 0, "the write is under way");
    run.written(false);
    assert_eq!(run.state.settled(), 0, "it did not land");
    run.wait();
    run.written(true);
    assert_eq!(run.state.settled(), 1);
    run.send(hand(2, vec![reading(21, 50.0, 200)]));
    run.send(hand(3, vec![reading(21, 60.0, 300)]));
    assert_eq!(run.state.settled(), 1, "what was settled stays so");
    run.written(true);
    assert_eq!(run.state.settled(), 1, "the third was not in that write");
    run.written(true);
    assert_eq!(run.state.settled(), 3);
    run.send(hand(4, vec![reading(21, 60.0, 400)]));
    assert_eq!(run.state.settled(), 4, "nothing of it is higher");
}

#[test]
fn a_portion_of_nothing_is_settled_at_once_and_one_before_the_file_was_read_is_not() {
    let mut empty = Run::new();
    empty.send(Event::Handed { portion: 1, readings: vec![], moves: vec![], now: NOW });
    assert_eq!(empty.state.settled(), 1);
    let mut run = Run::new();
    run.send(Event::Handed { portion: 1, readings: vec![reading(21, 40.0, 100)], moves: vec![], now: NOW });
    assert_eq!(run.state.settled(), 0);
    run.loaded(None);
    assert_eq!(run.state.settled(), 0);
    run.written(true);
    assert_eq!(run.state.settled(), 1, "added to a file not read, it is in it");
}

/// What is told of the week: each limit's window, its peak and its start.
fn told(run: &Run) -> Vec<(LimitWindow, f64, i64)> {
    run.state.between(day(21), day(27)).into_iter().map(|top| (top.window, top.peak.used_pct, top.since)).collect()
}

#[test]
fn a_limit_that_moved_is_one_by_its_first_name_though_its_readings_are_gone() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    let readings = vec![at_meter("secondary", 21, 40.0, 100), at_meter("primary", 22, 60.0, 200)];
    run.send(Event::Handed { portion: 1, readings, moves: vec![moved_at(200)], now: NOW });
    let one = vec![(meter("secondary"), 60.0, 100)];
    assert_eq!(told(&run), one);
    let Save::Rewrite(written) = run.written(true) else { panic!("written anew") };
    let mut next = Run::new();
    next.loaded(Some(written));
    next.send(Event::Handed { portion: 1, readings: vec![], moves: vec![], now: NOW });
    assert_eq!(told(&next), one, "the file alone says so");
}

#[test]
fn a_meter_read_again_after_the_move_was_another_limit() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    let readings = vec![at_meter("secondary", 21, 40.0, 100), at_meter("primary", 22, 60.0, 200)];
    run.send(Event::Handed { portion: 1, readings, moves: vec![moved_at(200)], now: NOW });
    run.send(Event::Handed { portion: 2, readings: vec![at_meter("secondary", 23, 41.0, 300)], moves: vec![], now: NOW });
    assert_eq!(told(&run), [(meter("primary"), 60.0, 200), (meter("secondary"), 41.0, 100)]);
}

#[test]
fn every_move_is_kept_and_one_told_again_adds_nothing() {
    let mut run = Run::new();
    let line = |at| Line::Moved(moved_at(at));
    run.loaded(file(vec![line(400), line(200), line(200)]));
    run.send(Event::Handed { portion: 1, readings: vec![], moves: vec![moved_at(400)], now: NOW });
    assert_eq!(run.written(true), rewrite(vec![line(200), line(400)]));
    run.send(Event::Handed { portion: 2, readings: vec![], moves: vec![moved_at(200)], now: NOW });
    assert_eq!(run.writing(), None);
}

#[test]
fn a_move_is_owed_until_it_is_in_the_file() {
    let mut run = Run::new();
    run.loaded(file(vec![covered(100)]));
    run.send(Event::Handed { portion: 1, readings: vec![], moves: vec![], now: NOW });
    run.written(true);
    run.send(Event::Handed { portion: 2, readings: vec![], moves: vec![moved_at(200)], now: NOW });
    assert_eq!(run.state.settled(), 1);
    assert_eq!(run.written(true), Save::Append(vec![Line::Moved(moved_at(200))]));
    assert_eq!(run.state.settled(), 2);
}

#[test]
fn moves_that_do_not_agree_join_nothing() {
    let to = |name: &str| Move { to: meter(name), ..moved_at(200) };
    let mut run = Run::new();
    run.loaded(file(vec![]));
    let readings = vec![at_meter("secondary", 21, 40.0, 100), at_meter("a", 22, 60.0, 200), at_meter("b", 22, 50.0, 200)];
    run.send(Event::Handed { portion: 1, readings, moves: vec![to("a"), to("b")], now: NOW });
    assert_eq!(told(&run).len(), 3);
}

/// The way back from "primary" to "secondary".
fn back_at(at: i64) -> Move {
    Move { from: meter("primary"), to: meter("secondary"), at }
}

#[test]
fn a_limit_that_moved_back_is_one_by_the_meter_it_came_back_from() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    // The peak of the 21st is higher than what was read after the way back,
    // so the day does not show that "secondary" was read again.
    let readings = vec![at_meter("secondary", 21, 42.0, 100), at_meter("primary", 21, 41.0, 200)];
    run.send(Event::Handed { portion: 1, readings, moves: vec![moved_at(200), back_at(300)], now: NOW });
    assert_eq!(told(&run), [(meter("primary"), 42.0, 100)]);
    run.send(Event::Handed { portion: 2, readings: vec![at_meter("secondary", 22, 43.0, 400)], moves: vec![], now: NOW });
    assert_eq!(told(&run), [(meter("primary"), 43.0, 100)], "and once the days show it");
}

#[test]
fn there_and_back_and_there_again_is_one_limit() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    let readings = vec![
        at_meter("secondary", 21, 40.0, 100),
        at_meter("primary", 22, 41.0, 200),
        at_meter("secondary", 23, 42.0, 300),
        at_meter("primary", 24, 43.0, 400),
    ];
    let moves = vec![moved_at(200), back_at(300), moved_at(400)];
    run.send(Event::Handed { portion: 1, readings, moves, now: NOW });
    assert_eq!(told(&run), [(meter("secondary"), 43.0, 100)]);
}

#[test]
fn moves_in_a_ring_leave_each_meter_its_own_name() {
    let step = |from: &str, to: &str, at| Move { from: meter(from), to: meter(to), at };
    let mut run = Run::new();
    run.loaded(file(vec![]));
    let readings = vec![at_meter("a", 21, 40.0, 100), at_meter("b", 22, 41.0, 200), at_meter("c", 23, 42.0, 300)];
    let moves = vec![step("a", "b", 200), step("b", "c", 300), step("c", "a", 400), step("d", "e", 200)];
    run.send(Event::Handed { portion: 1, readings, moves, now: NOW });
    assert_eq!(told(&run), [(meter("a"), 40.0, 100), (meter("b"), 41.0, 200), (meter("c"), 42.0, 300)]);
}

#[test]
fn a_week_without_a_reading_is_told_from_one_nothing_is_known_of() {
    let mut run = Run::new();
    assert_eq!(run.state.known_since(), None);
    run.loaded(file(vec![covered(300), Line::Covered { window: window("codex"), since: 200 }]));
    assert_eq!((run.state.between(day(21), day(27)), run.state.known_since()), (vec![], Some(200)));
}

#[test]
fn a_limit_first_read_after_the_week_is_told_apart_from_one_that_had_no_reading() {
    let of = |name: &str, on: u8, at: i64| Reading { window: window(name), day: day(on), peak: peak(40.0, at) };
    let mut run = Run::new();
    run.loaded(file(vec![]));
    let readings = vec![of("read", 22, 200), of("border", 27, 700), of("before", 20, 100), of("after", 28, 800)];
    run.send(Event::Handed { portion: 1, readings, moves: vec![], now: NOW });
    let later = |on: u8| run.state.later_known(day(on)).expect("all is known");
    assert_eq!(later(27), [LaterKnown { window: window("after"), since: 800 }], "not one read on the week's last day");
    assert_eq!(later(28), []);
    assert_eq!(later(19).len(), 4);
}

#[test]
fn no_limit_is_called_later_known_while_an_earlier_reading_may_come_to_light() {
    let mut run = Run::new();
    assert_eq!(run.state.later_known(day(20)), None);
    run.send(Event::Handed { portion: 1, readings: vec![reading(22, 40.0, 500)], moves: vec![], now: NOW });
    run.loaded(None);
    assert_eq!(run.state.later_known(day(20)), None, "the file could not be read");
    run.written(true);
    run.wait();
    run.loaded(file(vec![covered(300), highest(21, 30.0, 300)]));
    assert_eq!(run.state.later_known(day(20)), Some(vec![LaterKnown { window: window("claude"), since: 300 }]), "by the file's reading");
    let mut unseeded = Run::new();
    unseeded.loaded(file(vec![covered(300), highest(21, 30.0, 300)]));
    assert_eq!(unseeded.state.later_known(day(20)), None, "the readings kept were not handed in");
}

#[test]
fn a_limit_known_early_under_its_old_meter_is_not_later_known() {
    let mut run = Run::new();
    run.loaded(file(vec![]));
    let readings = vec![at_meter("secondary", 14, 40.0, 100), at_meter("primary", 28, 60.0, 200)];
    run.send(Event::Handed { portion: 1, readings: readings.clone(), moves: vec![moved_at(200)], now: NOW });
    assert_eq!(run.state.later_known(day(27)), Some(vec![]));
    let one = LaterKnown { window: meter("secondary"), since: 100 };
    assert_eq!(run.state.later_known(day(13)), Some(vec![one]), "one limit, by its first name");
    let mut apart = Run::new();
    apart.loaded(file(vec![]));
    apart.send(Event::Handed { portion: 1, readings, moves: vec![], now: NOW });
    let other = LaterKnown { window: meter("primary"), since: 200 };
    assert_eq!(apart.state.later_known(day(27)), Some(vec![other]), "it was the move that joined them");
}

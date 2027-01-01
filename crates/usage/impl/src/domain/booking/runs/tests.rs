//! A log of one count, in seconds. Its first total is dated 100, when its
//! processes had run for 50; the process of the second ran for 30.

use super::*;

const COUNT: f64 = 7.0;

/// It was written by `until` at the latest.
fn total(running: f64, until: Option<f64>, started: Option<f64>) -> Tally {
    let ms = |seconds: f64| seconds * 1_000.0;
    Tally { began: COUNT, until: until.map(ms), latest: until.map(ms), running: Some(ms(running)), started: started.map(ms) }
}

/// Enter it, and say what is lost before it.
fn enter(runs: &mut Edit, at: f64, total: Tally) -> Option<(f64, f64)> {
    runs.enter(&total, at * 1_000.0).map(|lost| (lost.after / 1_000.0, lost.up_to / 1_000.0))
}

fn first() -> Edit {
    let mut runs = Runs::default().edit();
    assert_eq!(enter(&mut runs, 100.0, total(50.0, Some(102.0), Some(50.0))), None, "nothing is lost before the first");
    runs.current.edit()
}

fn is_lost(runs: &Edit, at: f64) -> bool {
    runs.is_lost(COUNT, at * 1_000.0)
}

#[test]
fn what_is_lost_ends_where_the_process_of_the_total_began() {
    // It is dated 200 and was written by 203: its process began at 170 to 173.
    for (started, begun) in [
        (None, Some(170.0)),
        (Some(168.9), Some(170.0)),
        (Some(169.0), Some(169.0)),
        (Some(180.0), Some(180.0)),
        (Some(188.0), Some(188.0)),
        (Some(188.1), None),
    ] {
        let lost = enter(&mut first(), 200.0, total(80.0, Some(203.0), started));
        assert_eq!(lost, begun.map(|begun| (100.0, begun)), "started {started:?}");
    }
    for (started, begun) in [(185.0, Some(185.0)), (185.1, None)] {
        let lost = enter(&mut first(), 200.0, total(80.0, None, Some(started)));
        assert_eq!(lost, begun.map(|begun| (100.0, begun)), "until when it was written is not known, started {started}");
    }
}

/// The processes of the count paused for a long time, and the last one did
/// nothing for longer before it ended: how long they ran says that its total,
/// dated 1000, was written by 1100, and it was by 1700. It ran for 800, so it
/// began at 200 to 900.
#[test]
fn a_process_can_have_begun_long_after_its_total_seems_to_say() {
    for (started, begun) in [(500.0, Some(500.0)), (915.0, Some(915.0)), (915.1, None)] {
        let told = Tally { latest: Some(1_700_000.0), ..total(850.0, Some(1_100.0), Some(started)) };
        let mut runs = first();
        assert_eq!(enter(&mut runs, 1_000.0, told), begun.map(|begun| (100.0, begun)), "started {started}");
        enter(&mut runs, 2_000.0, total(851.0, Some(2_000.0), None));
        let before = runs.lost_after(COUNT, 1_001_000.0);
        assert_eq!(before.and_then(|process| process.until), Some(1_100_000.0), "a call can be in it up to then, all the same");
    }
}

#[test]
fn lost_is_what_is_dated_after_the_total_before_and_up_to_the_start() {
    let mut runs = first();
    assert!(!is_lost(&runs, 150.0), "no total tells of it yet");
    enter(&mut runs, 200.0, total(80.0, Some(203.0), Some(171.0)));
    let lost: Vec<f64> = [99.0, 100.0, 100.5, 150.0, 171.0, 171.5, 250.0].into_iter().filter(|at| is_lost(&runs, *at)).collect();
    assert_eq!(lost, [100.5, 150.0, 171.0]);
    assert!(!runs.is_lost(COUNT + 1.0, 150_000.0), "for another count it is not");
    enter(&mut runs, 300.0, total(90.0, Some(301.0), Some(290.0)));
    assert!(is_lost(&runs, 150.0) && !is_lost(&runs, 190.0) && is_lost(&runs, 250.0), "each stretch stays");
}

/// The start the total tells of is that of the last process. The figures of
/// the total say nothing here: its running time names it.
#[test]
fn a_total_is_entered_once_by_how_long_its_processes_ran() {
    let mut runs = first();
    let before = runs.current.clone();
    assert_eq!(enter(&mut runs, 300.0, total(50.0, None, Some(290.0))), None);
    assert_eq!(enter(&mut runs, 300.0, Tally { running: None, ..total(0.0, None, Some(290.0)) }), None, "it does not say how long");
    assert_eq!((runs.changes(), runs.current == before), (vec![], true));
    assert_eq!(enter(&mut runs, 300.0, total(51.0, None, Some(299.5))), Some((100.0, 299.5)));
    let change = runs.changes();
    assert_eq!(change.iter().map(|change| (change.process.running, change.new)).collect::<Vec<_>>(), [(51_000.0, true)]);
}

/// It ends one stretch and begins another, and takes nothing back.
#[test]
fn an_older_total_entered_late_divides_the_stretch() {
    let mut runs = first();
    // The start is far behind where its running time puts it.
    assert_eq!(enter(&mut runs, 300.0, total(90.0, Some(301.0), Some(290.0))), None, "the total between is missing");
    assert!(!is_lost(&runs, 150.0));
    let mut without_a_start = first();
    assert_eq!(enter(&mut without_a_start, 300.0, total(90.0, Some(301.0), None)), Some((100.0, 260.0)));
    assert_eq!(enter(&mut without_a_start, 200.0, total(80.0, Some(203.0), Some(171.0))), None);
    let lost: Vec<f64> = [150.0, 190.0, 250.0, 270.0].into_iter().filter(|at| is_lost(&without_a_start, *at)).collect();
    assert_eq!(lost, [150.0, 250.0]);
}

#[test]
fn a_call_a_total_holds_is_not_lost_and_an_end_only_moves_on() {
    let mut runs = first();
    enter(&mut runs, 200.0, total(80.0, Some(203.0), Some(171.0)));
    let mut runs = runs.current.edit();
    assert_eq!(runs.lost_after(COUNT, 101_000.0).map(|process| (process.running, process.until)), Some((50_000.0, Some(102_000.0))));
    for (held, end) in [(102.0, 102.0), (101.0, 102.0), (103.0, 103.0)] {
        runs.hold(COUNT, 100_000.0, held * 1_000.0);
        assert!(!is_lost(&runs, end) && is_lost(&runs, end + 0.1), "held up to {end}");
    }
    let change = runs.changes();
    assert_eq!(change.iter().map(|change| (change.process.ended, change.new)).collect::<Vec<_>>(), [(103_000.0, false)], "the other total's end stays");
    runs.hold(COUNT, 200_000.0, 202_000.0);
    enter(&mut runs, 300.0, total(90.0, Some(301.0), Some(290.0)));
    assert!(!is_lost(&runs, 202.0) && is_lost(&runs, 202.1));
}

/// A late total splits a stretch, but its own date is earlier than the
/// preceding end. The overlapping stretches disagree about who can hold a call.
#[test]
fn the_first_process_wins_an_overlap_and_a_hold_moves_every_tied_end() {
    let mut runs = first();
    enter(&mut runs, 200.0, total(90.0, Some(230.0), Some(190.0)));
    enter(&mut runs, 90.0, total(80.0, Some(210.0), Some(171.0)));
    let before = |runs: &Edit, at| runs.lost_after(COUNT, at).map(|p| p.running);
    assert_eq!(before(&runs, 150_000.0), Some(50_000.0));
    assert_eq!(before(&runs, 180_000.0), Some(80_000.0));

    runs.hold(COUNT, 90_000.0, 100_000.0);
    runs.hold(COUNT, 99_000.0, 172_000.0);
    assert_eq!(before(&runs, 172_000.0), None);
    assert_eq!(before(&runs, 180_000.0), Some(80_000.0));
    let changes: Vec<_> = runs.changes().iter().map(|c| (c.process.running, c.process.ended, c.new)).collect();
    assert_eq!(changes, [(50_000.0, 172_000.0, false), (80_000.0, 172_000.0, true), (90_000.0, 200_000.0, true)]);
}

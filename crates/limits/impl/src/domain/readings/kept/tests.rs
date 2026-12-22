use super::*;
use crate::domain::reading::Filed as FiledBy;

const MINUTE: i64 = 60_000;
const NOW: i64 = 1_797_940_800_000;
/// Longer than a five-hour window's readings are kept.
const OLD: i64 = 460;

fn window() -> LimitWindow {
    LimitWindow { agent: "codex".into(), length_ms: Some(300 * MINUTE), scope: None, filed: FiledBy::Position(0) }
}

/// A reading made so many minutes ago.
fn line(ago: i64, used_pct: f64) -> Line {
    let read = Read { used_pct, at: NOW - ago * MINUTE, flight_ms: Some(0), resets_at: None };
    Line { window: window(), read, pane: None }
}

fn journal(lines: Vec<Line>) -> Option<Journal> {
    Some(Journal { lines, torn: false })
}

/// The attempt and what is asked, where one thing is.
fn ask(kept: &Kept) -> Option<(u64, Ask)> {
    let asks = kept.asks();
    assert!(asks.len() <= 1, "never two at once: {asks:?}");
    asks.into_iter().next()
}

fn asked(kept: &Kept) -> Option<Ask> {
    ask(kept).map(|(_, ask)| ask)
}

fn append(lines: Vec<Line>) -> Option<Ask> {
    Some(Ask::Save(Save::Append(lines)))
}

fn rewrite(lines: Vec<Line>) -> Option<Ask> {
    Some(Ask::Save(Save::Rewrite(lines)))
}

fn load(kept: &mut Kept, journal: Option<Journal>) -> Option<Portion> {
    let Some((attempt, Ask::Load)) = ask(kept) else { panic!("no read is asked for") };
    kept.loaded(attempt, journal, NOW)
}

fn land(kept: &mut Kept, landed: bool) {
    match ask(kept) {
        Some((attempt, Ask::Save(_))) => kept.written(attempt, landed),
        Some((attempt, Ask::Copy)) => kept.copied(attempt, landed),
        other => panic!("nothing is written: {other:?}"),
    }
}

/// The one pause that runs, over; its length in seconds.
fn wait(kept: &mut Kept) -> u64 {
    let times = kept.times();
    let [(attempt, lasts)] = times[..] else { panic!("one pause: {times:?}") };
    kept.time_over(attempt);
    lasts.as_secs()
}

fn uses(kept: &Kept) -> Vec<f64> {
    kept.reads(&window()).map(|read| read.used_pct).collect()
}

/// The journal read, with what it held, and all of it settled.
fn begun(lines: Vec<Line>) -> Kept {
    let mut kept = Kept::default();
    let portion = load(&mut kept, journal(lines)).unwrap();
    kept.settled(portion.number);
    kept
}

#[test]
fn a_new_reading_is_kept_owed_and_handed_on_and_an_echo_is_not() {
    let mut kept = begun(vec![line(20, 1.0)]);
    let portion = kept.take(vec![line(10, 2.0)], NOW).unwrap();
    assert_eq!((portion.number, portion.lines), (2, vec![line(10, 2.0)]));
    assert_eq!(asked(&kept), append(vec![line(10, 2.0)]));
    land(&mut kept, true);
    assert_eq!(kept.take(vec![line(9, 2.0), line(30, 5.0), line(OLD, 9.0)], NOW), None);
    assert_eq!((asked(&kept), uses(&kept)), (None, vec![1.0, 2.0]));
}

#[test]
fn what_did_not_land_lands_later_with_what_came_since() {
    let mut kept = begun(vec![]);
    kept.take(vec![line(20, 1.0)], NOW);
    land(&mut kept, false);
    kept.take(vec![line(10, 2.0)], NOW);
    assert_eq!(asked(&kept), None, "no second write before its pause");
    assert_eq!(wait(&mut kept), 5);
    assert_eq!(asked(&kept), append(vec![line(20, 1.0), line(10, 2.0)]));
    for pause in [15, 30, 60, 60] {
        land(&mut kept, false);
        assert_eq!(wait(&mut kept), pause);
    }
    land(&mut kept, true);
    assert_eq!((asked(&kept), kept.times()), (None, vec![]));
}

#[test]
fn a_reading_during_a_write_goes_into_the_next() {
    let mut kept = begun(vec![]);
    kept.take(vec![line(20, 1.0)], NOW);
    kept.take(vec![line(10, 2.0)], NOW);
    assert_eq!(asked(&kept), append(vec![line(20, 1.0)]));
    land(&mut kept, true);
    assert_eq!(asked(&kept), append(vec![line(10, 2.0)]));
}

#[test]
fn old_lines_leave_the_journal_only_after_the_peaks_have_them_and_a_copy_is_kept() {
    let mut kept = Kept::default();
    let held = vec![line(OLD, 90.0), line(20, 1.0)];
    let portion = load(&mut kept, journal(held.clone())).unwrap();
    assert_eq!((portion.number, &portion.lines), (1, &held), "with what is dropped for age");
    assert_eq!(uses(&kept), [1.0]);
    assert_eq!(asked(&kept), None, "the peaks have not settled it");
    kept.settled(1);
    assert_eq!(asked(&kept), Some(Ask::Copy));
    land(&mut kept, true);
    assert_eq!(asked(&kept), rewrite(vec![line(20, 1.0)]));
    land(&mut kept, true);
    assert_eq!(asked(&kept), None);
}

#[test]
fn it_waits_for_the_last_portion_and_adds_meanwhile() {
    let mut kept = Kept::default();
    load(&mut kept, journal(vec![line(OLD, 90.0)]));
    assert_eq!(kept.take(vec![line(10, 2.0)], NOW).unwrap().number, 2);
    kept.settled(1);
    assert_eq!(asked(&kept), append(vec![line(10, 2.0)]));
    land(&mut kept, true);
    assert_eq!(asked(&kept), None, "the second is not settled");
    kept.settled(2);
    assert_eq!(asked(&kept), Some(Ask::Copy));
}

#[test]
fn without_a_good_copy_the_journal_is_only_added_to() {
    let mut kept = begun(vec![line(OLD, 90.0)]);
    land(&mut kept, false);
    kept.take(vec![line(10, 2.0)], NOW);
    assert_eq!(asked(&kept), append(vec![line(10, 2.0)]));
    land(&mut kept, true);
    kept.settled(2);
    assert_eq!(asked(&kept), None);
    assert_eq!(wait(&mut kept), 5);
    assert_eq!(asked(&kept), Some(Ask::Copy), "tried again");
}

#[test]
fn a_line_that_waits_is_in_the_journal_written_anew() {
    let mut kept = begun(vec![line(OLD, 90.0), line(20, 1.0)]);
    let Some((copy, Ask::Copy)) = ask(&kept) else { panic!("a copy first") };
    kept.take(vec![line(10, 2.0)], NOW);
    kept.settled(2);
    kept.copied(copy, true);
    assert_eq!(asked(&kept), rewrite(vec![line(20, 1.0), line(10, 2.0)]));
    land(&mut kept, false);
    wait(&mut kept);
    assert_eq!(asked(&kept), rewrite(vec![line(20, 1.0), line(10, 2.0)]));
    land(&mut kept, true);
    assert_eq!(asked(&kept), None, "not added once more");
}

#[test]
fn a_journal_that_could_not_be_read_is_added_to_and_read_again() {
    let mut kept = Kept::default();
    assert!(!kept.begun());
    assert_eq!(load(&mut kept, None), None);
    assert!(kept.begun());
    assert_eq!(kept.take(vec![line(10, 2.0)], NOW), None, "the peaks hear of nothing yet");
    assert_eq!(asked(&kept), append(vec![line(10, 2.0)]));
    land(&mut kept, true);
    for pause in [5, 15, 30, 60, 60] {
        assert_eq!(asked(&kept), None);
        assert_eq!(wait(&mut kept), pause);
        load(&mut kept, None);
    }
    wait(&mut kept);
    let portion = load(&mut kept, journal(vec![line(20, 1.0), line(10, 2.0)])).unwrap();
    assert_eq!((portion.number, &portion.lines), (1, &vec![line(20, 1.0), line(10, 2.0)]), "the one in both once");
    assert_eq!(uses(&kept), [1.0, 2.0]);
    kept.settled(portion.number);
    assert_eq!(asked(&kept), None);
}

#[test]
fn a_reading_not_in_the_journal_yet_is_owed_once_it_is_read() {
    let mut kept = Kept::default();
    kept.take(vec![line(10, 2.0)], NOW);
    assert_eq!(asked(&kept), Some(Ask::Load), "no write beside the read");
    load(&mut kept, journal(vec![line(20, 1.0)]));
    assert_eq!(asked(&kept), append(vec![line(10, 2.0)]));
}

#[test]
fn a_journal_with_a_torn_line_or_one_twice_is_tidied() {
    for (lines, torn) in [(vec![line(20, 1.0)], true), (vec![line(20, 1.0), line(20, 1.0)], false)] {
        let mut kept = Kept::default();
        load(&mut kept, Some(Journal { lines, torn }));
        kept.settled(1);
        assert_eq!(asked(&kept), Some(Ask::Copy));
        land(&mut kept, true);
        assert_eq!(asked(&kept), rewrite(vec![line(20, 1.0)]));
    }
}

#[test]
fn what_ends_after_its_attempt_is_over_changes_nothing() {
    let mut kept = begun(vec![]);
    kept.take(vec![line(20, 1.0)], NOW);
    let (first, _) = ask(&kept).unwrap();
    land(&mut kept, false);
    wait(&mut kept);
    let now = kept.clone();
    kept.written(first, true);
    kept.loaded(0, None, NOW);
    kept.copied(first, true);
    kept.time_over(first);
    assert_eq!(kept, now);
}

#[test]
fn a_read_whose_pause_ends_as_a_write_starts_waits_for_it() {
    let mut kept = Kept::default();
    load(&mut kept, None);
    let (pause, _) = kept.times()[0];
    kept.take(vec![line(10, 2.0)], NOW);
    kept.time_over(pause);
    assert_eq!(asked(&kept), append(vec![line(10, 2.0)]), "not read beside the write");
    land(&mut kept, true);
    assert_eq!(asked(&kept), Some(Ask::Load), "and right after it");
}

#[test]
fn old_lines_that_gather_in_a_long_run_leave_the_journal_too() {
    for (count, leaves) in [(OLD_LINES, true), (OLD_LINES - 1, false)] {
        let mut kept = begun((0..count as i64).map(|ago| line(300 - ago, ago as f64 / 10.0)).collect());
        assert_eq!(asked(&kept), None);
        let later = NOW + OLD * MINUTE;
        let read = Read { at: later, ..line(0, 50.0).read };
        let portion = kept.take(vec![Line { read, ..line(0, 50.0) }], later).unwrap();
        kept.settled(portion.number);
        land(&mut kept, true);
        assert_eq!(asked(&kept), leaves.then_some(Ask::Copy), "{count}");
    }
}

#[test]
fn a_journal_not_read_is_not_written_anew_however_much_of_it_is_old() {
    let mut kept = Kept::default();
    load(&mut kept, None);
    for ago in (0..=OLD_LINES as i64).rev() {
        // A whole point apart: each must tell something new to be kept.
        kept.take(vec![line(ago, (ago % 2) as f64)], NOW - ago * MINUTE);
        land(&mut kept, true);
    }
    let later = NOW + OLD * MINUTE;
    let new = Line { read: Read { at: later, ..line(0, 50.0).read }, ..line(0, 50.0) };
    kept.take(vec![new.clone()], later);
    assert_eq!(uses(&kept), [50.0], "the journal has the old ones");
    assert_eq!(asked(&kept), append(vec![new]));
    land(&mut kept, true);
    assert_eq!(asked(&kept), None);
}

#[test]
fn what_no_file_has_yet_is_not_dropped_for_age_before_the_peaks_have_it() {
    let mut kept = Kept::default();
    load(&mut kept, None);
    kept.take(vec![line(0, 90.0)], NOW);
    land(&mut kept, false);
    let later = NOW + OLD * MINUTE;
    let new = Line { read: Read { at: later, ..line(0, 1.0).read }, ..line(0, 1.0) };
    kept.take(vec![new.clone()], later);
    let (read_again, _) = kept.times()[0];
    kept.time_over(read_again);
    let (attempt, _) = ask(&kept).unwrap();
    let portion = kept.loaded(attempt, journal(vec![]), later).unwrap();
    assert_eq!(portion.lines, [line(0, 90.0), new]);
    assert_eq!(uses(&kept), [1.0], "then it is");
}

#[test]
fn a_line_that_landed_though_its_write_failed_is_there_once() {
    let mut kept = Kept::default();
    load(&mut kept, None);
    let (read_again, _) = kept.times()[0];
    kept.take(vec![line(10, 2.0)], NOW);
    land(&mut kept, false);
    kept.time_over(read_again);
    let portion = load(&mut kept, journal(vec![line(10, 2.0)])).unwrap();
    assert_eq!((portion.lines, uses(&kept)), (vec![line(10, 2.0)], vec![2.0]));
    kept.settled(1);
    assert_eq!(asked(&kept), None, "the journal has it");
}

#[test]
fn what_came_in_before_the_journal_was_read_goes_out_with_it() {
    let mut kept = Kept::default();
    let told_less = Read { flight_ms: None, ..line(20, 1.0).read };
    assert_eq!(kept.take(vec![Line { read: told_less, ..line(20, 1.0) }], NOW), None);
    assert_eq!(kept.take(vec![line(10, 2.0)], NOW), None);
    let portion = load(&mut kept, journal(vec![line(30, 3.0), line(20, 1.0)])).unwrap();
    assert_eq!((portion.number, portion.lines), (1, vec![line(30, 3.0), line(20, 1.0), line(10, 2.0)]));
}

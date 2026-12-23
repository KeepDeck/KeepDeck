//! The series' rules, one test per rule. Minutes are counted from `NOW`.

use super::*;

const NOW: i64 = 1_797_206_400_000;
const FIVE_HOURS: i64 = 5 * HOUR_MS;
const WEEK: i64 = 7 * DAY_MS;

/// A reading `minutes` after `NOW` of a window that ends `reset` minutes
/// after it.
fn read(minutes: i64, used_pct: f64, reset: i64) -> Read {
    Read { used_pct, at: NOW + minutes * MINUTE_MS, flight_ms: None, resets_at: Some(NOW + reset * MINUTE_MS) }
}

fn endless(minutes: i64, used_pct: f64) -> Read {
    Read { resets_at: None, ..read(minutes, used_pct, 0) }
}

const FIVE_H: Period = Period { length_ms: Some(FIVE_HOURS), starts_at: None, resets_at: None };

/// How much each reading of the present run used.
fn run(reads: &[Read]) -> Vec<f64> {
    present_run(reads, &FIVE_H).iter().map(|read| read.used_pct).collect()
}

#[test]
fn a_reading_is_kept_for_a_change_or_a_beat() {
    let last = read(-30, 10.0, 155);
    let after = |ms: i64, used_pct: f64| Read { at: last.at + ms, used_pct, ..last };
    assert!(worth_keeping(None, &last));
    assert!(!worth_keeping(Some(&last), &after(2_000, 10.0)), "nothing new");
    assert!(!worth_keeping(Some(&last), &after(2_000, 10.05)), "what a division leaves over");
    assert!(worth_keeping(Some(&last), &after(2_000, 10.5)));
    assert!(worth_keeping(Some(&last), &Read { resets_at: None, ..after(2_000, 10.0) }));
    assert!(worth_keeping(Some(&last), &after(HEARTBEAT_MS, 10.0)));
    assert!(!worth_keeping(Some(&last), &after(-1, 50.0)), "an old one never rewrites what came after");
    assert!(!worth_keeping(Some(&last), &after(0, 50.0)));
}

#[test]
fn a_run_ends_where_the_reset_moved_and_not_where_use_fell() {
    assert_eq!(run(&[read(-60, 90.0, -40), read(-30, 3.0, 260), read(-20, 5.0, 260)]), [3.0, 5.0]);
    assert_eq!(run(&[read(-60, 10.0, -40), read(-30, 11.0, 260)]), [11.0], "the reset alone says it");
    let spike = [read(-44, 13.0, 155), read(-20, 17.0, 155), read(-6, 19.0, 155), read(-5, 8.0, 155), read(0, 19.0, 155)];
    assert_eq!(run(&spike).len(), 5, "one low figure between two honest ones");
}

#[test]
fn a_window_refilled_under_its_own_reset_begins_a_new_run() {
    let reads = |pcts: &[f64]| pcts.iter().zip(-9..).map(|(pct, at)| read(at, *pct, 155)).collect::<Vec<_>>();
    // As answers begun before the refill were once kept, in turn with those after.
    assert_eq!(run(&reads(&[97.0, 99.0, 0.0, 99.0, 0.0, 99.0, 0.0, 0.0, 1.0, 3.0])), [1.0, 3.0]);
    assert_eq!(run(&reads(&[40.0, 60.0, 5.0, 7.0])), [5.0, 7.0], "not to nothing");
    assert_eq!(run(&reads(&[97.0, 99.0, 0.0])), [0.0], "the newest is taken at its word");
    assert_eq!(run(&reads(&[20.0, 5.0, 9.0, 14.0, 19.0, 24.0])), [5.0, 9.0, 14.0, 19.0, 24.0], "used up again step by step");
    assert_eq!(run(&reads(&[60.0, 8.0, 8.5, 60.0])).len(), 4, "a false figure told twice");
    assert_eq!(run(&reads(&[4.0, 3.0, 4.0])).len(), 3, "a point is rounding");
}

#[test]
fn without_a_reset_a_fall_ends_the_run() {
    assert_eq!(run(&[endless(-60, 90.0), endless(-30, 3.0), endless(-20, 5.0)]), [3.0, 5.0]);
    assert_eq!(run(&[endless(-60, 4.0), endless(-30, 3.0)]), [4.0, 3.0], "a point is rounding");
}

#[test]
fn a_window_waiting_for_its_first_use_is_one_run() {
    // Every poll of it answers with an end one length after the request.
    let idle = |minutes: i64| read(minutes, 0.0, minutes + 300);
    assert_eq!(run(&[idle(-240), idle(-120), idle(0)]), [0.0, 0.0, 0.0]);
    let before = read(-5_000, 29.0, -4_000);
    assert_eq!(run(&[before, idle(-63), idle(-61), idle(-60), read(-55, 1.0, 240), read(-30, 4.0, 240)]), [1.0, 4.0]);
}

/// The window at 40% that ends at `NOW`, and then a reading `ms` from there.
fn turns(ms: i64, flight_ms: Option<i64>, used_pct: f64, reset: i64) -> bool {
    let before = Stood { used_pct: 40.0, resets_at: Some(NOW) };
    turned_over(before, &Read { at: NOW + ms, flight_ms, ..read(0, used_pct, reset) }, SERIES_REFILL)
}

#[test]
fn a_window_is_over_once_its_provider_looked_after_the_reset() {
    assert!(turns(0, Some(0), 45.0, 300), "no fall is needed");
    assert!(turns(MINUTE_MS, None, 45.0, 300));
    assert!(!turns(-30_000, Some(0), 45.0, 300), "looked at before the reset, it was corrected");
    assert!(!turns(-5_000, Some(3_000), 45.0, 300), "sent and answered before it");
}

#[test]
fn a_window_refilled_before_its_reset_turned_over() {
    let days = -3 * DAY_MS;
    assert!(turns(days, Some(0), 0.0, WEEK / MINUTE_MS));
    assert!(turns(days, None, 38.9, 300));
    assert!(!turns(days, Some(0), 39.0, 300), "a point is rounding");
    assert!(!turns(days, Some(0), 0.0, 1), "the same reset: a false figure");
    assert!(!turns(days, Some(0), 0.0, -300), "a reset does not move back");
}

#[test]
fn a_reading_whose_flight_crossed_the_reset_turns_over_only_a_refilled_window() {
    assert!(turns(-5_000, Some(7_000), 1.0, 300));
    assert!(!turns(-5_000, Some(7_000), 45.0, 2), "a correction keeps climbing");
    assert!(!turns(-5_000, Some(7_000), 39.0, 300));
    assert!(turns(-5_000, Some(7_000), 38.9, 300));
    let jitter = Read { at: NOW + MINUTE_MS, resets_at: Some(NOW + SAME_RESET_MS), ..read(0, 1.0, 0) };
    assert!(!turned_over(Stood { used_pct: 40.0, resets_at: Some(NOW) }, &jitter, SERIES_REFILL));
    // An empty window is a new one, though the old one was empty too.
    let crossing = |used_pct| Read { at: NOW - 5_000, flight_ms: Some(7_000), ..read(0, used_pct, 300) };
    let empty = Stood { used_pct: 0.0, resets_at: Some(NOW) };
    assert!(turned_over(empty, &crossing(0.0), SERIES_REFILL));
    assert!(!turned_over(empty, &crossing(SIGNIFICANT_PCT), SERIES_REFILL));
}

#[test]
fn a_reading_whose_flight_is_not_known_has_a_minute() {
    assert!(turns(-50_000, None, 2.0, 300));
    assert!(!turns(-50_000, None, 45.0, 300));
    let empty = Stood { used_pct: 0.0, resets_at: Some(NOW) };
    let after = |ms| turned_over(empty, &Read { at: NOW - ms, ..read(0, 0.0, 300) }, SERIES_REFILL);
    assert!(after(50_000));
    assert!(!after(70_000));
}

#[test]
fn a_run_is_told_from_its_first_use_and_an_unused_one_whole() {
    let used = |pcts: &[f64]| run(&pcts.iter().zip(-9..).map(|(pct, at)| read(at, *pct, 155)).collect::<Vec<_>>());
    assert_eq!(used(&[0.0, 0.0, 0.0, 1.0, 2.0]), [1.0, 2.0]);
    assert_eq!(used(&[0.0, 0.05, 1.0, 0.0, 2.0]), [1.0, 0.0, 2.0]);
    assert_eq!(used(&[0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
    assert!(used(&[]).is_empty());
}

#[test]
fn a_window_that_states_its_start_owns_nothing_read_before_it() {
    let month = Period { length_ms: Some(30 * DAY_MS), starts_at: Some(NOW), resets_at: Some(NOW + 31 * DAY_MS) };
    // Stamped a second before the start and said to be answered then too, so
    // the reset alone does not tell the old month's reading from the new.
    let early = Read { at: NOW - 1_000, flight_ms: Some(0), ..read(0, 0.0, 44_640) };
    let reads = [read(-5, 1.0, 0), early, read(0, 2.0, 44_640), read(20, 4.0, 44_640)];
    assert_eq!(present_run(&reads, &FIVE_H), reads);
    assert_eq!(present_run(&reads, &month), reads[2..]);
}

#[test]
fn a_window_owns_nothing_read_before_it_began_though_no_fall_was_seen() {
    let week = |ends: i64| Period { length_ms: Some(WEEK), starts_at: None, resets_at: Some(NOW + ends * MINUTE_MS) };
    // Refilled an hour after the first reading, and used up again to where it
    // was before anybody looked.
    let ends = WEEK / MINUTE_MS - 1_000;
    let unseen = [read(-1_060, 60.0, 5_000), read(-10, 62.0, ends), read(0, 63.0, ends)];
    assert_eq!(present_run(&unseen, &week(ends)), unseen[1..]);
    // Not used yet, it begins with each reading anew, and is one run.
    let idle = |minutes: i64| read(minutes, 0.0, minutes + WEEK / MINUTE_MS);
    let waiting = [idle(-240), idle(-120), idle(0)];
    assert_eq!(present_run(&waiting, &week(WEEK / MINUTE_MS)), waiting);
}

#[test]
fn readings_are_kept_for_one_and_a_half_lengths() {
    let kept = |length_ms, age: i64| alive(&Read { at: NOW - age, ..read(0, 1.0, 0) }, length_ms, NOW);
    for (length_ms, longest) in [
        (Some(FIVE_HOURS), 450 * MINUTE_MS),
        (Some(HOUR_MS), 6 * HOUR_MS),
        (Some(WEEK), 252 * HOUR_MS),
        (Some(365 * DAY_MS), 45 * DAY_MS),
        (None, WEEK),
    ] {
        assert!(kept(length_ms, longest), "{length_ms:?}");
        assert!(!kept(length_ms, longest + 1), "{length_ms:?}");
    }
    assert!(kept(None, -MINUTE_MS));
    assert!(!kept(None, -MINUTE_MS - 1), "stamped ahead of the clock");
}

#[test]
fn a_month_read_around_the_clock_is_kept_whole_and_chatter_is_not() {
    let every = |count: i64, step: i64| (0..count).map(|index| Read { at: NOW - (count - 1 - index) * step, ..read(0, 1.0, 0) }).collect::<Vec<_>>();
    let mut month = every(12_960, HEARTBEAT_MS);
    month.extend(every(1_000, HEARTBEAT_MS / 2));
    prune(&mut month, |read| read, Some(30 * DAY_MS), NOW);
    assert_eq!(month.len(), 13_960);
    let chatter = every(5_000, 1_000);
    let mut kept = chatter.clone();
    prune(&mut kept, |read| read, Some(FIVE_HOURS), NOW);
    assert_eq!(kept, chatter[5_000 - 4_090..], "the newest stay");
}

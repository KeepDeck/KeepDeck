//! The forecast's rules, one test per rule. Minutes are counted from `NOW`.

use super::*;

const NOW: i64 = 1_797_206_400_000;
const MIN: i64 = 60_000;
const DAY: i64 = 24 * 60 * MIN;

/// Five hours that end in 2 h 35 min.
const FIVE_H: Period = Period { length_ms: Some(300 * MIN), starts_at: None, resets_at: Some(NOW + 155 * MIN) };

fn read(minutes: f64, used_pct: f64, period: &Period) -> Read {
    Read { used_pct, at: NOW + (minutes * MIN as f64) as i64, flight_ms: None, resets_at: period.resets_at }
}

fn reads(period: &Period, points: &[(f64, f64)]) -> Vec<Read> {
    points.iter().map(|(minutes, pct)| read(*minutes, *pct, period)).collect()
}

/// A steady climb of `pace` points a minute, up to `last` now.
fn climb(period: &Period, pace: f64, points: i32, step: f64, last: f64) -> Vec<Read> {
    (0..points).rev().map(|back| f64::from(back) * step).map(|ago| read(-ago, last - pace * ago, period)).collect()
}

fn five_h(points: &[(f64, f64)]) -> Forecast {
    forecast(&reads(&FIVE_H, points), &FIVE_H, NOW)
}

fn out(forecast: Forecast) -> (i64, Urgency) {
    match forecast {
        Forecast::Out { out_at, urgency } => (out_at, urgency),
        other => panic!("runs out: {other:?}"),
    }
}

#[test]
fn too_little_to_go_by_is_not_known() {
    assert_eq!(five_h(&[]), Forecast::Unknown);
    assert_eq!(five_h(&[(0.0, 10.0)]), Forecast::Unknown);
    assert_eq!(five_h(&[(-4.9, 10.0), (0.0, 11.0)]), Forecast::Unknown);
    assert_ne!(five_h(&[(-5.0, 10.0), (0.0, 11.0)]), Forecast::Unknown);
}

#[test]
fn the_longer_the_window_the_more_it_takes() {
    let week = Period { length_ms: Some(7 * DAY), starts_at: None, resets_at: Some(NOW + 6 * DAY) };
    assert_eq!(forecast(&reads(&week, &[(-10.0, 2.0), (0.0, 30.0)]), &week, NOW), Forecast::Unknown);
    // 1% of a February is 6 h 43 min, of a December 7 h 26 min.
    let month = |days: i64| Period { length_ms: Some(30 * DAY), starts_at: Some(NOW + (18 - days) * DAY), resets_at: Some(NOW + 18 * DAY) };
    let steady = climb(&month(28), 0.002, 42, 10.0, 20.0);
    assert!(matches!(forecast(&steady, &month(28), NOW), Forecast::Lasts { .. }));
    assert_eq!(forecast(&steady, &month(31), NOW), Forecast::Unknown);
}

#[test]
fn a_pace_that_does_not_reach_the_limit_lasts() {
    let Forecast::Lasts { out_at, end_pct } = forecast(&climb(&FIVE_H, 0.1, 5, 10.0, 62.0), &FIVE_H, NOW) else { panic!() };
    assert!((out_at - (NOW + 380 * MIN)).abs() <= 1);
    assert!((end_pct - 77.5).abs() < 1e-6);
}

#[test]
fn a_pace_that_reaches_it_says_when_and_how_urgent_it_is() {
    let (at, urgency) = out(forecast(&climb(&FIVE_H, 0.29, 5, 10.0, 62.0), &FIVE_H, NOW));
    assert!((at - (NOW + 131 * MIN)).abs() < MIN);
    assert_eq!(urgency, Urgency::Warn);
    assert_eq!(out(forecast(&climb(&FIVE_H, 1.0, 5, 10.0, 88.0), &FIVE_H, NOW)).1, Urgency::Critical);
    let (at, urgency) = out(forecast(&climb(&FIVE_H, 1.0, 5, 10.0, 100.0), &FIVE_H, NOW));
    assert_eq!((at, urgency), (NOW, Urgency::Critical), "it is reached");
}

#[test]
fn reaching_it_just_before_the_reset_is_too_close_to_call() {
    // 3 minutes before the reset; five hours leave a margin of 6.
    let pace = |minutes: f64| climb(&FIVE_H, 38.0 / minutes, 5, 10.0, 62.0);
    assert_eq!(out(forecast(&pace(152.0), &FIVE_H, NOW)).1, Urgency::TooClose);
    assert_eq!(out(forecast(&pace(148.0), &FIVE_H, NOW)).1, Urgency::Warn);
}

#[test]
fn without_a_reset_every_pace_reaches_the_limit() {
    let plan = Period { length_ms: None, starts_at: None, resets_at: None };
    assert_eq!(out(forecast(&climb(&plan, 0.01, 5, 60.0, 30.0), &plan, NOW)).1, Urgency::Warn);
    assert_eq!(forecast(&climb(&plan, 0.1, 2, 14.9, 30.0), &plan, NOW), Forecast::Unknown);
}

#[test]
fn a_flat_run_is_idle_and_a_falling_one_contradicts_itself() {
    assert_eq!(forecast(&climb(&FIVE_H, 0.0, 5, 10.0, 62.3), &FIVE_H, NOW), Forecast::Idle);
    assert_eq!(five_h(&[(-40.0, 88.0), (-30.0, 90.0), (-20.0, 1.0), (-10.0, 3.0), (0.0, 4.0)]), Forecast::Contradictory);
}

#[test]
fn a_window_that_is_over_has_no_forecast() {
    let over = Period { resets_at: Some(NOW), ..FIVE_H };
    assert_eq!(forecast(&climb(&over, 0.5, 5, 10.0, 62.0), &over, NOW), Forecast::Unknown);
}

#[test]
fn only_the_present_run_counts() {
    let after = Period { resets_at: Some(NOW + 265 * MIN), ..FIVE_H };
    let mut reads = reads(&after, &[(-40.0, 95.0), (-30.0, 2.0), (-15.0, 4.0), (0.0, 6.0)]);
    reads[0].resets_at = Some(NOW - 35 * MIN);
    assert!(matches!(forecast(&reads, &after, NOW), Forecast::Lasts { .. }));
}

#[test]
fn hours_of_zeros_before_the_first_use_change_nothing() {
    let week = Period { length_ms: Some(7 * DAY), starts_at: None, resets_at: Some(NOW + 3 * DAY) };
    let used: Vec<Read> = (0..29).map(|index| f64::from(index) * 5.0).map(|since| read(since - 140.0, 1.0 + 0.05 * since, &week)).collect();
    let mut all: Vec<Read> = (0..96).map(|index| read(f64::from(index) * 5.0 - 620.0, 0.0, &week)).collect();
    all.extend(&used);
    out(forecast(&all, &week, NOW));
    assert_eq!(forecast(&all, &week, NOW), forecast(&used, &week, NOW));
}

#[test]
fn the_pace_is_taken_from_the_last_readings_only() {
    assert_eq!(five_h(&[(-50.0, 5.0), (-40.0, 62.0), (-20.0, 62.0), (0.0, 62.0)]), Forecast::Idle, "45 minutes of five hours");
    // Counted from the newest reading: a tick of the clock drops none.
    let burst = reads(&FIVE_H, &[(-46.0, 10.0), (-44.0, 30.0), (-30.0, 30.2), (-4.0, 30.4)]);
    let before = forecast(&burst, &FIVE_H, NOW);
    assert!(matches!(before, Forecast::Lasts { .. }));
    assert_eq!(forecast(&burst, &FIVE_H, NOW + 2 * MIN), before);
}

#[test]
fn a_hard_turn_weighs_more_than_one_long_past() {
    let period = Period { resets_at: Some(NOW + 300 * MIN), ..FIVE_H };
    let tail = |pcts: [f64; 10]| {
        let points: Vec<_> = pcts.iter().zip(-9..).map(|(pct, step)| (f64::from(step) * 5.0, *pct)).collect();
        out(forecast(&reads(&period, &points), &period, NOW))
    };
    let begun = tail([40.0, 40.0, 40.0, 40.0, 40.0, 40.0, 40.0, 40.0, 40.0, 70.0]);
    let ended = tail([40.0, 70.0, 70.0, 70.0, 70.0, 70.0, 70.0, 70.0, 70.0, 70.0]);
    assert_eq!((begun.1, ended.1), (Urgency::Critical, Urgency::Warn));
    assert!(ended.0 - begun.0 > 90 * MIN);
}

#[test]
fn a_point_of_rounding_at_both_ends_hardly_moves_the_pace() {
    let period = Period { resets_at: Some(NOW + 600 * MIN), ..FIVE_H };
    let points: Vec<_> = (0..21)
        .map(|index| f64::from(index) * 2.2)
        .map(|since| {
            let off = if since == 0.0 { 1.0 } else if since == 44.0 { -1.0 } else { 0.0 };
            (since - 44.0, (13.0 + 0.16 * since).round() + off)
        })
        .collect();
    let (at, _) = out(forecast(&reads(&period, &points), &period, NOW));
    let pace = (100.0 - points[20].1) / ((at - NOW) as f64 / MIN as f64);
    assert!((0.135..0.175).contains(&pace), "{pace}");
}

#[test]
fn silence_keeps_a_verdict_and_never_makes_it_worse() {
    let steady = climb(&FIVE_H, 0.29, 5, 10.0, 62.0);
    assert_eq!(out(forecast(&steady, &FIVE_H, NOW + 10 * MIN)).1, Urgency::Warn);
    // 20 minutes to go by the pace, after 20 of silence.
    assert_eq!(out(five_h(&[(-40.0, 70.0), (-20.0, 80.0)])).1, Urgency::Warn);
    assert_eq!(five_h(&[(-40.0, 70.0), (-20.0, 90.0)]), Forecast::Unknown, "reached, says nothing but silence");
    // The same pace with readings still coming in.
    assert_eq!(out(five_h(&[(-26.0, 77.0), (-6.0, 90.0)])).1, Urgency::Critical);
}

#[test]
fn a_reading_half_an_hour_old_is_no_evidence() {
    let steady = climb(&FIVE_H, 0.1, 5, 10.0, 62.0);
    assert!(matches!(forecast(&steady, &FIVE_H, NOW + STALE_MS), Forecast::Lasts { .. }));
    assert_eq!(forecast(&steady, &FIVE_H, NOW + STALE_MS + 1), Forecast::Unknown);
}

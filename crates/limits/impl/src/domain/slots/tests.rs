use super::*;

const RESET: i64 = 1_797_000_000_000;

fn meter(name: &str) -> LimitWindow {
    LimitWindow { agent: "codex".into(), length_ms: Some(604_800_000), scope: None, filed: Filed::Meter(name.into()) }
}

fn read(at: i64, used_pct: f64) -> Read {
    Read { used_pct, at, flight_ms: Some(0), resets_at: Some(RESET) }
}

fn told(name: &str, used_pct: f64) -> Told {
    Told { window: meter(name), read: read(1, used_pct) }
}

fn kept(name: &str, (from, to): (i64, i64), used_pct: f64) -> Kept {
    Kept { window: meter(name), first: read(from, used_pct), last: read(to, used_pct) }
}

/// The move, first read under its new meter at `at`.
fn from_to(from: &str, to: &str, at: i64) -> Vec<Move> {
    vec![Move { from: meter(from), to: meter(to), at }]
}

/// 13 December: the weekly limit left "secondary" and went on as "primary".
#[test]
fn a_limit_that_changed_its_meter_goes_on() {
    assert_eq!(moved(&[told("secondary", 40.0)], &[told("primary", 41.0)]), from_to("secondary", "primary", 1));
    let kept = [kept("primary", (300, 400), 41.0), kept("secondary", (100, 200), 40.0)];
    assert_eq!(moved_among(&kept), from_to("secondary", "primary", 300));
}

#[test]
fn a_meter_still_reported_or_still_read_did_not_move() {
    let both = [told("secondary", 40.0), told("primary", 41.0)];
    assert_eq!(moved(&[told("secondary", 40.0)], &both), []);
    assert_eq!(moved(&both, &[told("primary", 41.0)]), [], "one of two went, and nothing came");
    let beside = [kept("secondary", (100, 301), 40.0), kept("primary", (300, 400), 41.0)];
    assert_eq!(moved_among(&beside), []);
    let one_report = [kept("secondary", (100, 100), 40.0), kept("primary", (100, 100), 40.0)];
    assert_eq!(moved_among(&one_report), []);
}

#[test]
fn only_like_windows_of_one_reset_are_one_limit() {
    let differs = |change: fn(&mut Told)| {
        let mut new = told("primary", 40.0);
        change(&mut new);
        moved(&[told("secondary", 40.0)], &[new])
    };
    assert_eq!(differs(|new| new.read.resets_at = Some(RESET + 59_999)).len(), 1);
    assert_eq!(differs(|new| new.read.resets_at = Some(RESET - 59_999)).len(), 1);
    assert_eq!(differs(|new| new.read.resets_at = Some(RESET + 60_000)), []);
    assert_eq!(differs(|new| new.read.resets_at = None), []);
    assert_eq!(differs(|new| new.window.agent = "other".into()), []);
    assert_eq!(differs(|new| new.window.length_ms = Some(18_000_000)), []);
    assert_eq!(differs(|new| new.window.scope = Some("model".into())), []);
    assert_eq!(differs(|new| new.window.filed = Filed::Position(0)), []);
    let by_place = Told { window: LimitWindow { filed: Filed::Position(0), ..meter("") }, read: read(1, 40.0) };
    assert_eq!(moved(&[by_place], &[told("primary", 40.0)]), []);
    let endless = |name| Told { read: Read { resets_at: None, ..read(1, 40.0) }, ..told(name, 40.0) };
    assert_eq!(moved(&[endless("secondary")], &[endless("primary")]), []);
}

#[test]
fn a_reading_far_lower_is_another_limit() {
    assert_eq!(moved(&[told("secondary", 40.0)], &[told("primary", 35.0)]).len(), 1);
    assert_eq!(moved(&[told("secondary", 40.0)], &[told("primary", 34.0)]), []);
    let lower = [kept("secondary", (100, 200), 40.0), kept("primary", (300, 400), 34.0)];
    assert_eq!(moved_among(&lower), []);
}

#[test]
fn of_two_that_fit_none_is_joined() {
    assert_eq!(moved(&[told("a", 40.0)], &[told("b", 40.0), told("c", 40.0)]), []);
    assert_eq!(moved(&[told("a", 40.0), told("b", 40.0)], &[told("c", 40.0)]), []);
    let three = [kept("a", (100, 200), 40.0), kept("b", (300, 400), 40.0), kept("c", (300, 400), 40.0)];
    assert_eq!(moved_among(&three), []);
}

#[test]
fn a_limit_that_moved_back_is_one_live_and_split_once_loaded() {
    let mut slots = Slots::default();
    slots.join(moved(&[told("secondary", 40.0)], &[told("primary", 41.0)]));
    slots.join(moved(&[told("primary", 41.0)], &[told("secondary", 42.0)]));
    assert_eq!(slots.windows_of(&meter("primary")), [meter("secondary"), meter("primary")]);
    let back = [kept("secondary", (100, 600), 40.0), kept("primary", (300, 400), 41.0)];
    assert_eq!(moved_among(&back), []);
}

#[test]
fn a_limit_keeps_its_first_name() {
    let mut slots = Slots::default();
    assert_eq!(slots.limit_of(&meter("b")), &meter("b"));
    slots.join(from_to("a", "b", 1));
    slots.join(from_to("b", "c", 2));
    assert_eq!(slots.limit_of(&meter("c")), &meter("a"));
    assert_eq!(slots.windows_of(&meter("a")), [meter("a"), meter("b"), meter("c")]);
}

#[test]
fn two_windows_of_one_report_are_two_limits_again() {
    let mut slots = Slots::default();
    slots.join(from_to("a", "b", 1));
    slots.part(&[meter("b"), meter("other")]);
    assert_eq!(slots.limit_of(&meter("b")), &meter("a"));
    slots.part(&[meter("a"), meter("b")]);
    assert_eq!(slots.limit_of(&meter("b")), &meter("b"));
}

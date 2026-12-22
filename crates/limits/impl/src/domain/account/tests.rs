use super::*;

const FIVE_HOURS: i64 = 18_000_000;

fn window(meter: Option<&str>, used_pct: f64, read_at: i64) -> AccountWindow {
    AccountWindow {
        meter: meter.map(String::from),
        scope: None,
        period: Period { length_ms: Some(FIVE_HOURS), starts_at: None, resets_at: Some(9_000) },
        used_pct,
        parts: vec![],
        read_at,
        read_by: Some(read_at),
    }
}

fn extra(used_this_month: f64, read_at: i64) -> Extra {
    Extra { currency: "USD".into(), used_this_month, monthly_cap: None, balance: None, read_at }
}

fn whole(at: i64, windows: Vec<AccountWindow>) -> Known {
    Known { account: Account::Reported { windows, extra: None, at, pane: None }, stated_at: Some(at) }
}

fn partial(at: i64, windows: Vec<AccountWindow>) -> Known {
    Known { stated_at: None, ..whole(at, windows) }
}

fn folded(reports: Vec<Known>) -> Known {
    reports.into_iter().fold(None, |held: Option<Known>, sent| Some(merged(held.as_ref(), sent))).unwrap()
}

/// Every window's meter and use.
fn uses(known: &Known) -> Vec<(Option<&str>, f64)> {
    let Account::Reported { windows, .. } = &known.account else { return vec![] };
    windows.iter().map(|window| (window.meter.as_deref(), window.used_pct)).collect()
}

fn a(used_pct: f64, at: i64) -> AccountWindow {
    window(Some("a"), used_pct, at)
}

fn b(used_pct: f64, at: i64) -> AccountWindow {
    window(Some("b"), used_pct, at)
}

#[test]
fn the_newer_report_wins_and_of_two_as_old_the_one_held() {
    assert_eq!(uses(&folded(vec![whole(10, vec![a(1.0, 10)]), whole(20, vec![a(2.0, 20)])])), [(Some("a"), 2.0)]);
    assert_eq!(uses(&folded(vec![whole(20, vec![a(2.0, 20)]), whole(10, vec![a(1.0, 10)])])), [(Some("a"), 2.0)]);
    let held = whole(10, vec![a(1.0, 10)]);
    assert_eq!(merged(Some(&held), whole(10, vec![a(2.0, 10)])), held);
}

#[test]
fn a_partial_report_changes_only_what_it_names() {
    let known = folded(vec![whole(10, vec![a(1.0, 10), b(5.0, 10)]), partial(20, vec![a(2.0, 20)])]);
    assert_eq!(uses(&known), [(Some("a"), 2.0), (Some("b"), 5.0)]);
    assert_eq!((known.account.at(), known.stated_at), (20, Some(10)));
}

#[test]
fn a_poll_overtaken_by_a_session_still_tells_what_only_it_knows() {
    let known =
        folded(vec![whole(10, vec![a(1.0, 10)]), partial(30, vec![a(3.0, 30)]), whole(20, vec![a(2.0, 20), b(7.0, 20)])]);
    assert_eq!(uses(&known), [(Some("a"), 3.0), (Some("b"), 7.0)]);
}

#[test]
fn a_late_report_brings_back_nothing_a_newer_whole_one_removed() {
    let known = folded(vec![whole(10, vec![a(1.0, 10), b(5.0, 10)]), whole(30, vec![a(3.0, 30)])]);
    assert_eq!(uses(&known), [(Some("a"), 3.0)]);
    assert_eq!(uses(&merged(Some(&known), whole(20, vec![b(6.0, 20)]))), [(Some("a"), 3.0)]);
    assert_eq!(uses(&merged(Some(&known), partial(40, vec![b(8.0, 40)]))), [(Some("a"), 3.0), (Some("b"), 8.0)]);
}

#[test]
fn whichever_lands_first_the_account_is_the_same() {
    let cached = whole(10, vec![a(1.0, 10), b(5.0, 10)]);
    let live = whole(20, vec![a(2.0, 20)]);
    let one = folded(vec![cached.clone(), live.clone()]);
    assert_eq!(uses(&one), [(Some("a"), 2.0)]);
    assert_eq!(folded(vec![live, cached]), one);
}

#[test]
fn a_window_as_old_as_a_whole_statement_is_left_as_it_was() {
    let held = whole(10, vec![a(1.0, 10)]);
    assert_eq!(uses(&merged(Some(&held), whole(10, vec![]))), [(Some("a"), 1.0)], "read as late, it stays");
    assert_eq!(uses(&merged(Some(&held), partial(10, vec![b(5.0, 10)]))), [(Some("a"), 1.0)], "read as late, it does not join");
}

#[test]
fn the_account_names_the_pane_of_its_newest_report() {
    let from = |name: &str, at| {
        let account = Account::Reported { windows: vec![a(1.0, at)], extra: None, at, pane: Some(name.into()) };
        Known { account, stated_at: Some(at) }
    };
    for reports in [vec![from("old", 10), from("new", 20)], vec![from("new", 20), from("old", 10)]] {
        let Account::Reported { pane, .. } = folded(reports).account else { panic!("reported") };
        assert_eq!(pane.as_deref(), Some("new"));
    }
}

#[test]
fn extra_usage_is_merged_as_a_window_is() {
    let with = |at: i64, stated: bool, amount: Option<(f64, i64)>| {
        let account =
            Account::Reported { windows: vec![], extra: amount.map(|(used, at)| extra(used, at)), at, pane: None };
        Known { account, stated_at: stated.then_some(at) }
    };
    let held = with(10, true, Some((5.0, 10)));
    let spent = |known: &Known| match &known.account {
        Account::Reported { extra, .. } => extra.as_ref().map(|extra| (extra.used_this_month, extra.read_at)),
        Account::Unavailable { .. } => None,
    };
    assert_eq!(spent(&merged(Some(&held), with(20, false, None))), Some((5.0, 10)));
    assert_eq!(spent(&merged(Some(&held), with(20, false, Some((6.0, 20))))), Some((6.0, 20)));
    let gone = merged(Some(&held), with(20, true, None));
    assert_eq!(spent(&gone), None);
    assert_eq!(spent(&merged(Some(&gone), with(15, false, Some((5.5, 15))))), None);
}

#[test]
fn like_windows_without_a_meter_are_told_by_their_order_where_they_can_be() {
    let held = whole(10, vec![window(None, 1.0, 10), window(None, 2.0, 10)]);
    let known = merged(Some(&held), partial(20, vec![window(None, 9.0, 20)]));
    assert_eq!(uses(&known), [(None, 1.0), (None, 2.0)], "the one named could be either");
    let known = merged(Some(&held), partial(20, vec![window(None, 8.0, 20), window(None, 9.0, 20)]));
    assert_eq!(uses(&known), [(None, 8.0), (None, 9.0)]);
}

#[test]
fn a_meter_is_the_same_window_whatever_its_length() {
    let mut longer = a(2.0, 20);
    longer.period.length_ms = Some(2 * FIVE_HOURS);
    let known = folded(vec![whole(10, vec![b(5.0, 10), a(1.0, 10)]), partial(20, vec![longer])]);
    assert_eq!(uses(&known), [(Some("b"), 5.0), (Some("a"), 2.0)]);
}

#[test]
fn a_meter_waits_beside_an_account_told_wholly_by_order() {
    let by_order = whole(10, vec![window(None, 1.0, 10)]);
    assert_eq!(uses(&merged(Some(&by_order), partial(20, vec![a(2.0, 20)]))), [(None, 1.0)]);
    assert_eq!(uses(&merged(Some(&by_order), whole(20, vec![a(2.0, 20)]))), [(Some("a"), 2.0)]);
    assert_eq!(uses(&merged(Some(&whole(10, vec![])), partial(20, vec![a(2.0, 20)]))), [(Some("a"), 2.0)]);
    let both = whole(10, vec![window(None, 1.0, 10), b(5.0, 10)]);
    assert_eq!(uses(&merged(Some(&both), partial(20, vec![a(2.0, 20)]))), [(None, 1.0), (Some("b"), 5.0), (Some("a"), 2.0)]);
}

#[test]
fn a_report_with_a_meter_that_names_no_window_states_nothing_whole() {
    let held = whole(10, vec![a(1.0, 10), b(5.0, 10)]);
    for unusable in [vec![window(Some(""), 9.0, 20)], vec![window(Some("x\0y"), 9.0, 20)], vec![b(8.0, 20), b(9.0, 20)]] {
        let mut windows = vec![a(2.0, 20)];
        windows.extend(unusable);
        let known = merged(Some(&held), whole(20, windows.clone()));
        assert_eq!((uses(&known), known.stated_at), (vec![(Some("a"), 2.0), (Some("b"), 5.0)], Some(10)));
        let first = merged(None, whole(20, windows));
        assert_eq!((uses(&first), first.stated_at), (vec![(Some("a"), 2.0)], None));
    }
}

#[test]
fn an_account_without_windows_and_one_with_them_replace_each_other_by_time() {
    let billed = |at| Known { account: Account::Unavailable { at }, stated_at: Some(at) };
    let held = whole(10, vec![a(1.0, 10)]);
    assert_eq!(merged(Some(&held), billed(20)), billed(20));
    assert_eq!(merged(Some(&held), billed(10)), held);
    assert_eq!(uses(&merged(Some(&billed(20)), whole(30, vec![a(3.0, 30)]))), [(Some("a"), 3.0)]);
}

#[test]
fn a_window_is_filed_by_its_meter_or_by_its_place_among_its_likes() {
    let mut scoped = window(None, 3.0, 10);
    scoped.scope = Some("m".into());
    let known = whole(10, vec![window(None, 1.0, 10), a(2.0, 10), scoped, window(None, 4.0, 10)]);
    let filed: Vec<_> = known.account.filed("codex").into_iter().map(|(limit, _)| (limit.scope, limit.filed)).collect();
    let place = Filed::Position;
    assert_eq!(filed, [
        (None, place(0)),
        (None, Filed::Meter("a".into())),
        (Some("m".into()), place(0)),
        (None, place(1)),
    ]);
}

#[test]
fn nothing_is_read_after_now() {
    let seen = |read_at, read_by, now| {
        let read = AccountWindow { read_by, ..window(None, 1.0, read_at) }.read(now);
        (read.at, read.flight_ms)
    };
    assert_eq!(seen(10, Some(15), 100), (10, Some(5)));
    assert_eq!(seen(10, None, 100), (10, None));
    assert_eq!(seen(20, Some(15), 100), (15, Some(0)), "admitted by its receipt, read before it");
    assert_eq!(seen(200, Some(250), 100), (100, Some(0)));
    assert_eq!(seen(90, Some(250), 100), (90, Some(10)));
}

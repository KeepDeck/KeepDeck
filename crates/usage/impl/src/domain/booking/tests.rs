use super::*;
use crate::domain::model::{CallTokens, Tally};
use crate::domain::pricing::{Price, PriceRow, Rates, Tier};
use std::collections::BTreeMap;

const NOW: f64 = 1_000.0 * 86_400_000.0;
/// When the deck first saw the session, and began to keep totals.
const SEEN: f64 = NOW - 3_600_000.0;
const MINUTE: f64 = 60_000.0;

fn place() -> Place {
    Place {
        workspace_id: "ws".into(),
        workspace_name: "Workspace".into(),
        workspace_cwd: "/w".into(),
        pane_id: "pane-1".into(),
        pane_name: "claude".into(),
        worktree: None,
        team: None,
    }
}

fn tokens(input: f64, output: f64) -> CallTokens {
    CallTokens { input, output, ..CallTokens::default() }
}

fn call(id: &str, at: f64, tokens: CallTokens) -> UsageCall {
    UsageCall { id: id.into(), at, provider: "anthropic".into(), model: "opus".into(), mode: None, tokens, tally: None }
}

fn total(at: f64, began: f64, tokens: CallTokens) -> UsageCall {
    UsageCall { tally: Some(Tally { began }), ..call("count", at, tokens) }
}

fn batch(calls: Vec<UsageCall>) -> Batch {
    Batch { agent: "claude".into(), session: "s".into(), place: place(), captured_at: NOW, calls }
}

fn nothing_known() -> Facts {
    Facts::default()
}

const SINCE: Since = Since { first_seen: SEEN, totals: SEEN - MINUTE };

fn call_key(id: &str) -> Key {
    Key::of_call("claude", id)
}

fn count_key() -> Key {
    Key::of_total("claude", "s", "count")
}

/// The session's call `id`, remembered.
fn knows_call(mut facts: Facts, id: &str, at: f64, counts: Kept<TokenCounts>) -> Facts {
    let known = match counts.clone() {
        Kept::Whole(tokens) => Kept::Whole(KnownCall { ours: true, at, model: Some("anthropic/opus".into()), tokens }),
        Kept::Unreadable => Kept::Unreadable,
    };
    facts.calls.insert(call_key(id), known);
    facts.session_calls.push(SessionCall { key: call_key(id), at, model: "anthropic/opus".into(), tokens: counts });
    facts
}

/// The last total remembered of the count.
fn knows_total(mut facts: Facts, last: Kept<KnownTotal>) -> Facts {
    facts.totals.insert(count_key(), TotalFacts { last: Some(last), inherited: false });
    facts
}

fn at_total(at: f64, input: f64, output: f64) -> Kept<KnownTotal> {
    Kept::Whole(KnownTotal { at, own_at: at, base_at: None, tokens: writes_as_one(&tokens(input, output).counts()) })
}

fn decided(calls: Vec<UsageCall>, facts: &Facts) -> Changes {
    decided_since(SINCE, calls, facts)
}

fn decided_since(since: Since, calls: Vec<UsageCall>, facts: &Facts) -> Changes {
    decide(&batch(calls), since, facts, &Journal::default())
}

/// Input, output and calls of each entry.
fn figures(changes: &Changes) -> Vec<(f64, f64, u32)> {
    changes.entries.iter().map(|entry| (entry.tokens.input.unwrap_or(0.0), entry.tokens.output.unwrap_or(0.0), entry.calls)).collect()
}

#[test]
fn a_new_call_is_booked_whole_and_remembered() {
    let changes = decided(vec![call("a", NOW, tokens(100.0, 20.0))], &nothing_known());
    assert_eq!(figures(&changes), [(100.0, 20.0, 1)]);
    assert_eq!(changes.entries[0].tokens.total, Some(120.0));
    assert_eq!(changes.calls.len(), 1);
    assert_eq!((changes.calls[0].key, changes.calls[0].tokens.output), (call_key("a"), Some(20.0)));
}

#[test]
fn a_call_up_to_the_first_sight_of_its_session_is_refused() {
    let calls = |at| vec![call("a", at, tokens(100.0, 20.0))];
    assert_eq!(decided(calls(SEEN), &nothing_known()), Changes::default());
    assert_eq!(figures(&decided(calls(SEEN + 1.0), &nothing_known())), [(100.0, 20.0, 1)]);
}

#[test]
fn a_call_past_the_horizon_is_refused() {
    let decided = |at| decided_since(Since { first_seen: 0.0, ..SINCE }, vec![call("a", at, tokens(100.0, 20.0))], &nothing_known());
    assert_eq!(decided(NOW - HORIZON_MS - 1.0), Changes::default());
    assert_eq!(figures(&decided(NOW - HORIZON_MS)), [(100.0, 20.0, 1)]);
}

#[test]
fn a_known_call_books_only_what_it_grew_by_in_each_class() {
    let facts = knows_call(nothing_known(), "a", NOW - MINUTE, Kept::Whole(tokens(100.0, 20.0).counts()));
    assert_eq!(decided(vec![call("a", NOW, tokens(100.0, 20.0))], &facts), Changes::default(), "a repeat");
    let changes = decided(vec![call("a", NOW, tokens(90.0, 65.0))], &facts);
    assert_eq!(figures(&changes), [(0.0, 45.0, 0)], "no class shrinks, and it is no second call");
    assert_eq!((changes.calls[0].tokens.input, changes.calls[0].tokens.output), (Some(100.0), Some(65.0)));
}

#[test]
fn a_call_named_twice_in_one_batch_is_booked_once() {
    let changes = decided(vec![call("a", NOW, tokens(100.0, 20.0)), call("a", NOW, tokens(100.0, 50.0))], &nothing_known());
    assert_eq!(figures(&changes), [(100.0, 20.0, 1), (0.0, 30.0, 0)]);
}

#[test]
fn a_call_that_cannot_be_read_back_counts_as_booked() {
    let facts = knows_call(nothing_known(), "a", NOW - MINUTE, Kept::Unreadable);
    assert_eq!(decided(vec![call("a", NOW, tokens(100.0, 90.0))], &facts), Changes::default());
}

#[test]
fn a_fresh_count_books_what_no_call_shows_whatever_the_order_in_the_batch() {
    let began = SEEN - MINUTE;
    let calls = vec![total(NOW, began, tokens(130.0, 24.0)), call("a", NOW, tokens(100.0, 20.0))];
    assert_eq!(figures(&decided(calls, &nothing_known())), [(100.0, 20.0, 1), (30.0, 4.0, 0)]);
}

#[test]
fn a_total_closes_the_calls_reported_before_it_that_are_dated_later() {
    let calls = vec![call("a", NOW, tokens(100.0, 20.0)), total(NOW - MINUTE, SEEN, tokens(130.0, 24.0))];
    let changes = decided(calls, &nothing_known());
    assert_eq!(figures(&changes), [(100.0, 20.0, 1), (30.0, 4.0, 0)]);
    assert_eq!(changes.totals[0].last.at, NOW, "and the next one is set against the calls after them");
}

#[test]
fn a_count_not_seen_from_its_start_only_sets_its_base() {
    let base_only = |totals_since: f64, facts: &Facts, began: f64| {
        let changes = decided_since(Since { totals: totals_since, ..SINCE }, vec![total(NOW, began, tokens(130.0, 24.0))], facts);
        assert_eq!(changes.entries, []);
        assert_eq!((changes.totals[0].last.at, changes.totals[0].last.tokens.input), (NOW, Some(130.0)));
    };
    base_only(0.0, &nothing_known(), SEEN - MINUTE - 1.0);
    let a_minute_before = vec![total(NOW, SEEN - MINUTE, tokens(130.0, 24.0))];
    assert_eq!(decided_since(Since { totals: 0.0, ..SINCE }, a_minute_before, &nothing_known()).entries.len(), 1, "that is its start");
    base_only(SEEN + 1.0, &nothing_known(), SEEN);
    let mut inherited = nothing_known();
    inherited.totals.insert(count_key(), TotalFacts { last: None, inherited: true });
    base_only(SINCE.totals, &inherited, SEEN);
}

#[test]
fn a_larger_total_books_its_growth_less_the_calls_since_the_last_one() {
    let facts = knows_call(nothing_known(), "before", NOW - 3.0 * MINUTE, Kept::Whole(tokens(70.0, 7.0).counts()));
    let facts = knows_call(facts, "after", NOW - MINUTE, Kept::Whole(tokens(40.0, 5.0).counts()));
    let facts = knows_total(facts, at_total(NOW - 2.0 * MINUTE, 100.0, 20.0));
    let changes = decided(vec![total(NOW, SEEN, tokens(150.0, 20.0))], &facts);
    assert_eq!(figures(&changes), [(10.0, 0.0, 0)], "50 more, 40 of them the call's");
}

#[test]
fn a_total_is_set_against_the_calls_of_its_own_session_and_model_only() {
    let mut facts = nothing_known();
    let elsewhere = KnownCall { ours: false, at: NOW - MINUTE, model: Some("anthropic/opus".into()), tokens: tokens(10.0, 1.0).counts() };
    facts.calls.insert(call_key("theirs"), Kept::Whole(elsewhere));
    let haiku = UsageCall { model: "haiku".into(), ..call("haiku", NOW, tokens(60.0, 6.0)) };
    let calls = vec![call("theirs", NOW, tokens(50.0, 5.0)), haiku, total(NOW, SEEN, tokens(130.0, 24.0))];
    let changes = decided(calls, &facts);
    assert_eq!(figures(&changes), [(40.0, 4.0, 0), (60.0, 6.0, 1), (130.0, 24.0, 0)]);
}

#[test]
fn a_calls_tier_is_its_whole_prompts_also_when_only_its_growth_is_booked() {
    let rates = Rates { input: 4.0, output: 20.0, cache_read: None, cache_write: None, cache_write_1h: None };
    let price = Price { rates: rates.clone(), tiers: vec![Tier { over: 500, rates }], modes: BTreeMap::new() };
    let row = PriceRow { model: "anthropic/opus".into(), from: 0.0, name: None, price };
    let journal = Journal::new(vec![row], vec!["anthropic".into()], BTreeMap::new());
    let facts = knows_call(nothing_known(), "a", NOW, Kept::Whole(tokens(501.0, 20.0).counts()));
    let changes = decide(&batch(vec![call("a", NOW, tokens(501.0, 30.0)), total(NOW, SEEN, tokens(901.0, 30.0))]), SINCE, &facts, &journal);
    let tiers: Vec<_> = changes.entries.iter().map(|entry| (entry.source, entry.tier)).collect();
    assert_eq!(tiers, [(Source::Call, 500), (Source::Total, 0)], "a total is no one prompt");
}

#[test]
fn a_total_that_did_not_grow_keeps_its_date() {
    let facts = knows_total(nothing_known(), at_total(NOW - 2.0 * MINUTE, 100.0, 20.0));
    assert_eq!(decided(vec![total(NOW, SEEN, tokens(100.0, 20.0))], &facts), Changes::default());
}

#[test]
fn a_base_from_before_totals_were_kept_moves_to_when_they_began_to_be() {
    let since = SEEN + MINUTE;
    let facts = knows_total(nothing_known(), at_total(SEEN, 100.0, 20.0));
    let decided = |calls| decided_since(Since { totals: since, ..SINCE }, calls, &facts);
    let same = decided(vec![total(NOW, SEEN, tokens(100.0, 20.0))]);
    assert_eq!((same.entries.len(), same.totals[0].last.at), (0, since));
    let larger = decided(vec![total(NOW, SEEN, tokens(150.0, 20.0))]);
    assert_eq!((larger.entries.len(), larger.totals[0].last.at), (0, NOW), "a growth from there books nothing");
}

#[test]
fn a_total_that_cannot_be_read_back_is_a_base_again() {
    let facts = knows_total(nothing_known(), Kept::Unreadable);
    let changes = decided(vec![total(NOW, SEEN, tokens(150.0, 20.0))], &facts);
    assert_eq!((changes.entries.len(), changes.totals[0].last.at), (0, NOW));
}

#[test]
fn a_total_set_against_a_call_that_cannot_be_read_books_nothing_and_goes_on() {
    let facts = knows_call(nothing_known(), "a", NOW - MINUTE, Kept::Unreadable);
    let facts = knows_total(facts, at_total(NOW - 2.0 * MINUTE, 100.0, 20.0));
    let changes = decided(vec![total(NOW, SEEN, tokens(150.0, 20.0))], &facts);
    assert_eq!((changes.entries.len(), changes.totals[0].last.tokens.input), (0, Some(150.0)));
}

#[test]
fn a_totals_writes_are_one_class_and_keep_the_hour_long_share_it_knows() {
    let writes = |five: f64, hour: f64| CallTokens { cache_write: five, cache_write_1h: hour, ..CallTokens::default() };
    let left = |of_total: CallTokens, of_call: CallTokens| {
        let changes = decided(vec![call("a", NOW, of_call), total(NOW, SEEN, of_total)], &nothing_known());
        changes.entries.get(1).map(|entry| (entry.tokens.cache_write, entry.tokens.cache_write_1h))
    };
    assert_eq!(left(writes(100.0, 0.0), writes(0.0, 100.0)), None, "the same writes, filed another way");
    assert_eq!(left(writes(10.0, 130.0), writes(0.0, 100.0)), Some((Some(10.0), Some(30.0))));
}

#[test]
fn a_batch_needs_each_call_once_and_each_counts_calls_from_its_start() {
    let calls = vec![call("a", NOW, tokens(1.0, 1.0)), call("a", NOW, tokens(1.0, 2.0)), total(NOW, SEEN, tokens(1.0, 1.0)), total(SEEN - 5.0, SEEN, tokens(1.0, 1.0))];
    let needs = Needs::of(&batch(calls));
    assert_eq!(needs.calls, [call_key("a")]);
    assert_eq!(needs.totals, [TotalNeed { key: count_key(), began: SEEN, model: "anthropic/opus".into(), from: SEEN - 5.0 }]);
}

#[test]
fn a_known_call_keeps_its_date_and_its_session() {
    let facts = knows_call(nothing_known(), "a", NOW - MINUTE, Kept::Whole(tokens(10.0, 1.0).counts()));
    let elsewhere = KnownCall { ours: false, at: NOW - 2.0 * MINUTE, model: Some("anthropic/opus".into()), tokens: tokens(10.0, 1.0).counts() };
    let mut facts = facts;
    facts.calls.insert(call_key("theirs"), Kept::Whole(elsewhere));
    let grown = ["a", "theirs", "new"].map(|id| call(id, NOW, tokens(20.0, 1.0))).to_vec();
    let kept: Vec<_> = decided(grown, &facts).calls.iter().map(|call| (call.ours, call.at)).collect();
    assert_eq!(kept, [(true, NOW - MINUTE), (false, NOW - 2.0 * MINUTE), (true, NOW)]);
}

#[test]
fn a_total_is_remembered_with_its_own_date_beside_the_calls_it_was_set_against() {
    let later = UsageCall { model: "haiku".into(), ..call("haiku", NOW, tokens(60.0, 6.0)) };
    let changes = decided(vec![later, total(NOW - MINUTE, SEEN, tokens(130.0, 24.0))], &nothing_known());
    let total = &changes.totals[0];
    let last = &total.last;
    assert_eq!((last.at, last.own_at, last.base_at), (NOW, NOW - MINUTE, Some(SEEN)), "seen from its start, its base is nothing, then");
    assert_eq!(total.model, "anthropic/opus");
}

#[test]
fn a_totals_own_date_never_goes_back() {
    let known = knows_total(nothing_known(), at_total(NOW, 100.0, 20.0));
    let changes = decided(vec![total(NOW - MINUTE, SEEN, tokens(150.0, 20.0))], &known);
    assert_eq!(changes.totals[0].last.own_at, NOW);
}

#[test]
fn a_base_is_dated_by_the_total_that_set_or_moved_it() {
    let dates = |changes: Changes| {
        let last = changes.totals[0].last.clone();
        (last.own_at, last.base_at)
    };
    let grown = |facts: &Facts| dates(decided(vec![total(NOW, SEEN, tokens(150.0, 20.0))], facts));
    let mut inherited = nothing_known();
    inherited.totals.insert(count_key(), TotalFacts { last: None, inherited: true });
    assert_eq!(grown(&inherited), (NOW, Some(NOW)), "set");
    assert_eq!(grown(&knows_total(nothing_known(), Kept::Unreadable)), (NOW, Some(NOW)), "set again");
    let before = NOW - 2.0 * MINUTE;
    let based = KnownTotal { at: before, own_at: before, base_at: Some(SEEN), tokens: tokens(100.0, 20.0).counts() };
    let unknown = knows_total(nothing_known(), at_total(before, 100.0, 20.0));
    assert_eq!(grown(&unknown), (NOW, None), "one whose date is not known stays so");
    let known = knows_total(nothing_known(), Kept::Whole(based.clone()));
    assert_eq!(grown(&known), (NOW, Some(SEEN)), "one that books leaves the base");
    let explained = knows_call(known.clone(), "a", NOW - MINUTE, Kept::Whole(tokens(50.0, 5.0).counts()));
    assert_eq!(grown(&explained), (NOW, Some(SEEN)), "so does one its calls explain");
    let unreadable = knows_call(known, "a", NOW - MINUTE, Kept::Unreadable);
    assert_eq!(grown(&unreadable), (NOW, Some(NOW)), "one set against what cannot be read moves it");
    let since = Since { totals: before + 1.0, ..SINCE };
    let old = knows_total(nothing_known(), Kept::Whole(based));
    let larger = decided_since(since, vec![total(NOW, SEEN, tokens(150.0, 20.0))], &old);
    assert_eq!(dates(larger), (NOW, Some(NOW)), "one that grew from before totals were kept moves it");
    let same = decided_since(since, vec![total(NOW, SEEN, tokens(100.0, 20.0))], &old);
    assert_eq!(dates(same), (before, Some(since.totals)), "one that did not grow keeps its own date");
}

#[test]
fn calls_are_the_named_sessions_and_else_the_one_the_pane_holds() {
    let id = |id: &str| Some(id.to_string());
    assert_eq!(owner(id("left"), id("held")), id("left"));
    assert_eq!(owner(None, id("held")), id("held"));
    assert_eq!(owner(None, None), None);
}

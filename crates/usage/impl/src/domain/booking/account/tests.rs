//! What a running total holds beside its calls is booked once, whatever
//! order they are read in. Hours are those of the store's first day; the deck
//! first saw the session at nine, and unless said otherwise its count began
//! then.

use super::*;
use crate::domain::booking::{Entry, Needs, Source};
use crate::domain::ledger::disk::{call, place, session, total, Disk, DAY, MADE, MINUTE};
use crate::domain::model::CallTokens;

const HOUR: f64 = 60.0 * MINUTE;
const NINE: f64 = MADE + 9.0 * HOUR;
/// A count that was running before the deck saw the session.
const RUNNING: f64 = MADE + HOUR;

fn at(hour: f64) -> f64 {
    MADE + hour * HOUR
}

fn spent(id: &str, hour: f64, output: f64) -> UsageCall {
    call(id, at(hour), output)
}

fn counted(hour: f64, output: f64) -> UsageCall {
    total(at(hour), NINE, output)
}

fn haiku(call: UsageCall) -> UsageCall {
    UsageCall { model: "haiku".into(), ..call }
}

fn with(call: UsageCall, tokens: CallTokens) -> UsageCall {
    UsageCall { tokens, ..call }
}

fn writes(five_minute: f64, hour_long: f64) -> CallTokens {
    CallTokens { cache_write: five_minute, cache_write_1h: hour_long, ..CallTokens::default() }
}

/// The session, in a store that can be read, damaged and set back.
struct Story(Disk);

impl Story {
    fn new() -> Story {
        Story::seen_at(9.0)
    }

    fn seen_at(hour: f64) -> Story {
        Story(Disk { seen: BTreeMap::from([(session("s"), at(hour))]), ..Disk::default() })
    }

    /// What a batch read that evening books, and from what.
    fn entries(&mut self, calls: Vec<UsageCall>) -> Vec<Entry> {
        self.0.book("s", at(23.0), calls)
    }

    /// The tokens a batch read that evening books.
    fn reads(&mut self, calls: Vec<UsageCall>) -> f64 {
        self.reads_at(at(23.0), calls)
    }

    fn reads_at(&mut self, now: f64, calls: Vec<UsageCall>) -> f64 {
        self.0.book("s", now, calls).iter().map(|entry| Amount::of(&entry.tokens).billed()).sum()
    }

    /// The amounts are to be worked out anew.
    fn anew(&mut self) {
        self.0.empty_amounts();
    }

    fn account(&mut self, began: f64) -> &mut Account {
        &mut self.0.accounts.values_mut().find(|(_, account)| account.began == began).expect("it has one").1
    }

    /// Level, unexplained and before the base; none while it waits.
    fn amounts(&mut self, began: f64) -> Option<[f64; 3]> {
        self.account(began).amounts.map(|amounts| [amounts.level, amounts.unexplained, amounts.before_base].map(|amount| amount.billed()))
    }

    fn damage_call(&mut self, id: &str) {
        self.0.calls.get_mut(&Key::of_call("claude", id)).unwrap().tokens = Kept::Unreadable;
    }

    /// As it is loaded then.
    fn damage_total(&mut self) {
        let account = self.account(NINE);
        account.last.as_mut().unwrap().tokens = Kept::Unreadable;
        account.amounts = account.checked();
        assert_eq!(account.amounts, None);
    }

    fn forget_call(&mut self, id: &str) {
        self.0.calls.remove(&Key::of_call("claude", id)).unwrap();
    }
}

#[test]
fn a_total_books_what_no_call_shows_whatever_the_order_in_the_batch() {
    let mut story = Story::new();
    let entries = story.entries(vec![counted(10.0, 130.0), spent("a", 9.5, 100.0)]);
    let booked: Vec<_> = entries.iter().map(|entry| (entry.source, entry.tokens.output, entry.calls)).collect();
    assert_eq!(booked, [(Source::Call, Some(100.0), 1), (Source::Total, Some(30.0), 0)]);
    assert_eq!(story.reads(vec![counted(11.0, 130.0)]), 0.0, "the same again");
}

#[test]
fn a_session_with_calls_and_no_total_starts_at_its_calls() {
    let mut story = Story::new();
    story.reads(vec![spent("a", 9.5, 50.0)]);
    assert_eq!(story.reads(vec![counted(10.0, 70.0)]), 20.0);
}

#[test]
fn a_count_not_seen_from_its_start_only_sets_its_base() {
    let minute = 1.0 / 60.0;
    for (began, seen_from_its_start) in [(9.0 - minute, true), (9.0 - 1.1 * minute, false)] {
        let booked = Story::new().reads(vec![total(at(10.0), at(began), 130.0)]);
        assert_eq!(booked > 0.0, seen_from_its_start, "began at {began}");
    }
    let mut early = Story::new();
    early.0.totals_since = NINE + 1.0;
    assert_eq!(early.reads(vec![counted(10.0, 130.0)]), 0.0, "it began before totals were kept");
    let mut inherited = Story::new();
    inherited.0.book("source", at(23.0), vec![counted(10.0, 130.0)]);
    assert_eq!(inherited.reads(vec![counted(10.0, 130.0)]), 0.0, "another session reported it");
    assert_eq!(inherited.reads(vec![counted(11.0, 140.0)]), 10.0, "what it grows by is this one's");
}

#[test]
fn a_total_behind_newer_calls_books_its_hidden_spend() {
    let mut story = Story::new();
    story.reads(vec![spent("held", 10.0, 60.0), spent("newer", 12.0, 30.0)]);
    assert_eq!(story.reads(vec![counted(11.0, 100.0)]), 40.0);
}

/// B's calls are read before A's total: read after it they come late, and
/// raise the level once more.
#[test]
fn two_processes_on_one_count() {
    let mut story = Story::new();
    let mut booked = story.reads(vec![spent("a", 9.5, 100.0), counted(10.0, 100.0)]);
    booked += story.reads(vec![spent("theirs", 10.5, 30.0)]);
    booked += story.reads(vec![spent("ours", 10.9, 20.0), counted(11.0, 120.0)]);
    assert_eq!((booked, story.reads(vec![counted(11.2, 130.0)])), (150.0, 0.0));
}

#[test]
fn a_total_dated_before_the_last_one_takes_off_no_call_it_held() {
    let mut story = Story::seen_at(6.0);
    let counted = |hour: f64, output: f64| total(at(hour), at(6.0), output);
    story.reads(vec![spent("a", 8.0, 20.0), counted(10.0, 100.0)]);
    assert_eq!(story.reads(vec![counted(7.0, 110.0)]), 10.0);
}

#[test]
fn a_late_call_a_total_held_is_not_booked_again() {
    let mut story = Story::new();
    assert_eq!(story.reads(vec![spent("a", 9.8, 60.0), counted(10.0, 100.0)]), 100.0);
    assert_eq!(story.amounts(NINE), Some([100.0, 40.0, 0.0]));
    let late = story.entries(vec![spent("late", 9.1, 50.0)]);
    assert_eq!((late.len(), late[0].tokens.output, late[0].calls), (1, Some(10.0), 1), "40 of it a total had booked");
    assert_eq!(story.amounts(NINE), Some([110.0, 0.0, 0.0]));
}

/// The total rose in nothing that is billed, so nobody booked its reasoning.
#[test]
fn a_late_call_keeps_its_reasoning_where_a_total_booked_none() {
    let mut story = Story::new();
    story.reads(vec![spent("a", 9.5, 50.0)]);
    let reasoned = |output: f64, reasoning: f64| CallTokens { output, reasoning, ..CallTokens::default() };
    assert_eq!(story.entries(vec![with(counted(10.0, 50.0), reasoned(50.0, 8.0))]), []);
    let late = story.entries(vec![with(spent("late", 9.6, 5.0), reasoned(5.0, 3.0))]);
    assert_eq!((late.len(), late[0].tokens.output, late[0].tokens.reasoning), (1, Some(5.0), Some(3.0)));
}

#[test]
fn a_late_call_wholly_held_makes_no_entry_and_is_remembered() {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    assert_eq!(story.entries(vec![spent("late", 9.1, 50.0)]), []);
    assert_eq!(story.entries(vec![spent("late", 9.1, 50.0)]), []);
    assert_eq!((story.0.calls.len(), story.amounts(NINE)), (1, Some([100.0, 50.0, 0.0])));
}

#[test]
fn a_call_of_no_tokens_is_counted() {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    let none = story.entries(vec![spent("none", 9.1, 0.0)]);
    assert_eq!(none.iter().map(|entry| entry.calls).collect::<Vec<_>>(), [1]);
}

const TEN: f64 = MADE + 10.0 * HOUR;

/// Two counts, 60 and 40 booked from their totals.
fn two_counts() -> Story {
    let mut story = Story::new();
    assert_eq!(story.reads(vec![counted(9.5, 60.0)]), 60.0);
    assert_eq!(story.reads(vec![total(at(11.0), TEN, 40.0)]), 40.0, "each has its own account");
    story
}

#[test]
fn a_late_call_uses_up_what_totals_booked_only_once() {
    let mut story = two_counts();
    assert_eq!(story.reads(vec![spent("first", 9.2, 50.0)]), 0.0);
    assert_eq!(story.reads(vec![spent("second", 10.5, 30.0)]), 0.0);
    assert_eq!((story.amounts(NINE).unwrap()[1], story.amounts(TEN).unwrap()[1]), (0.0, 20.0));
}

#[test]
fn a_second_account_does_not_get_the_pot_again() {
    let mut story = two_counts();
    story.anew();
    assert_eq!(story.reads(vec![spent("late", 10.5, 110.0)]), 10.0);
}

#[test]
fn a_call_that_grows_after_its_total_counts_once() {
    let mut story = Story::new();
    story.reads(vec![spent("a", 9.5, 50.0), counted(10.0, 70.0)]);
    assert_eq!(story.reads(vec![spent("a", 10.2, 65.0)]), 0.0);
    assert_eq!(story.amounts(NINE), Some([70.0, 5.0, 0.0]));
}

#[test]
fn a_call_of_another_session_that_grows_here_is_not_booked_again_by_the_total() {
    let mut story = Story::new();
    story.0.seen.insert(session("t"), NINE);
    story.0.book("t", at(23.0), vec![spent("a", 9.5, 10.0)]);
    assert_eq!(story.reads(vec![spent("a", 9.6, 50.0), counted(10.0, 40.0)]), 40.0);
}

#[test]
fn a_late_call_from_before_the_base_is_booked_and_the_level_stays() {
    let mut story = Story::new();
    assert_eq!(story.reads(vec![total(at(10.0), RUNNING, 100.0)]), 0.0);
    assert_eq!(story.amounts(RUNNING), Some([100.0, 0.0, 100.0]));
    assert_eq!(story.reads(vec![spent("late", 9.5, 30.0)]), 30.0);
    assert_eq!(story.amounts(RUNNING), Some([100.0, 0.0, 70.0]));
}

#[test]
fn the_same_where_the_base_date_is_not_known() {
    let mut story = Story::new();
    story.reads(vec![total(at(10.0), RUNNING, 100.0)]);
    story.account(RUNNING).base_at = None;
    story.anew();
    assert_eq!(story.reads(vec![spent("late", 9.5, 30.0)]), 30.0);
    assert_eq!((story.amounts(RUNNING), story.account(RUNNING).base_at), (Some([100.0, 0.0, 70.0]), None));
}

#[test]
fn a_call_between_the_total_and_a_later_base_date_raises_the_level() {
    let mut story = Story::new();
    let running = |hour: f64| total(at(hour), RUNNING, 100.0);
    story.reads(vec![spent("a", 11.5, 5.0), running(11.0)]);
    story.anew();
    // The base was dated by a repeat; this is the total itself.
    story.reads(vec![running(10.0)]);
    let account = story.account(RUNNING);
    assert_eq!((account.own_at, account.base_at), (at(10.0), Some(at(11.0))));
    assert_eq!(story.reads(vec![spent("between", 10.5, 20.0)]), 20.0);
    assert_eq!(story.amounts(RUNNING), Some([125.0, 0.0, 100.0]));
}

#[test]
fn an_unknown_base_date_stays_unknown() {
    let mut story = Story::new();
    let running = |hour: f64, output: f64| total(at(hour), RUNNING, output);
    story.reads(vec![spent("a", 9.6, 40.0), running(10.0, 100.0)]);
    story.account(RUNNING).base_at = None;
    assert_eq!(story.amounts(RUNNING), Some([100.0, 0.0, 60.0]));
    assert_eq!(story.reads(vec![running(9.0, 120.0)]), 0.0);
    assert_eq!((story.amounts(RUNNING), story.account(RUNNING).base_at), (Some([120.0, 0.0, 80.0]), None));
    assert_eq!(story.reads(vec![spent("late", 9.5, 30.0)]), 30.0);
    assert_eq!(story.amounts(RUNNING), Some([120.0, 0.0, 50.0]));
    assert_eq!(story.reads(vec![running(11.0, 150.0)]), 30.0);
}

#[test]
fn hour_long_writes_count_once() {
    let mut story = Story::new();
    story.reads(vec![with(spent("a", 9.5, 0.0), writes(10.0, 50.0))]);
    assert_eq!(story.reads(vec![with(counted(10.0, 0.0), writes(10.0, 50.0))]), 0.0);
    assert_eq!(story.reads(vec![with(counted(11.0, 0.0), writes(60.0, 0.0))]), 0.0, "of one that cannot tell them apart");
}

#[test]
fn a_total_that_learns_how_its_writes_split_books_later_ones_as_they_are() {
    let mut story = Story::new();
    assert_eq!(story.reads(vec![with(counted(10.0, 0.0), writes(100.0, 0.0))]), 100.0);
    let dates = |story: &mut Story| (story.account(NINE).own_at, story.account(NINE).last.as_ref().unwrap().at);
    let before = dates(&mut story);
    assert_eq!(story.reads(vec![with(counted(11.0, 0.0), writes(40.0, 60.0))]), 0.0);
    assert_eq!(dates(&mut story), before, "that is nothing new to date it by");
    let entries = story.entries(vec![with(counted(12.0, 0.0), writes(50.0, 60.0))]);
    assert_eq!((entries[0].tokens.cache_write, entries[0].tokens.cache_write_1h), (Some(10.0), None));
}

#[test]
fn a_late_call_splits_its_writes_so_that_neither_kind_is_booked_below_nothing() {
    let mut story = Story::new();
    story.reads(vec![with(counted(10.0, 0.0), writes(60.0, 40.0))]);
    let entries = story.entries(vec![with(spent("late", 9.5, 0.0), writes(10.0, 100.0))]);
    assert_eq!((entries[0].tokens.cache_write, entries[0].tokens.cache_write_1h), (None, Some(10.0)));
}

#[test]
fn a_waiting_account_takes_no_part_in_a_call() {
    let mut story = moved("anthropic/opus");
    assert_eq!(story.reads(vec![spent("other", 9.4, 20.0)]), 20.0);
    assert_eq!(story.amounts(NINE), None);
}

/// Killed, a process leaves calls in no total: the level stays above it.
#[test]
fn what_a_killed_process_left_in_no_total_does_not_hold_back_amounts_worked_out_anew() {
    let mut story = Story::new();
    assert_eq!(story.reads(vec![spent("a", 9.5, 60.0), spent("lost", 9.75, 80.0), counted(10.0, 100.0)]), 140.0);
    story.anew();
    assert_eq!(story.reads(vec![counted(11.0, 110.0)]), 10.0);
}

#[test]
fn an_old_total_read_again_after_lost_calls_books_nothing() {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    story.reads(vec![spent("lost", 10.5, 80.0)]);
    assert_eq!(story.reads(vec![counted(11.0, 110.0)]), 0.0);
    let before = story.account(NINE).clone();
    assert_eq!(story.reads(vec![counted(10.0, 100.0), counted(11.0, 110.0)]), 0.0);
    assert_eq!(*story.account(NINE), before);
}

/// The total of 100 at ten, its date moved by a call of 5 that its batch
/// read first, behind one of 10 it does not hold either. The amounts are to
/// be worked out anew.
fn moved(by: &str) -> Story {
    let mut story = Story::new();
    story.reads(vec![spent("a", 10.2, 10.0)]);
    let mover = spent("mover", 10.5, 5.0);
    let mover = if by == "anthropic/haiku" { haiku(mover) } else { mover };
    assert_eq!(story.reads(vec![mover, counted(10.0, 100.0)]), 105.0);
    assert_eq!(story.account(NINE).last.as_ref().unwrap().at, at(10.5));
    story.anew();
    story
}

#[test]
fn a_moved_date_waits_for_the_total_itself() {
    for (by, level) in [("anthropic/opus", 115.0), ("anthropic/haiku", 110.0)] {
        let mut story = moved(by);
        assert_eq!(story.reads(vec![counted(10.0, 100.0)]), 0.0);
        assert_eq!(story.amounts(NINE), Some([level, 100.0, 0.0]), "{by}");
        assert_eq!(story.reads(vec![counted(11.0, 130.0)]), 130.0 - level, "{by}");
    }
}

#[test]
fn a_higher_total_ends_the_waiting_and_books_nothing() {
    let mut story = moved("anthropic/opus");
    assert_eq!(story.reads(vec![counted(11.0, 130.0)]), 0.0);
    assert_eq!(story.reads(vec![counted(12.0, 137.0)]), 7.0);
}

/// Dated later, the same figure still holds none of the calls in between.
#[test]
fn the_same_total_at_a_later_date_does_not_end_the_waiting() {
    let mut story = moved("anthropic/opus");
    assert_eq!(story.reads(vec![counted(11.0, 100.0)]), 0.0);
    assert_eq!((story.amounts(NINE), story.account(NINE).last.as_ref().unwrap().at), (None, at(10.5)));
    assert_eq!(story.reads(vec![counted(12.0, 130.0)]), 0.0, "30 would hold the calls of 15 again");
}

/// Seen from its start: 100 booked from a total before the one that ends
/// the waiting.
#[test]
fn a_base_date_outlives_a_waiting_a_higher_total_ends() {
    let mut story = Story::new();
    assert_eq!(story.reads(vec![spent("mover", 10.1, 10.0), counted(10.0, 100.0)]), 110.0);
    story.anew();
    assert_eq!(story.reads(vec![counted(11.0, 120.0)]), 0.0);
    assert_eq!(story.amounts(NINE), Some([120.0, 100.0, 10.0]));
    assert_eq!(story.reads(vec![spent("late", 9.5, 40.0)]), 0.0, "the first total held it");
}

/// Totals of 100, 200 and 300, no call read.
fn three_totals() -> [UsageCall; 3] {
    [counted(10.0, 100.0), counted(11.0, 200.0), counted(12.0, 300.0)]
}

#[test]
fn a_file_with_three_old_totals_read_whole_counts_nothing_twice() {
    let mut story = Story::new();
    let [first, second, third] = three_totals();
    assert_eq!(story.reads(vec![first, second, spent("mover", 12.5, 5.0), third]), 305.0);
    story.anew();
    assert_eq!(story.reads(three_totals().to_vec()), 0.0);
    assert_eq!(story.reads(vec![counted(13.0, 350.0)]), 45.0);
}

#[test]
fn a_file_read_again_beside_a_total_that_cannot_be_read_counts_nothing_twice() {
    let mut story = Story::new();
    story.reads(three_totals().to_vec());
    story.damage_total();
    assert_eq!(story.reads(three_totals().to_vec()), 0.0);
    assert_eq!((story.amounts(NINE), story.account(NINE).base_at), (Some([300.0, 300.0, 0.0]), Some(NINE)));
    assert_eq!(story.reads(vec![spent("late", 9.5, 40.0)]), 0.0, "the first of them held it");
    assert_eq!(story.reads(vec![counted(13.0, 350.0)]), 50.0);
}

#[test]
fn the_same_where_its_date_had_been_moved() {
    let mut story = Story::new();
    let [first, second, third] = three_totals();
    story.reads(vec![first, second, spent("mover", 12.5, 5.0), third]);
    story.damage_total();
    assert_eq!(story.reads(three_totals().to_vec()), 0.0);
    assert_eq!(story.amounts(NINE), None, "none of them is dated late enough");
    assert_eq!(story.reads(vec![counted(13.0, 350.0)]), 0.0);
    assert_eq!(story.reads(vec![counted(14.0, 360.0)]), 10.0);
}

#[test]
fn a_later_call_that_cannot_be_read_is_made_good_by_the_next_total_that_holds_it() {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    story.reads(vec![spent("a", 11.0, 50.0)]);
    story.damage_call("a");
    assert_eq!(story.reads(vec![counted(10.5, 130.0)]), 0.0);
    assert_eq!(story.reads(vec![counted(12.0, 200.0)]), 50.0);
}

#[test]
fn amounts_that_a_damaged_call_is_needed_for_are_not_worked_out() {
    let mut story = Story::new();
    story.reads(vec![spent("a", 9.5, 20.0), counted(10.0, 100.0)]);
    story.damage_call("a");
    story.anew();
    for (hour, output) in [(11.0, 130.0), (12.0, 140.0)] {
        assert_eq!(story.reads(vec![counted(hour, output)]), 0.0);
        let last = story.account(NINE).last.clone().unwrap();
        assert!(last.at == at(hour) && matches!(last.tokens, Kept::Whole(tokens) if tokens.output == Some(output)));
        assert_eq!(story.amounts(NINE), None);
    }
}

#[test]
fn neither_are_those_a_damaged_bucket_is_needed_for() {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    story.anew();
    let (at_ten, bucket) = story.0.buckets.pop_first().unwrap();
    story.0.unreadable.insert(at_ten, bucket.count);
    assert_eq!((story.reads(vec![counted(11.0, 130.0)]), story.amounts(NINE)), (0.0, None));
}

const NOW: f64 = MADE + 95.0 * DAY;

/// The total of 100 at ten and a call of 50 after it, 95 days ago; the call
/// is forgotten, and so is all that is reckoned beside the total.
fn long_ago() -> Story {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    story.reads(vec![spent("a", 11.0, 50.0)]);
    story.forget_call("a");
    story.anew();
    story
}

/// 160 by now: the 100, the 50 and 10 no call shows.
fn by_now(output: f64) -> UsageCall {
    total(NOW - HOUR, NINE, output)
}

#[test]
fn a_total_over_90_days_old_is_no_level() {
    assert_eq!(long_ago().reads_at(NOW, vec![by_now(160.0)]), 0.0);
    let mut read_again = long_ago();
    assert_eq!(read_again.reads_at(NOW, vec![counted(10.0, 100.0)]), 0.0);
    assert_eq!(read_again.amounts(NINE), None);
    assert_eq!(read_again.reads_at(NOW, vec![by_now(160.0)]), 0.0);
    assert_eq!(read_again.reads_at(NOW, vec![total(NOW, NINE, 165.0)]), 5.0);
}

#[test]
fn the_same_when_the_total_is_gone_and_the_file_is_read_whole() {
    let mut story = long_ago();
    story.0.accounts.clear();
    assert_eq!(story.reads_at(NOW, vec![counted(10.0, 100.0), by_now(160.0)]), 0.0);
}

#[test]
fn a_total_over_90_days_old_is_not_confirmed_by_the_same_figure_of_today() {
    let mut story = long_ago();
    assert_eq!(story.reads_at(NOW, vec![total(NOW - 2.0 * HOUR, NINE, 100.0)]), 0.0);
    assert_eq!(story.reads_at(NOW, vec![by_now(160.0)]), 0.0, "50 of the 60 were booked");
}

#[test]
fn a_moved_total_over_90_days_old_does_not_end_the_waiting() {
    let mut story = moved("anthropic/opus");
    story.forget_call("a");
    assert_eq!(story.reads_at(NOW, vec![counted(10.0, 100.0)]), 0.0);
    assert_eq!(story.amounts(NINE), None);
    assert_eq!(story.reads_at(NOW, vec![by_now(160.0)]), 0.0);
}

#[test]
fn a_total_of_89_days_is_a_level() {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    story.reads(vec![spent("a", 11.0, 50.0)]);
    story.anew();
    let now = MADE + 89.0 * DAY;
    assert_eq!(story.reads_at(now, vec![total(now, NINE, 160.0)]), 10.0);
}

/// Deleting the total for its age takes nothing from the account.
#[test]
fn an_account_outlives_its_total() {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    story.reads(vec![spent("a", 11.0, 50.0)]);
    story.forget_call("a");
    let account = story.account(NINE);
    account.last = None;
    assert_eq!(account.checked(), account.amounts);
    assert_eq!(story.reads_at(NOW, vec![counted(10.0, 100.0)]), 0.0, "read again");
    assert_eq!(story.reads_at(NOW, vec![by_now(160.0)]), 10.0);
}

#[test]
fn a_total_the_old_build_raised_without_booking() {
    let mut story = Story::new();
    let running = |hour: f64, output: f64| total(at(hour), RUNNING, output);
    story.reads(vec![running(10.0, 100.0)]);
    let account = story.account(RUNNING);
    account.last = Some(KnownTotal { at: at(11.0), tokens: Kept::Whole(writes_as_one(&running(11.0, 500.0).tokens.counts())) });
    account.amounts = account.checked();
    assert_eq!(account.amounts, None);
    assert_eq!(story.reads(vec![running(12.0, 510.0)]), 10.0);
}

#[test]
fn what_only_follows_is_taken_over_from_a_total_the_old_build_raised_in_it() {
    let mut story = Story::new();
    story.reads(vec![with(counted(10.0, 0.0), writes(100.0, 0.0))]);
    let account = story.account(NINE);
    let split = with(counted(11.0, 0.0), CallTokens { reasoning: 7.0, ..writes(40.0, 60.0) });
    account.last = Some(KnownTotal { at: at(11.0), tokens: Kept::Whole(writes_as_one(&split.tokens.counts())) });
    let level = account.checked().expect("they still hold").level;
    assert_eq!((level.writes, level.hour_long, level.reasoning), (100.0, 60.0, 7.0));
}

/// 80 were lost with a killed process: total and calls are 30 apart, and
/// the 100 that were booked from totals still explain.
#[test]
fn late_calls_after_lost_ones_and_a_new_start() {
    let mut story = Story::new();
    story.reads(vec![counted(10.0, 100.0)]);
    story.reads(vec![spent("lost", 10.5, 80.0)]);
    story.reads(vec![counted(11.0, 110.0)]);
    story.anew();
    assert_eq!(story.reads(vec![spent("late", 9.5, 60.0)]), 0.0);
}

#[test]
fn a_quarter_hour_on_the_90_day_line_still_explains() {
    let mut story = Story::new();
    let minute = 1.0 / 60.0;
    story.reads(vec![spent("gone", 10.0 + minute, 10.0), counted(10.0 + 3.0 * minute, 100.0)]);
    story.reads(vec![counted(12.0, 130.0)]);
    story.forget_call("gone");
    story.anew();
    let now = at(10.0 + 5.0 * minute) + HORIZON_MS;
    assert_eq!(story.reads_at(now, vec![spent("late", 10.0 + 6.0 * minute, 40.0)]), 0.0);
}

/// A session whose call of 50 was booked before calls were filed by model,
/// and then a total of 100 whose base is not known.
fn from_before_totals_were_kept() -> Story {
    let mut story = Story::seen_at(8.0);
    story.reads(vec![spent("old", 9.0, 50.0)]);
    story.0.calls.values_mut().for_each(|call| call.model = None);
    story.0.totals_since = at(10.0);
    story.reads(vec![total(at(11.0), at(8.5), 100.0)]);
    story.account(at(8.5)).base_at = None;
    story.anew();
    story
}

#[test]
fn calls_from_before_totals_were_kept_are_not_booked_from_totals() {
    assert_eq!(from_before_totals_were_kept().reads(vec![spent("late", 10.5, 30.0)]), 30.0);
}

#[test]
fn calls_without_a_model_stop_nothing() {
    let mut story = from_before_totals_were_kept();
    story.reads(vec![spent("next", 12.0, 1.0)]);
    assert_eq!(story.amounts(at(8.5)), Some([101.0, 0.0, 50.0]), "before the base there is less by them");
}

/// What is asked of the store for `calls`: how far back, whether the date
/// is looked up, and whether that can make the rest needless.
fn asks(story: &Story, now: f64, calls: Vec<UsageCall>) -> Vec<(f64, Option<f64>, bool)> {
    let contents = story.0.contents();
    let batch = Batch { agent: "claude".into(), session: "s".into(), place: place(), captured_at: now, calls };
    let needs = Needs::of(&batch, &contents.held(&session("s")).unwrap());
    needs.counts.iter().map(|need| (need.from, need.dated, need.only_undated)).collect()
}

#[test]
fn a_sessions_calls_are_asked_for_only_when_amounts_are_due() {
    let mut story = Story::new();
    story.reads(vec![spent("a", 9.5, 50.0), counted(10.0, 100.0)]);
    let next = || spent("next", 11.0, 1.0);
    assert_eq!(asks(&story, at(23.0), vec![next()]), [], "a call needs none");
    assert_eq!(asks(&story, at(23.0), vec![counted(11.0, 120.0)]), [(at(10.0), None, false)], "a total those since the last");
    assert_eq!(asks(&story, at(23.0), vec![haiku(next())]), [], "another model's accounts are not asked about");
    story.anew();
    assert_eq!(asks(&story, at(23.0), vec![next()]), [(MADE, Some(at(10.0)), true)], "all, unless it is found to wait");
    assert_eq!(asks(&story, at(23.0), vec![counted(11.0, 120.0)]), [(MADE, Some(at(10.0)), false)]);
    assert_eq!(asks(&story, NOW, vec![total(NOW, RUNNING, 1.0)]).len(), 1);
    assert_eq!(asks(&story, NOW, vec![call("next", NOW, 1.0)]), [], "of one too old nothing has to be read to know");
}

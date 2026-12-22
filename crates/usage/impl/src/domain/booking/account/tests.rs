//! What a running total holds beside its calls is booked once, whatever
//! order they are read in. Hours are those of the store's first day; the deck
//! first saw the session at nine, and unless said otherwise its count began
//! then.

use super::*;
use crate::domain::booking::{Entry, Needs, Source};
use crate::domain::ledger::disk::{call, place, session, total, Disk, DAY, MADE, MINUTE};
use crate::domain::model::{CallTokens, Tally, TokenCounts};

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
    counted_since(NINE, hour, output)
}

fn counted_since(began: f64, hour: f64, output: f64) -> UsageCall {
    total(at(hour), began, output)
}

/// It tells that calls up to then may be in it.
fn until(total: UsageCall, hour: f64) -> UsageCall {
    let tally = total.tally.map(|tally| Tally { until: Some(at(hour)), ..tally });
    UsageCall { tally, ..total }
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

fn billed(entries: Vec<Entry>) -> f64 {
    entries.iter().map(|entry| Amount::of(&entry.tokens).billed()).sum()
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

    /// Beside a session forked from it.
    fn forked(source_seen: f64, fork_seen: f64) -> Story {
        let seen = BTreeMap::from([(session("s"), source_seen), (session("fork"), fork_seen)]);
        Story(Disk { seen, ..Disk::default() })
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
        billed(self.0.book("s", now, calls))
    }

    /// The tokens a batch of the fork books.
    fn fork_reads(&mut self, calls: Vec<UsageCall>) -> f64 {
        billed(self.0.book("fork", at(23.0), calls))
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

/// The fork goes on with the count: its totals hold the source's spend too.
#[test]
fn a_source_books_its_hidden_spend_whether_it_or_its_fork_is_read_first() {
    for fork_first in [true, false] {
        let mut story = Story::forked(NINE, at(11.0));
        let source = vec![spent("a", 9.5, 100.0), counted(10.0, 130.0)];
        let fork = vec![spent("theirs", 11.5, 20.0), counted(12.0, 150.0)];
        let booked = if fork_first {
            let fork = story.fork_reads(fork);
            (story.reads(source), fork)
        } else {
            (story.reads(source), story.fork_reads(fork))
        };
        assert_eq!(booked, (130.0, 20.0), "the fork first: {fork_first}");
        assert_eq!(story.fork_reads(vec![counted(13.0, 160.0)]), 10.0, "the fork's own");
        assert_eq!(story.reads(vec![counted(10.5, 135.0)]), 5.0, "the source's own");
    }
}

/// Each model is asked about on its own, at its first total.
#[test]
fn a_model_new_to_the_source_after_its_fork_was_read_books_its_hidden_spend() {
    let mut story = Story::forked(NINE, at(11.0));
    story.reads(vec![spent("a", 9.5, 100.0), counted(10.0, 130.0)]);
    story.fork_reads(vec![counted(12.0, 150.0)]);
    let new = UsageCall { id: "total of haiku".into(), ..haiku(counted(13.0, 40.0)) };
    assert_eq!(story.reads(vec![haiku(spent("b", 12.5, 30.0)), new]), 40.0);
}

#[test]
fn a_count_two_sessions_report_is_booked_from_zero_by_one_of_them() {
    for (seen, fork_seen, fork_books) in [
        (NINE, NINE - HOUR, true),
        (NINE, NINE, true),
        (NINE + MINUTE, NINE, true),
        (NINE, NINE + MINUTE, true),
        (NINE, NINE + 1.1 * MINUTE, false),
    ] {
        let mut story = Story::forked(seen, fork_seen);
        let booked = (story.fork_reads(vec![counted(10.0, 130.0)]), story.reads(vec![counted(10.0, 130.0)]));
        let expected = if fork_books { (130.0, 0.0) } else { (0.0, 130.0) };
        assert_eq!(booked, expected, "seen at {seen}, the one read first at {fork_seen}");
    }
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

#[test]
fn what_a_killed_process_left_in_no_total_does_not_hold_back_amounts_worked_out_anew() {
    let mut story = Story::new();
    assert_eq!(story.reads(vec![spent("a", 9.5, 60.0), spent("lost", 9.75, 80.0), counted(10.0, 100.0)]), 140.0);
    story.anew();
    assert_eq!(story.reads(vec![counted(11.0, 110.0)]), 10.0);
}

/// Killed, a process leaves calls in no total: the level stays above it.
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

/// What these batches book, as they are and with the amounts worked out anew
/// before each.
fn booked(story: fn() -> Story, batches: Vec<Vec<UsageCall>>) -> f64 {
    let turn = |anew: bool| {
        let mut story = story();
        batches.iter().fold(0.0, |booked, batch| {
            if anew {
                story.anew();
            }
            booked + story.reads(batch.clone())
        })
    };
    let booked = turn(false);
    assert_eq!(turn(true), booked, "with amounts made anew");
    booked
}

/// A call of 100, one of 10 a little after the total at ten, and the total of
/// 130, which tells that it was written by 10.2.
fn doubtful() -> [UsageCall; 3] {
    [spent("a", 9.5, 100.0), spent("b", 10.1, 10.0), until(counted(10.0, 130.0), 10.2)]
}

#[test]
fn a_call_dated_after_the_total_that_has_room_for_it_counts_once() {
    let [a, b, total] = doubtful();
    let batches = [
        vec![vec![a.clone(), b.clone(), total.clone()]],
        vec![vec![a.clone(), b.clone()], vec![total.clone()]],
        vec![vec![a.clone(), total.clone()], vec![b.clone()]],
        vec![vec![total.clone()], vec![b.clone()], vec![a.clone()]],
    ];
    for batches in batches {
        assert_eq!(booked(Story::new, batches.clone()), 130.0, "{batches:?}");
        let next = [batches, vec![vec![counted(11.0, 137.0)]]].concat();
        assert_eq!(booked(Story::new, next), 137.0, "the next total books what is new");
    }
    let mut story = Story::new();
    assert_eq!(story.reads(vec![a, b, total]), 130.0);
    let account = story.account(NINE);
    assert_eq!((account.own_at, account.last.as_ref().unwrap().at, account.base_at), (at(10.1), at(10.1), Some(NINE)));
}

#[test]
fn one_the_total_has_no_room_for_is_booked_beside_it() {
    let [a, _, total] = doubtful();
    // Of the 5 written the total says nothing.
    let b = with(spent("b", 10.1, 0.0), CallTokens { output: 10.0, cache_write: 5.0, ..CallTokens::default() });
    assert_eq!(booked(Story::new, vec![vec![a.clone(), b.clone(), total.clone()]]), 145.0);
    assert_eq!(booked(Story::new, vec![vec![a, total], vec![b]]), 145.0);
}

#[test]
fn one_dated_after_the_total_was_written_is_not_in_it() {
    let [a, _, total] = doubtful();
    let b = spent("b", 10.3, 10.0);
    assert_eq!(booked(Story::new, vec![vec![a.clone(), b.clone(), total.clone()]]), 140.0);
    assert_eq!(booked(Story::new, vec![vec![a.clone(), total], vec![b.clone()]]), 140.0);
    let without_until = counted(10.0, 130.0);
    assert_eq!(booked(Story::new, vec![vec![a.clone(), b.clone(), without_until.clone()]]), 140.0);
    assert_eq!(booked(Story::new, vec![vec![a, without_until], vec![b]]), 140.0);
}

/// Each fits into the 30 there is room for, both do not.
#[test]
fn the_room_a_total_has_is_used_only_once() {
    let [a, _, total] = doubtful();
    let (one, other) = (spent("one", 10.1, 20.0), spent("other", 10.15, 20.0));
    assert_eq!(booked(Story::new, vec![vec![a.clone(), other.clone(), one.clone(), total.clone()]]), 150.0);
    assert_eq!(booked(Story::new, vec![vec![a, total], vec![one], vec![other]]), 150.0);
}

/// The total is the large one alone. The small one, tried first, would fit
/// too, and leave no room for it.
#[test]
fn of_several_doubtful_calls_the_largest_is_tried_first() {
    let of = |input: f64, output: f64| CallTokens { input, output, ..CallTokens::default() };
    let small = with(spent("small", 10.1, 0.0), of(0.0, 3.0));
    let large = with(spent("large", 10.15, 0.0), of(13.0, 13.0));
    let total = until(with(counted(10.0, 0.0), of(13.0, 13.0)), 10.2);
    let mut story = Story::new();
    let entries = story.entries(vec![small, large, total]);
    let sum = |class: fn(&TokenCounts) -> Option<f64>| entries.iter().filter_map(|entry| class(&entry.tokens)).sum::<f64>();
    assert_eq!((sum(|tokens| tokens.input), sum(|tokens| tokens.output)), (13.0, 16.0));
    assert_eq!(story.account(NINE).own_at, at(10.15), "dated by the one it holds");
}

/// The latest of those held dates the total, also if a larger one is older.
#[test]
fn a_total_is_dated_by_the_latest_call_it_holds() {
    let [a, _, total] = doubtful();
    let mut story = Story::new();
    story.reads(vec![a, spent("large", 10.1, 20.0), spent("small", 10.15, 5.0), total]);
    assert_eq!((story.account(NINE).own_at, story.amounts(NINE)), (at(10.15), Some([130.0, 5.0, 0.0])));
}

#[test]
fn a_doubtful_call_that_grows_is_not_judged_again() {
    let [a, _, total] = doubtful();
    for (first, grown, all) in [(10.0, 18.0, 130.0), (40.0, 45.0, 175.0)] {
        let b = |output: f64| spent("b", 10.1, output);
        assert_eq!(booked(Story::new, vec![vec![a.clone(), b(first), total.clone()], vec![b(grown)]]), all);
        assert_eq!(booked(Story::new, vec![vec![a.clone(), total.clone()], vec![b(first)], vec![b(grown)]]), all);
    }
}

/// What the total before it has unexplained is no room for its growth.
#[test]
fn one_that_did_not_fit_is_not_held_by_what_it_grows() {
    let mut story = Story::new();
    let mut booked = story.reads(vec![spent("a", 9.2, 100.0), counted(9.4, 200.0)]);
    booked += story.reads(vec![spent("b", 9.5, 70.0), spent("doubtful", 10.1, 40.0), until(counted(10.0, 300.0), 10.2)]);
    booked += story.reads(vec![spent("doubtful", 10.1, 45.0)]);
    assert_eq!(booked, 345.0);
    story.anew();
    assert_eq!(booked + story.reads(vec![counted(11.0, 350.0)]), 345.0);
}

/// Each holds a call of 10. That of the second is read first: what the first
/// has unexplained stays for its own.
#[test]
fn the_count_that_holds_a_doubtful_call_pays_for_it_first() {
    let second = |hour: f64, output: f64| total(at(hour), at(10.5), output);
    let mut story = Story::new();
    let mut booked = story.reads(vec![spent("a", 9.5, 100.0), until(counted(10.0, 110.0), 10.2)]);
    booked += story.reads(vec![spent("b", 10.8, 50.0), until(second(11.0, 60.0), 11.2)]);
    booked += story.reads(vec![spent("of the second", 11.1, 10.0)]);
    booked += story.reads(vec![spent("of the first", 10.1, 10.0)]);
    assert_eq!(booked, 170.0);
}

/// Its own date being that of a call it holds, it does not wait, and the
/// calls it is worked out from are asked for, also by a batch without a
/// total. The date of a newer call says nothing, also of a total that tells
/// until when.
#[test]
fn a_total_dated_by_a_call_it_holds_is_relied_on() {
    let [a, b, total] = doubtful();
    let mut story = Story::new();
    story.reads(vec![a.clone(), b, total.clone()]);
    story.reads(vec![spent("later", 10.4, 5.0)]);
    story.anew();
    assert_eq!(story.reads(vec![spent("next", 10.5, 1.0)]), 1.0);
    assert_eq!(story.amounts(NINE), Some([136.0, 20.0, 0.0]));
    assert_eq!(story.reads(vec![counted(11.0, 140.0)]), 4.0);
    let mut newer = Story::new();
    newer.reads(vec![a, spent("mover", 10.5, 5.0), total]);
    newer.anew();
    assert_eq!((newer.reads(vec![counted(11.0, 150.0)]), newer.reads(vec![counted(12.0, 157.0)])), (0.0, 7.0));
}

/// Nothing is booked of a base, so what it has room for is what was spent
/// before it; and it stays the base, dated by the last call it holds.
#[test]
fn a_base_holds_doubtful_calls_too() {
    let base = until(total(at(10.0), RUNNING, 1_000.0), 10.2);
    let (first, second) = (spent("first", 10.1, 10.0), spent("second", 10.15, 5.0));
    let next = total(at(11.0), RUNNING, 1_030.0);
    let batches = [
        vec![vec![base.clone()], vec![first.clone()], vec![second.clone()], vec![next.clone()]],
        vec![vec![first.clone(), base.clone()], vec![second.clone()], vec![next.clone()]],
        vec![vec![first, second, base], vec![next]],
    ];
    for batches in batches {
        assert_eq!(booked(Story::new, batches.clone()), 45.0, "{batches:?}");
    }
}

/// The deck saw the session at nine; the second total is from before.
#[test]
fn a_base_moved_by_a_higher_total_holds_them_as_well() {
    let running = |hour: f64, output: f64| total(at(hour), RUNNING, output);
    let mut story = Story::new();
    assert_eq!(story.reads(vec![running(8.0, 100.0)]), 0.0);
    assert_eq!(story.reads(vec![spent("first", 9.2, 10.0), until(running(8.5, 200.0), 9.5)]), 10.0);
    assert_eq!(story.reads(vec![spent("second", 9.3, 5.0)]), 5.0);
    assert_eq!(story.reads(vec![running(10.0, 230.0)]), 30.0);
}

/// LIMITS: a call no total holds may fit by chance, and nothing tells it from
/// one that is held.
#[test]
fn a_doubtful_call_outside_its_total_that_fits_is_booked_wrongly() {
    // Too little, until a total holds it: read later it has the room of all
    // totals so far, not of the last one alone.
    let first = || vec![spent("a", 9.2, 100.0), counted(9.4, 200.0)];
    let (b, outside, total) = (spent("b", 9.5, 95.0), spent("outside", 10.1, 45.0), until(counted(10.0, 300.0), 10.2));
    assert_eq!(booked(Story::new, vec![first(), vec![b.clone(), outside.clone(), total.clone()]]), 345.0);
    assert_eq!(booked(Story::new, vec![first(), vec![b.clone(), total.clone()], vec![outside.clone()]]), 300.0);
    assert_eq!(booked(Story::new, vec![first(), vec![b, total], vec![outside], vec![counted(11.0, 345.0)]]), 345.0);
    // Too much: nearly every call fits into what was spent before a base. The
    // next total holds 20 and 30 of calls, and 5 more.
    let running = |hour: f64, output: f64| counted_since(RUNNING, hour, output);
    let base = until(running(10.0, 1_000.0), 10.2);
    let next = vec![spent("e", 10.5, 30.0), running(11.0, 1_055.0)];
    assert_eq!(booked(Story::new, vec![vec![base], vec![spent("outside", 10.1, 20.0)], next]), 75.0);
    // Too much: dated by the later one it holds, a total whose amounts are
    // worked out anew seems to hold the earlier one as well.
    let [a, _, total] = doubtful();
    let mut story = Story::new();
    let mut all = story.reads(vec![a, spent("outside", 10.1, 40.0), spent("held", 10.15, 10.0), total]);
    assert_eq!(all, 170.0);
    story.anew();
    all += story.reads(vec![counted(11.0, 190.0)]);
    assert_eq!(all, 230.0);
}

#[test]
fn until_when_a_total_was_written_is_kept_with_it() {
    let mut story = Story::new();
    let mut told = |total: UsageCall| {
        story.reads(vec![total]);
        story.account(NINE).until
    };
    assert_eq!(told(until(counted(10.0, 100.0), 10.2)), Some(at(10.2)));
    assert_eq!(told(until(counted(10.0, 100.0), 10.9)), Some(at(10.2)), "the same figure again");
    assert_eq!(told(counted(11.0, 110.0)), None, "one that does not tell");
    assert_eq!(told(until(counted(12.0, 120.0), 11.5)), Some(at(12.0)), "not before its date");
    // A call that is needed cannot be read: the total is only remembered.
    story.reads(vec![spent("a", 9.5, 1.0)]);
    story.damage_call("a");
    story.anew();
    story.reads(vec![until(counted(13.0, 130.0), 13.2)]);
    assert_eq!((story.amounts(NINE), story.account(NINE).until), (None, Some(at(13.2))));
}

/// A total of `count` whose process started then, some seconds before the row
/// that says so; those of the count ran for so many hours by then.
fn of_process(count: UsageCall, started: f64, running: f64) -> UsageCall {
    let tally = count.tally.map(|tally| Tally { until: Some(count.at + 2_000.0), latest: Some(count.at + 2_000.0), running: Some(running * HOUR), started: Some(at(started) + 7_000.0), ..tally });
    UsageCall { tally, ..count }
}

/// The first process spends 130, of which a call shows 100. The second makes
/// a call of 30 and is killed. The third spends 30, of which a call shows 20.
fn killed() -> [UsageCall; 5] {
    [
        spent("a", 9.5, 100.0),
        of_process(counted(10.0, 130.0), 9.0, 1.0),
        spent("lost", 10.5, 30.0),
        spent("b", 11.5, 20.0),
        of_process(counted(12.0, 160.0), 11.0, 2.0),
    ]
}

/// The fourth process spends 7.
fn and_one_more() -> UsageCall {
    of_process(counted(14.0, 167.0), 13.0, 3.0)
}

#[test]
fn what_a_killed_process_spent_is_booked_beside_later_totals() {
    let [a, first, lost, b, second] = killed();
    let batches = [
        vec![vec![a.clone(), first.clone(), lost.clone(), b.clone(), second.clone()]],
        vec![vec![a.clone(), first.clone()], vec![lost.clone(), b.clone()], vec![second.clone()]],
        vec![vec![a.clone(), first.clone()], vec![b.clone(), second.clone()], vec![lost.clone()]],
        vec![vec![first.clone(), second.clone()], vec![lost.clone()], vec![b.clone()], vec![a.clone()]],
    ];
    for batches in batches {
        assert_eq!(booked(Story::new, batches.clone()), 190.0, "{batches:?}");
        let next = [batches, vec![vec![and_one_more()]]].concat();
        assert_eq!(booked(Story::new, next), 197.0, "the next total books what is new");
    }
    let mut story = Story::new();
    story.reads(vec![a, first, lost]);
    assert_eq!(story.amounts(NINE), Some([160.0, 30.0, 0.0]));
    story.reads(vec![b, second]);
    assert_eq!(story.amounts(NINE), Some([160.0, 40.0, 0.0]), "the level is the total");
}

#[test]
fn a_lost_call_that_grows_is_booked_whole() {
    let [a, first, _, b, second] = killed();
    let lost = |output: f64| spent("lost", 10.5, output);
    assert_eq!(booked(Story::new, vec![vec![a.clone(), first.clone(), lost(10.0)], vec![b.clone(), second.clone()], vec![lost(30.0)]]), 190.0);
    assert_eq!(booked(Story::new, vec![vec![a, first], vec![b, second], vec![lost(10.0)], vec![lost(30.0)], vec![and_one_more()]]), 197.0);
}

/// The process after the killed one spent nothing. Its total tells of the
/// lost call all the same, and the one behind it does not take it off again.
#[test]
fn a_total_that_did_not_rise_tells_of_lost_calls_once() {
    let [a, first, lost, ..] = killed();
    let same = of_process(counted(11.5, 130.0), 11.0, 1.5);
    let last = of_process(counted(13.0, 160.0), 12.5, 2.0);
    let mut story = Story::new();
    assert_eq!(story.reads(vec![a.clone(), first.clone(), lost.clone()]), 160.0);
    assert_eq!((story.reads(vec![same.clone()]), story.amounts(NINE)), (0.0, Some([130.0, 30.0, 0.0])));
    assert_eq!((story.reads(vec![last.clone()]), story.amounts(NINE)), (30.0, Some([160.0, 60.0, 0.0])));
    assert_eq!(booked(Story::new, vec![vec![a, first], vec![same, last], vec![lost]]), 190.0);
}

/// Without a sign of when its process started only what is surely lost is:
/// here all of it, for the total says how long that ran.
#[test]
fn a_total_that_does_not_tell_of_its_process_holds_what_is_dated_before_it() {
    let [a, first, lost, b, second] = killed();
    let told = |change: fn(Tally) -> Tally| {
        let second = UsageCall { tally: second.tally.map(change), ..second.clone() };
        booked(Story::new, vec![vec![a.clone(), first.clone(), lost.clone()], vec![b.clone(), second]])
    };
    assert_eq!(told(|tally| Tally { started: None, ..tally }), 190.0);
    assert_eq!(told(|tally| Tally { running: None, ..tally }), 180.0, "as much as the calls are");
}

/// Each model of a count has an account, and one row of the file tells of
/// their process: the calls of both are lost.
#[test]
fn a_killed_process_is_told_of_for_every_model() {
    let [a, first, lost, b, second] = killed();
    let its = |id: &str, call: UsageCall| UsageCall { id: id.into(), ..haiku(call) };
    let of_haiku = |total: UsageCall, output: f64| its("total of haiku", UsageCall { tokens: CallTokens { output, ..CallTokens::default() }, ..total });
    let lost_too = its("lost too", spent("", 10.6, 5.0));
    let begins = vec![a, first.clone(), of_haiku(first, 40.0), lost, lost_too];
    // Haiku spent 3 more that no call shows.
    let (opus, haiku) = (second.clone(), of_haiku(second, 43.0));
    for ends in [vec![vec![b.clone(), opus.clone(), haiku.clone()]], vec![vec![b.clone(), opus.clone()], vec![haiku.clone()]], vec![vec![haiku], vec![b, opus]]] {
        assert_eq!(booked(Story::new, [vec![begins.clone()], ends].concat()), 190.0 + 48.0);
    }
}

/// Haiku was first used by the killed process, so it has no total before: the
/// one that comes is the first it is known by.
#[test]
fn a_model_without_a_total_yet_has_lost_calls_too() {
    let [a, first, _, b, second] = killed();
    let its = |id: &str, call: UsageCall| UsageCall { id: id.into(), ..haiku(call) };
    let lost = its("lost", spent("", 10.5, 30.0));
    let total = its("total of haiku", UsageCall { tokens: CallTokens { output: 5.0, ..CallTokens::default() }, ..second.clone() });
    let begins = vec![a, first, lost];
    assert_eq!(booked(Story::new, vec![begins.clone(), vec![b.clone(), second.clone(), total.clone()]]), 195.0);
    assert_eq!(booked(Story::new, vec![begins, vec![b, second], vec![total]]), 195.0);
}

/// The first total was written behind an answer it holds and is dated before
/// it. The answer is read when a later process has told of its start.
#[test]
fn a_call_the_total_before_the_stretch_holds_is_not_lost() {
    let of = |input: f64, output: f64| CallTokens { input, output, ..CallTokens::default() };
    let first = until(with(of_process(counted(10.0, 0.0), 9.0, 1.0), of(1.0, 0.0)), 10.01);
    let answer = |input: f64| with(spent("answer", 10.005, 0.0), of(input, 0.0));
    let second = with(of_process(counted(12.0, 0.0), 11.0, 2.0), of(6.0, 5.0));
    let batches = vec![vec![first.clone()], vec![second.clone()], vec![answer(1.0)]];
    assert_eq!(booked(Story::new, batches.clone()), 11.0);
    let third = with(of_process(counted(14.0, 0.0), 13.0, 3.0), of(8.0, 5.0));
    assert_eq!(booked(Story::new, [batches, vec![vec![third.clone()]]].concat()), 13.0);
    // Larger than all that has no call yet: that one was lost.
    assert_eq!(booked(Story::new, vec![vec![first.clone()], vec![second.clone()], vec![answer(7.0)]]), 18.0);
    // And held at once, it is none of the lost ones either.
    let mut story = Story::new();
    assert_eq!(story.reads(vec![first, answer(1.0), second]), 11.0);
    story.anew();
    assert_eq!(story.reads(vec![third]), 2.0);
}

/// Two models hold an answer each of one total. The later one is read first:
/// the earlier one does not take it out again.
#[test]
fn an_answer_a_total_holds_stays_held_when_an_earlier_one_is_read() {
    let its = |id: &str, call: UsageCall| UsageCall { id: id.into(), ..haiku(call) };
    let both = |hour: f64, started: f64, running: f64, output: f64| {
        let total = until(of_process(counted(hour, output), started, running), hour + 0.03);
        vec![total.clone(), its("total of haiku", UsageCall { tokens: CallTokens { output: 2.0, ..CallTokens::default() }, ..total })]
    };
    let mut story = Story::new();
    let mut booked = story.reads(both(10.0, 9.0, 1.0, 3.0));
    booked += story.reads(vec![spent("later", 10.02, 3.0)]);
    booked += story.reads(vec![its("earlier", spent("", 10.01, 2.0))]);
    booked += story.reads(both(12.0, 11.0, 2.0, 4.0));
    booked += story.reads(vec![spent("later", 10.02, 4.0)]);
    booked += story.reads(both(14.0, 13.0, 3.0, 9.0));
    assert_eq!(booked, 11.0);
}

/// The second count began while the first was away. Its process made a call
/// that its total holds; for the first count that call lies where one of its
/// processes would have been killed. With the amounts made anew, all that is
/// unexplained is the first count's: it pays as well.
#[test]
fn a_call_lost_for_one_count_is_paid_for_by_the_one_that_holds_it() {
    let second = |hour: f64, output: f64| UsageCall { id: "second".into(), ..of_process(total(at(hour), at(10.2), output), 10.2, 0.8) };
    let first = |hour: f64, started: f64, running: f64, output: f64| of_process(counted(hour, output), started, running);
    let batches = vec![
        vec![spent("a", 9.5, 100.0), first(10.0, 9.0, 1.0, 100.0)],
        vec![second(11.0, 30.0)],
        vec![first(12.0, 11.5, 1.5, 110.0)],
        vec![spent("late", 10.5, 30.0)],
        vec![first(14.0, 13.0, 2.5, 115.0)],
    ];
    assert_eq!(booked(Story::new, batches[..4].to_vec()), 140.0);
    assert_eq!(booked(Story::new, batches), 145.0);
}

/// LIMIT: two processes at once on one count. What the first one spent before
/// the second began is taken for lost, and its own total books it again.
#[test]
fn of_two_processes_at_once_the_first_seems_killed() {
    let [a, first, ..] = killed();
    let others = of_process(counted(12.0, 150.0), 11.0, 2.0);
    let its_own = of_process(counted(13.0, 160.0), 10.1, 3.9);
    let mut story = Story::new();
    let mut booked = story.reads(vec![a, first, spent("of the first", 10.5, 30.0), others]);
    assert_eq!(booked, 180.0);
    booked += story.reads(vec![its_own]);
    assert_eq!(booked, 190.0);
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
    let of_the_count = haiku(UsageCall { id: "total of haiku".into(), ..counted(11.0, 1.0) });
    assert_eq!(asks(&story, at(23.0), vec![of_the_count]).len(), 2, "but by a total of its count");
    story.anew();
    assert_eq!(asks(&story, at(23.0), vec![next()]), [(MADE, Some(at(10.0)), true)], "all, unless it is found to wait");
    assert_eq!(asks(&story, at(23.0), vec![counted(11.0, 120.0)]), [(MADE, Some(at(10.0)), false)]);
    assert_eq!(asks(&story, NOW, vec![total(NOW, RUNNING, 1.0)]).len(), 1);
    assert_eq!(asks(&story, NOW, vec![call("next", NOW, 1.0)]), [], "of one too old nothing has to be read to know");
}

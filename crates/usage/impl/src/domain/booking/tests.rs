//! The calls of a batch, each on its own. What running totals make of them is
//! [`super::account`]'s, tested there.

use super::*;
use crate::domain::ledger::disk::{call, session, total, Disk, DAY, MADE, MINUTE};
use crate::domain::model::CallTokens;
use crate::domain::pricing::{Price, PriceRow, Rates, Tier};

const NOW: f64 = MADE + 1_000.0 * DAY;
/// When the deck first saw the session.
const SEEN: f64 = NOW - 60.0 * MINUTE;

fn seen_at(at: f64) -> Disk {
    Disk { seen: BTreeMap::from([(session("s"), at)]), ..Disk::default() }
}

fn seen() -> Disk {
    seen_at(SEEN)
}

fn of(id: &str, at: f64, input: f64, output: f64) -> UsageCall {
    UsageCall { tokens: CallTokens { input, output, ..CallTokens::default() }, ..call(id, at, output) }
}

/// Input, output and calls of each entry.
fn figures(entries: &[Entry]) -> Vec<(f64, f64, u32)> {
    entries.iter().map(|entry| (entry.tokens.input.unwrap_or(0.0), entry.tokens.output.unwrap_or(0.0), entry.calls)).collect()
}

fn remembered<'a>(disk: &'a Disk, id: &str) -> &'a crate::domain::ledger::disk::Remembered {
    &disk.calls[&Key::of_call("claude", id)]
}

#[test]
fn a_new_call_is_booked_whole_and_remembered() {
    let mut disk = seen();
    let entries = disk.book("s", NOW, vec![of("a", NOW, 100.0, 20.0)]);
    assert_eq!((figures(&entries), entries[0].tokens.total), (vec![(100.0, 20.0, 1)], Some(120.0)));
    assert!(matches!(&remembered(&disk, "a").tokens, Kept::Whole(tokens) if tokens.output == Some(20.0)));
}

#[test]
fn a_call_up_to_the_first_sight_of_its_session_is_refused() {
    for (at, booked) in [(SEEN, 0), (SEEN + 1.0, 1)] {
        let mut disk = seen();
        assert_eq!(disk.book("s", NOW, vec![of("a", at, 100.0, 20.0)]).len(), booked);
        assert_eq!(disk.calls.len(), booked);
    }
}

#[test]
fn a_call_past_the_horizon_is_refused() {
    for (at, booked) in [(NOW - HORIZON_MS - 1.0, 0), (NOW - HORIZON_MS, 1)] {
        assert_eq!(seen_at(MADE).book("s", NOW, vec![of("a", at, 100.0, 20.0)]).len(), booked);
    }
}

#[test]
fn a_known_call_books_only_what_it_grew_by_in_each_class() {
    let mut disk = seen();
    disk.book("s", NOW, vec![of("a", NOW - MINUTE, 100.0, 20.0)]);
    assert_eq!(disk.book("s", NOW, vec![of("a", NOW, 100.0, 20.0)]), [], "a repeat");
    let grown = disk.book("s", NOW, vec![of("a", NOW, 90.0, 65.0)]);
    assert_eq!(figures(&grown), [(0.0, 45.0, 0)], "no class shrinks, and it is no second call");
    let kept = remembered(&disk, "a");
    assert_eq!(kept.at, NOW - MINUTE, "it keeps its date");
    assert!(matches!(&kept.tokens, Kept::Whole(tokens) if (tokens.input, tokens.output) == (Some(100.0), Some(65.0))));
}

#[test]
fn a_call_named_twice_in_one_batch_is_booked_once() {
    let entries = seen().book("s", NOW, vec![of("a", NOW, 100.0, 20.0), of("a", NOW, 100.0, 50.0)]);
    assert_eq!(figures(&entries), [(100.0, 20.0, 1), (0.0, 30.0, 0)]);
}

#[test]
fn a_call_that_cannot_be_read_back_counts_as_booked() {
    let mut disk = seen();
    disk.book("s", NOW, vec![of("a", NOW, 100.0, 20.0)]);
    disk.calls.values_mut().for_each(|call| call.tokens = Kept::Unreadable);
    assert_eq!(disk.book("s", NOW, vec![of("a", NOW, 100.0, 90.0)]), []);
}

#[test]
fn a_call_another_session_booked_books_its_growth_here_and_stays_that_ones() {
    let mut disk = seen();
    disk.seen.insert(session("t"), SEEN);
    disk.book("t", NOW, vec![of("a", NOW - MINUTE, 10.0, 1.0)]);
    assert_eq!(figures(&disk.book("s", NOW, vec![of("a", NOW, 50.0, 5.0)])), [(40.0, 4.0, 0)]);
    assert_eq!((remembered(&disk, "a").session.id.as_str(), remembered(&disk, "a").at), ("t", NOW - MINUTE));
}

#[test]
fn a_calls_tier_is_its_whole_prompts_also_when_only_its_growth_is_booked() {
    let rates = Rates { input: 4.0, output: 20.0, cache_read: None, cache_write: None, cache_write_1h: None };
    let price = Price { rates: rates.clone(), tiers: vec![Tier { over: 500, rates }], modes: BTreeMap::new() };
    let row = PriceRow { model: "anthropic/opus".into(), from: 0.0, name: None, price };
    let mut disk = Disk { journal: Journal::new(vec![row], vec!["anthropic".into()], BTreeMap::new()), ..seen() };
    disk.book("s", NOW, vec![of("a", NOW, 501.0, 20.0)]);
    let entries = disk.book("s", NOW, vec![of("a", NOW, 501.0, 30.0), UsageCall { tokens: of("", 0.0, 901.0, 30.0).tokens, ..total(NOW, SEEN, 0.0) }]);
    let tiers: Vec<_> = entries.iter().map(|entry| (entry.calls, entry.tier)).collect();
    assert_eq!(tiers, [(0, 500), (0, 0)], "a total is no one prompt");
}

#[test]
fn a_long_prompt_of_a_model_without_a_price_yet_is_booked_apart_from_a_short_one() {
    let rates = Rates { input: 4.0, output: 20.0, cache_read: None, cache_write: None, cache_write_1h: None };
    let price = Price { rates: rates.clone(), tiers: vec![Tier { over: 500, rates }], modes: BTreeMap::new() };
    let row = PriceRow { model: "anthropic/another".into(), from: 0.0, name: None, price };
    let mut disk = Disk { journal: Journal::new(vec![row], vec!["anthropic".into()], BTreeMap::new()), ..seen() };
    let entries = disk.book("s", NOW, vec![of("a", NOW, 501.0, 20.0), of("b", NOW, 500.0, 20.0)]);
    assert_eq!(entries.iter().map(|entry| entry.tier).collect::<Vec<_>>(), [500, 0]);
}

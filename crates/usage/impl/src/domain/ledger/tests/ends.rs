//! The ends of files: owed from when they are followed, read once their
//! process is over, and gone once what they held is booked.

use super::*;
use crate::domain::ledger::ends::{EndAnswer, PEACE};

const NOW: f64 = AT + 60.0 * MINUTE;

/// `pane` begins to follow the file of the session.
fn follow(run: &mut Run, id: &str, pane: &str) {
    run.send(Event::ReadAgain { ask: Ask(1), session: session(id), seen: MADE, now: NOW, end: end(id, pane) });
}

fn over(run: &mut Run, pane: &str) {
    run.send(Event::PaneOver { pane: pane.into(), seen: true, now: NOW });
}

/// A page is there that can read.
fn page_reads(run: &mut Run) {
    run.send(Event::PageReads { now: NOW });
}

/// The panes that come back had their time.
fn a_minute_passes(run: &mut Run) {
    let mut waits = run.owed.iter().filter_map(|work| match work {
        Work::After(PEACE, event @ Event::PeaceOver(_)) => Some(event.clone()),
        _ => None,
    });
    let over = waits.next().expect("it is waited for");
    run.send(over);
}

/// Of which end the page is asked, and by which attempt.
fn out(run: &Run) -> Option<(u64, String)> {
    let mut asks = run.owed.iter().filter_map(|work| match work {
        Work::Run(Effect::ReadEnd { attempt, session, .. }) => Some((*attempt, session.id.clone())),
        Work::Run(Effect::ReadFiles { .. }) => panic!("nobody asks for proof here"),
        _ => None,
    });
    let ask = asks.next();
    assert_eq!(asks.next(), None, "one at a time");
    ask
}

fn asked(run: &Run) -> Option<String> {
    out(run).map(|(_, id)| id)
}

fn answer(run: &mut Run, answer: EndAnswer) {
    let (attempt, _) = out(run).expect("it is asked");
    run.send(Event::EndRead { attempt, answer, now: NOW });
}

fn whole(calls: Vec<UsageCall>) -> EndAnswer {
    EndAnswer::Read { calls, whole: true }
}

/// The ends the store holds.
fn kept(disk: &Disk) -> Vec<&str> {
    disk.ends.keys().map(|session| session.id.as_str()).collect()
}

/// A machine with a page that reads, `pane-1` on the session `s`.
fn following() -> (Run, Disk) {
    let (mut run, mut disk) = ready();
    page_reads(&mut run);
    a_minute_passes(&mut run);
    follow(&mut run, "s", "pane-1");
    run.settle(&mut disk);
    assert_eq!((kept(&disk), asked(&run)), (vec!["s"], None), "it is owed, and its agent goes on");
    (run, disk)
}

/// A start with a page, the minute over, on a store that holds these ends.
fn started_with(disk: &mut Disk) -> Run {
    let mut run = restarted(disk);
    page_reads(&mut run);
    assert_eq!(asked(&run), None, "the panes that come back have a minute");
    a_minute_passes(&mut run);
    run
}

#[test]
fn what_an_agent_wrote_as_it_went_is_booked_and_then_its_end_is_owed_no_more() {
    let (mut run, mut disk) = following();
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    run.settle(&mut disk);
    over(&mut run, "pane-1");
    let asks = run.owed.iter().find_map(|work| match work {
        Work::Run(Effect::ReadEnd { session, file, from, .. }) => Some((session.id.clone(), file.clone(), *from)),
        _ => None,
    });
    assert_eq!(asks, Some(("s".into(), Some("/files/s.jsonl".into()), MADE)), "as its tail had it, and from where the ledger stopped");
    answer(&mut run, whole(vec![total(AT + MINUTE, MADE, 130.0)]));
    assert_eq!((kept(&disk), disk.output("s")), (vec!["s"], 100.0), "first booked");
    let of_the_end = |effect: &Effect| matches!(effect, Effect::Write { write, .. } if matches!(**write, Write::Ends(_)));
    while !run.todo.front().is_some_and(of_the_end) {
        let next = run.carry_out(&mut disk).expect("it goes on until its end is gone");
        run.send(next);
    }
    assert_eq!((kept(&disk), disk.output("s")), (vec!["s"], 130.0), "then gone");
    run.settle(&mut disk);
    assert_eq!((kept(&disk), asked(&run)), (vec![], None));
    run.matches(&disk);
}

#[test]
fn an_end_that_was_not_seen_waits_for_the_next_start() {
    let (mut run, mut disk) = following();
    run.send(Event::PaneOver { pane: "pane-1".into(), seen: false, now: NOW });
    assert_eq!(asked(&run), None);
    // The next process of that pane, on the same session, ends as it should.
    follow(&mut run, "s", "pane-1");
    over(&mut run, "pane-1");
    run.settle(&mut disk);
    assert_eq!((asked(&run), kept(&disk)), (None, vec!["s"]), "the one before may still be writing");
    assert_eq!(asked(&started_with(&mut disk)), Some("s".into()));
}

#[test]
fn a_conversation_that_was_left_is_due_once_its_process_is_over() {
    let (mut run, mut disk) = following();
    follow(&mut run, "next", "pane-1");
    run.settle(&mut disk);
    assert_eq!((asked(&run), kept(&disk)), (None, vec!["next", "s"]));
    over(&mut run, "pane-1");
    let mut read = Vec::new();
    while let Some(id) = asked(&run) {
        answer(&mut run, whole(Vec::new()));
        run.settle(&mut disk);
        read.push(id);
    }
    assert_eq!((read, kept(&disk)), (vec!["s".to_string(), "next".into()], vec![]), "each once");
}

#[test]
fn a_file_two_panes_follow_is_due_with_the_last_of_them() {
    let (mut run, _) = following();
    follow(&mut run, "s", "pane-2");
    over(&mut run, "pane-1");
    over(&mut run, "pane-3");
    assert_eq!(asked(&run), None);
    over(&mut run, "pane-2");
    assert_eq!(asked(&run), Some("s".into()));
}

/// While the answer is out, while its batch waits, and while it goes from the
/// store: each time what is owed is the new end.
#[test]
fn a_session_followed_again_owes_its_end_anew_whenever_that_is() {
    for moment in 0..3 {
        let (mut run, mut disk) = following();
        over(&mut run, "pane-1");
        let read = whole(vec![call("last", AT, 7.0)]);
        if moment == 0 {
            follow(&mut run, "s", "pane-2");
            answer(&mut run, read);
        } else {
            answer(&mut run, read);
            let until = |run: &Run| match run.todo.front() {
                Some(Effect::Write { write, .. }) => moment == 1 || matches!(**write, Write::Ends(_)),
                _ => false,
            };
            while !until(&run) {
                let next = run.carry_out(&mut disk).unwrap();
                run.send(next);
            }
            follow(&mut run, "s", "pane-2");
        }
        run.settle(&mut disk);
        assert_eq!((kept(&disk), disk.output("s"), asked(&run)), (vec!["s"], 7.0, None), "moment {moment}");
        assert_eq!(disk.ends[&session("s")].place.pane_id, "pane-2", "moment {moment}");
        over(&mut run, "pane-2");
        assert_eq!(asked(&run), Some("s".into()), "moment {moment}");
        run.matches(&disk);
    }
}

#[test]
fn only_what_was_read_whole_or_is_not_there_is_owed_no_more() {
    let last = || vec![call("last", AT, 7.0)];
    for (read, booked, stays) in [
        (whole(last()), 7.0, false),
        (whole(Vec::new()), 0.0, false),
        (EndAnswer::NoFile, 0.0, false),
        (EndAnswer::Read { calls: last(), whole: false }, 7.0, true),
        (EndAnswer::Read { calls: Vec::new(), whole: false }, 0.0, true),
    ] {
        let (mut run, mut disk) = following();
        over(&mut run, "pane-1");
        answer(&mut run, read.clone());
        run.settle(&mut disk);
        assert_eq!((disk.output("s"), !kept(&disk).is_empty()), (booked, stays), "{read:?}");
        assert_eq!(asked(&run), None, "{read:?}: it is not asked for again in this run");
        if stays {
            assert_eq!(asked(&started_with(&mut disk)), Some("s".into()), "{read:?}");
        }
    }
}

/// Whichever way its batch leaves the queue.
#[test]
fn an_end_goes_with_a_batch_that_adds_nothing_and_with_one_set_aside() {
    let (mut run, mut disk) = following();
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    run.settle(&mut disk);
    over(&mut run, "pane-1");
    let written = disk.revision;
    answer(&mut run, whole(vec![call("a", AT, 100.0)]));
    run.settle(&mut disk);
    assert_eq!((kept(&disk), disk.output("s"), disk.revision - written), (vec![], 100.0, 1), "nothing but the end is written");

    let (mut run, mut disk) = following();
    over(&mut run, "pane-1");
    answer(&mut run, whole(vec![call("bad", AT, 100.0)]));
    for _ in 0..3 {
        run.settle_but(&mut disk, None, facts_of("bad"));
        run.rest_over();
    }
    run.settle_but(&mut disk, None, facts_of("bad"));
    assert_eq!((disk.aside.len(), kept(&disk)), (1, vec![]));
}

#[test]
fn an_end_is_no_part_of_what_a_pane_reports_at_that_moment() {
    let (mut run, mut disk) = following();
    follow(&mut run, "s", "pane-2");
    follow(&mut run, "s", "pane-1");
    over(&mut run, "pane-1");
    over(&mut run, "pane-2");
    // Still gathering, of the same session and pane.
    run.hear(batch("s", AT, vec![call("a", AT, 1.0)]));
    answer(&mut run, whole(vec![call("last", AT, 7.0)]));
    assert_eq!(run.state.queue.iter().map(|waiting| waiting.batch.calls.len()).collect::<Vec<_>>(), [1, 1]);
    run.settle(&mut disk);
    assert!(run.timer());
    run.settle(&mut disk);
    assert_eq!((disk.output("s"), kept(&disk)), (8.0, vec![]));
}

#[test]
fn a_page_that_comes_back_is_asked_for_the_same_and_the_old_answer_counts_for_nothing() {
    let (mut run, mut disk) = following();
    over(&mut run, "pane-1");
    let asks = |run: &Run| run.owed.iter().find_map(|work| match work {
        Work::Run(Effect::ReadEnd { attempt, from, .. }) => Some((*attempt, *from)),
        _ => None,
    });
    let (old, from) = asks(&run).unwrap();
    // It would be from later on by now.
    run.send(batch("s", NOW, vec![call("a", NOW, 1.0)]));
    run.settle(&mut disk);
    page_reads(&mut run);
    let (new, still_from) = asks(&run).unwrap();
    assert!(new != old && still_from == from);
    run.send(Event::EndRead { attempt: old, answer: whole(Vec::new()), now: NOW });
    run.settle(&mut disk);
    assert_eq!((asks(&run), kept(&disk)), (Some((new, from)), vec!["s"]));
}

fn booked_at(disk: &mut Disk, id: &str, at: f64) {
    disk.book(id, at, vec![call(id, at, 1.0)]);
    disk.ends.insert(session(id), end(id, "pane-9"));
}

#[test]
fn what_the_store_held_at_the_start_waits_a_minute_and_then_the_longest_unused_goes_first() {
    let mut disk = Disk::default();
    for (id, at) in [("b", AT + 1.0), ("c", AT), ("a", AT + 2.0)] {
        booked_at(&mut disk, id, at);
    }
    let mut run = restarted(&mut disk);
    page_reads(&mut run);
    assert_eq!(asked(&run), None);
    // One comes back within the minute, and one ends.
    follow(&mut run, "c", "pane-1");
    follow(&mut run, "new", "pane-2");
    over(&mut run, "pane-2");
    assert_eq!(asked(&run), Some("new".into()), "at once");
    a_minute_passes(&mut run);
    follow(&mut run, "newer", "pane-3");
    over(&mut run, "pane-3");
    let mut read = Vec::new();
    while let Some(id) = asked(&run) {
        answer(&mut run, whole(Vec::new()));
        run.settle(&mut disk);
        read.push(id);
    }
    assert_eq!(read, ["new", "newer", "b", "a"], "what ends in this run goes ahead of what is old");
    assert_eq!(kept(&disk), ["c"], "followed again, and never asked for");
}

#[test]
fn a_page_that_was_not_there_yet_begins_the_minute() {
    let mut disk = Disk::default();
    booked_at(&mut disk, "s", AT);
    let mut run = restarted(&mut disk);
    assert!(!run.timer(), "nobody could read them");
    page_reads(&mut run);
    // Another page within it does not begin it anew.
    let waits = |run: &Run| run.owed.iter().find(|work| matches!(work, Work::After(_, Event::PeaceOver(_)))).cloned();
    let first = waits(&run);
    page_reads(&mut run);
    assert!(first.is_some() && waits(&run) == first);
}

/// After a kill the store has what it was told until then.
#[test]
fn killed_before_the_end_went_it_is_read_again_and_booked_once() {
    let (mut run, mut disk) = following();
    over(&mut run, "pane-1");
    answer(&mut run, whole(vec![total(AT, MADE, 30.0)]));
    let of_the_end = writes(|write| matches!(write, Write::Ends(_)));
    while !run.todo.front().is_some_and(&of_the_end) {
        let next = run.carry_out(&mut disk).unwrap();
        run.send(next);
    }
    assert_eq!((disk.output("s"), kept(&disk)), (30.0, vec!["s"]));
    let mut run = started_with(&mut disk);
    answer(&mut run, whole(vec![total(AT, MADE, 30.0)]));
    run.settle(&mut disk);
    assert_eq!((disk.output("s"), kept(&disk)), (30.0, vec![]));
}

#[test]
fn what_is_followed_before_the_store_answered_is_not_what_the_store_says() {
    let mut disk = Disk::default();
    booked_at(&mut disk, "s", AT);
    booked_at(&mut disk, "t", AT);
    let mut run = Run::started();
    follow(&mut run, "s", "pane-1");
    assert!(!run.state.is_settled(), "nobody knows yet what the store has");
    run.settle(&mut disk);
    assert_eq!(disk.ends[&session("s")].place.pane_id, "pane-1", "the store is brought up to it");
    page_reads(&mut run);
    a_minute_passes(&mut run);
    assert_eq!(asked(&run), Some("t".into()), "the other one is added");
    answer(&mut run, whole(Vec::new()));
    assert_eq!(asked(&run), None);
    run.settle(&mut disk);
    assert_eq!(kept(&disk), ["s"]);
}

#[test]
fn a_store_loaded_again_takes_nothing_back_and_gives_nothing_back() {
    let (mut run, mut disk) = following();
    over(&mut run, "pane-1");
    answer(&mut run, EndAnswer::NoFile);
    // It is not written, and the store is loaded again.
    assert_eq!(run.settle_but(&mut disk, Some(refused()), writes(|write| matches!(write, Write::Ends(_)))), 1);
    assert_eq!((kept(&disk), run.state.is_settled()), (vec!["s"], true), "in trouble nobody waits for it");
    follow(&mut run, "t", "pane-2");
    assert!(run.timer());
    run.settle(&mut disk);
    assert_eq!((kept(&disk), asked(&run)), (vec!["t"], None));
    run.matches(&disk);
}

/// An app that goes waits for what it was told to be in the store, and not
/// for any reading.
#[test]
fn all_is_settled_once_the_end_is_kept_and_not_only_once_it_is_read() {
    let (mut run, mut disk) = ready();
    assert!(run.state.is_settled());
    follow(&mut run, "s", "pane-1");
    assert!(!run.state.is_settled());
    run.settle(&mut disk);
    assert!(run.state.is_settled());
    page_reads(&mut run);
    over(&mut run, "pane-1");
    assert!(asked(&run).is_some() && run.state.is_settled());
}

#[test]
fn a_store_that_is_left_as_it_is_is_told_of_no_end() {
    let mut disk = Disk::default();
    let mut run = limited(&mut disk);
    page_reads(&mut run);
    follow(&mut run, "s", "pane-1");
    run.settle(&mut disk);
    assert!(run.state.is_settled() && disk.ends.is_empty());
    over(&mut run, "pane-1");
    answer(&mut run, whole(vec![call("last", AT, 7.0)]));
    run.settle(&mut disk);
    assert_eq!(disk.output("s"), 7.0, "it is read all the same");
}

/// What is proven of a session is proven by all that is booked of it.
#[test]
fn proof_is_asked_for_once_no_end_is_left_to_ask_for() {
    let mut disk = Disk::default();
    disk.book("s", AT, vec![call("a", AT, 100.0), total(AT + 1.0, AT, 100.0)]);
    disk.buckets.values_mut().for_each(|bucket| bucket.tokens.output = Some(150.0));
    for id in ["old", "older"] {
        booked_at(&mut disk, id, AT);
    }
    let mut run = restarted(&mut disk);
    page_reads(&mut run);
    run.settle(&mut disk);
    let proof = |run: &Run| run.owed.iter().any(|work| matches!(work, Work::Run(Effect::ReadFiles { .. })));
    assert!(!proof(&run), "nor within the minute");
    a_minute_passes(&mut run);
    for read in [EndAnswer::Read { calls: Vec::new(), whole: false }, whole(Vec::new())] {
        run.settle(&mut disk);
        assert!(!proof(&run));
        answer(&mut run, read);
    }
    run.settle(&mut disk);
    assert!(proof(&run), "one that stays holds nothing up");
    assert_eq!(kept(&disk).len(), 1);
}

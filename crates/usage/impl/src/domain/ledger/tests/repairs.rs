//! What an older build counted twice, taken out of the figures, kept and put
//! back: in the queue, beside bookings, and with the store failing.

use super::*;
use crate::domain::booking::Kept;
use crate::domain::ledger::repairs::{Answer, Job};
use crate::domain::repair::decided::{Decision, NotDone, NotNow, Offer, Outcome, Pick};
use crate::domain::repair::{FileRow, FileStart, FileTotal, SessionFile, Why};

fn at(minute: f64) -> f64 {
    MADE + minute * MINUTE
}

/// When all of it is asked.
const NOW: f64 = MADE + DAY;

/// 170 were spent: a call of 100, one of 30 and 40 that no call shows. The
/// total at 60 booked the 30 once more.
fn counted_twice(disk: &mut Disk, id: &str) {
    disk.seen.insert(session(id), MADE);
    let of = |name: &str| format!("{name} of {id}");
    // Each session has a count of its own.
    let total = |minute: f64, held: f64| UsageCall { id: of("total"), ..total(at(minute), began(id), held) };
    disk.book(id, NOW, vec![call(&of("a"), at(10.0), 100.0), total(20.0, 100.0)]);
    disk.book(id, NOW, vec![call(&of("b"), at(40.0), 30.0), total(60.0, 170.0)]);
    let bucket = disk.buckets.iter_mut().find(|((of, slot), _)| of.id == id && slot.start() == at(60.0)).unwrap().1;
    (bucket.tokens.output, bucket.tokens.total) = (Some(70.0), Some(70.0));
    assert_eq!(disk.output(id), 200.0);
    // The build that did so kept no amounts.
    disk.empty_amounts();
}

fn began(id: &str) -> f64 {
    MADE + id.len() as f64
}

fn file(id: &str) -> SessionFile {
    let start = |minute: f64| FileRow::Start(FileStart { at: Some(at(minute)), name: "resume".into() });
    let total = |minute: f64, held: f64, next: f64, ran: f64| {
        FileRow::Total(FileTotal {
            began: began(id),
            counts: vec![UsageCall { id: format!("total of {id}"), ..total(at(minute), began(id), held) }],
            behind: Some(at(minute)),
            next: Some(at(next)),
            running: Some(ran * MINUTE),
        })
    };
    SessionFile { rows: vec![start(0.0), total(20.0, 100.0, 30.0, 20.0), start(30.0), total(60.0, 170.0, 65.0, 50.0), start(65.0)] }
}

fn asked(run: &mut Run, disk: &mut Disk, job: Job) -> Answer {
    ask(run, job);
    run.settle(disk);
    answer(run).expect("it is answered")
}

fn ask(run: &mut Run, job: Job) {
    run.told.clear();
    run.send(Event::Repair { ask: Ask(7), job: Arc::new(job), now: NOW });
}

fn answer(run: &Run) -> Option<Answer> {
    run.told.iter().find_map(|told| match told {
        Effect::Reply { ask: Ask(7), reply } => Some(reply.clone()),
        _ => None,
    })
}

/// A page is there that can read files.
fn page_reads(run: &mut Run, disk: &mut Disk) {
    run.send(Event::PageReads { now: NOW });
    run.settle(disk);
}

/// What the page is asked to read: the attempt, and whose files.
fn out(run: &Run) -> Option<(u64, String)> {
    let mut asks = run.owed.iter().filter_map(|work| match work {
        Work::Run(Effect::ReadFiles { attempt, session }) => Some((*attempt, session.id.clone())),
        _ => None,
    });
    let ask = asks.next();
    assert_eq!(asks.next(), None, "one at a time");
    ask
}

/// The page answers what it is asked, with these files.
fn read(run: &mut Run, files: Vec<SessionFile>) {
    let (attempt, _) = out(run).expect("it is asked");
    run.send(Event::FilesRead { attempt, files, now: NOW });
}

/// It answers until it is asked no more. Whose files that were.
fn read_all(run: &mut Run, disk: &mut Disk) -> Vec<String> {
    let mut whose = Vec::new();
    while let Some((_, id)) = out(run) {
        read(run, vec![file(&id)]);
        run.settle(disk);
        whose.push(id);
    }
    whose
}

fn checking(run: &Run) -> bool {
    run.state.repairs().unwrap().checking
}

/// A start on the store, and every session it names looked through.
fn looked_through(disk: &mut Disk) -> Run {
    let mut run = restarted(disk);
    page_reads(&mut run, disk);
    read_all(&mut run, disk);
    assert!(!checking(&run));
    run
}

fn with_sessions(ids: &[&str]) -> Disk {
    let mut disk = Disk::default();
    for id in ids {
        counted_twice(&mut disk, id);
    }
    disk
}

/// The next thing asked of the store shows that it cannot be used.
fn trouble(run: &mut Run) {
    run.send(batch("t", NOW, vec![call("t", NOW, 1.0)]));
    run.todo.clear();
    run.send(Event::Failed { ticket: run.ticket(), store: Some(refused()) });
}

fn one() -> (Run, Disk) {
    let mut disk = with_sessions(&["s"]);
    let run = looked_through(&mut disk);
    (run, disk)
}

fn offers(run: &Run) -> Vec<Offer> {
    let offered = run.state.repairs().unwrap().offered.into_iter();
    offered.map(|row| Offer { session: row.session, model: row.model, quarter: row.quarter, tokens: row.tokens }).collect()
}

fn decisions(run: &Run) -> Vec<(i64, Decision)> {
    run.state.repairs().unwrap().decided.into_iter().map(|row| (row.id, row.decision)).collect()
}

fn apply_all(run: &Run) -> Job {
    let offers = offers(run);
    let files = offers.iter().map(|offer| (offer.session.clone(), vec![file(&offer.session.id)])).collect();
    Job::Apply { picks: offers.into_iter().map(Pick::Offered).collect(), files }
}

fn again(id: i64) -> Job {
    Job::Apply { picks: vec![Pick::Decided { id }], files: BTreeMap::new() }
}

fn done(ids: &[i64], copy: Option<&str>) -> Answer {
    Answer::Decided(Outcome { done: ids.to_vec(), not_done: Vec::new(), copy: copy.map(Into::into) })
}

fn not_done(pick: Pick, why: NotDone) -> Answer {
    Answer::Decided(Outcome { not_done: vec![(pick, why)], ..Outcome::default() })
}

#[test]
fn a_line_is_taken_out_put_back_and_never_offered_again() {
    let (mut run, mut disk) = one();
    let listed = run.state.repairs().unwrap();
    assert!(!listed.checking);
    let [row] = &listed.offered[..] else { panic!("{listed:?}") };
    let booked = row.booked.as_ref().and_then(|tokens| tokens.output);
    assert_eq!((row.tokens.output, booked, (row.start, row.end), row.run.calls), (Some(30.0), Some(70.0), (at(60.0), at(75.0)), 1));
    assert_eq!((&row.model[..], row.model_name.as_deref()), ("anthropic/opus", Some("opus")), "no list has it: called as in the figures");

    let job = apply_all(&run);
    let before = run.state.contents().unwrap().clone();
    assert_eq!(asked(&mut run, &mut disk, job), done(&[1], Some("a copy")));
    run.matches(&disk);
    let changed = run.state.contents().unwrap().changes_since(&before).unwrap();
    assert_eq!(changed, [(session("s"), disk.corrections[&1].line.slot())], "the amount moved without changing the date");
    assert_eq!((disk.output("s"), run.copies, offers(&run), decisions(&run)), (170.0, 1, vec![], vec![(1, Decision::Applied)]));
    assert_eq!(offers(&looked_through(&mut disk)), []);

    for _ in 0..2 {
        assert_eq!(asked(&mut run, &mut disk, Job::Undo(vec![1])), done(&[1], None));
        run.matches(&disk);
        assert_eq!((disk.output("s"), decisions(&run)), (200.0, vec![(1, Decision::Undone)]));
    }
    let mut run = restarted(&mut disk);
    page_reads(&mut run, &mut disk);
    assert_eq!((out(&run), checking(&run)), (None, false), "nor is its session named");
    for copy in [Some("a copy"), None] {
        assert_eq!(asked(&mut run, &mut disk, again(1)), done(&[1], copy), "twice is once");
        assert_eq!(disk.output("s"), 170.0);
    }
}

/// What KeepDeck booked meanwhile is of no matter, in this session or another.
#[test]
fn bookings_since_the_list_was_made_do_not_stand_in_the_way() {
    let (mut run, mut disk) = one();
    let job = apply_all(&run);
    run.send(Event::Bound { session: session("t"), at: MADE });
    run.send(batch("t", NOW, vec![call("t", NOW, 5.0)]));
    let total = UsageCall { id: "total of s".into(), ..total(at(80.0), began("s"), 175.0) };
    run.send(batch("s", NOW, vec![total.clone()]));
    run.settle(&mut disk);
    // The file is read anew.
    let Job::Apply { picks, mut files } = job else { unreachable!() };
    let written = FileTotal { began: began("s"), counts: vec![total], behind: Some(at(80.0)), next: Some(at(85.0)), running: Some(65.0 * MINUTE) };
    files.get_mut(&session("s")).unwrap()[0].rows.push(FileRow::Total(written));
    let job = Job::Apply { picks, files };
    assert_eq!(asked(&mut run, &mut disk, job), done(&[1], Some("a copy")));
    run.matches(&disk);
    assert_eq!((disk.output("s"), disk.output("t")), (175.0, 5.0));
}

#[test]
fn of_the_chosen_lines_only_those_that_are_the_same_are_taken_out() {
    let mut disk = with_sessions(&["s", "tt", "uuu"]);
    let mut run = looked_through(&mut disk);
    let Job::Apply { mut picks, mut files } = apply_all(&run) else { unreachable!() };
    let Pick::Offered(changed) = &mut picks[1] else { unreachable!() };
    changed.tokens.output = Some(29.0);
    files.remove(&session("uuu"));
    let outcome = Outcome {
        done: vec![1],
        not_done: vec![(picks[1].clone(), NotDone::Changed), (picks[2].clone(), NotDone::NotProven { why: Some(Why::NotInFile) })],
        copy: Some("a copy".into()),
    };
    assert_eq!(asked(&mut run, &mut disk, Job::Apply { picks: picks.clone(), files: files.clone() }), Answer::Decided(outcome));
    run.matches(&disk);
    assert_eq!(["s", "tt", "uuu"].map(|id| disk.output(id)), [170.0, 200.0, 200.0]);
    let offered: Vec<_> = offers(&run).into_iter().map(|offer| (offer.session.id, offer.tokens.output)).collect();
    assert_eq!(offered, [("tt".into(), Some(30.0))], "with its new figures; what cannot be proven is offered no more");

    let (revision, copies) = (disk.revision, run.copies);
    let none = Job::Apply { picks: picks[1..].to_vec(), files };
    assert!(matches!(asked(&mut run, &mut disk, none), Answer::Decided(Outcome { copy: None, .. })));
    assert_eq!((disk.revision, run.copies), (revision, copies), "nothing to write, and nothing to copy");
}

/// The next effect is the write of a decision.
fn is_to_correct(run: &Run) -> bool {
    run.todo.front().is_some_and(writes(|write| matches!(write, Write::Correct(_))))
}

fn until_it_corrects(run: &mut Run, disk: &mut Disk) {
    while !is_to_correct(run) {
        let answer = run.carry_out(disk).expect("it comes to be written");
        run.send(answer);
    }
}

#[test]
fn where_only_somebody_else_wrote_in_between_it_is_done_all_the_same() {
    let (mut run, mut disk) = one();
    let job = apply_all(&run);
    ask(&mut run, job);
    until_it_corrects(&mut run, &mut disk);
    disk.another_books("t", &call("theirs", NOW, 3.0));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((answer(&run), run.copies), (Some(done(&[1], Some("a copy"))), 1));
    assert_eq!((disk.output("s"), disk.output("t")), (170.0, 3.0));
}

#[test]
fn where_somebody_else_writes_at_every_try_there_is_an_end() {
    let (mut run, mut disk) = one();
    let job = apply_all(&run);
    ask(&mut run, job);
    let mut tries = 0;
    while answer(&run).is_none() {
        until_it_corrects(&mut run, &mut disk);
        tries += 1;
        disk.another_books("t", &call(&format!("theirs {tries}"), NOW, 1.0));
        let refused = run.carry_out(&mut disk).unwrap();
        run.send(refused);
        // How it ended is told once the store is loaded again, which waits
        // where that was in vain so often.
        assert!(!run.todo.is_empty() || run.timer());
        while let (None, false) = (answer(&run), is_to_correct(&run)) {
            let answer = run.carry_out(&mut disk).unwrap();
            run.send(answer);
        }
    }
    let Some(Answer::NotNow(NotNow::Trouble(trouble))) = answer(&run) else { panic!("{:?}", run.told) };
    assert_eq!((trouble.code, tries, run.copies), (TroubleCode::Busy, 3, 1));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("s"), offers(&run).len(), disk.corrections.len()), (200.0, 1, 0));
}

#[test]
fn a_change_that_landed_unheard_is_not_made_twice() {
    let (mut run, mut disk) = one();
    let job = apply_all(&run);
    ask(&mut run, job);
    until_it_corrects(&mut run, &mut disk);
    let ticket = run.ticket();
    run.carry_out(&mut disk);
    run.send(Event::NoAnswer(ticket));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((answer(&run), offers(&run)), (Some(done(&[1], Some("a copy"))), vec![]));
    assert_eq!((disk.output("s"), disk.corrections.len()), (170.0, 1));
}

#[test]
fn a_store_that_takes_no_write_leaves_nobody_waiting() {
    let (mut run, mut disk) = one();
    let job = apply_all(&run);
    ask(&mut run, job);
    until_it_corrects(&mut run, &mut disk);
    let full = Trouble { code: TroubleCode::Full, why: String::new() };
    run.todo.clear();
    run.send(Event::Failed { ticket: run.ticket(), store: Some(full.clone()) });
    assert_eq!(answer(&run), Some(Answer::NotNow(NotNow::Unheard(full.clone()))), "a write that failed may have landed");
    assert_eq!(disk.output("s"), 200.0);
    // Nothing of this one was written.
    ask(&mut run, Job::Undo(vec![1]));
    assert_eq!(answer(&run), Some(Answer::NotNow(NotNow::Trouble(full))));
}

/// The write of the job is under way for the last time.
fn at_the_last_try() -> (Run, Disk) {
    let (mut run, mut disk) = one();
    let job = apply_all(&run);
    ask(&mut run, job);
    for n in 0..TRIES - 1 {
        until_it_corrects(&mut run, &mut disk);
        disk.another_books("t", &call(&format!("theirs {n}"), NOW, 1.0));
        let refused = run.carry_out(&mut disk).unwrap();
        run.send(refused);
    }
    until_it_corrects(&mut run, &mut disk);
    (run, disk)
}

#[test]
fn a_last_try_that_landed_unheard_is_done() {
    let (mut run, mut disk) = at_the_last_try();
    let ticket = run.ticket();
    run.carry_out(&mut disk);
    run.send(Event::NoAnswer(ticket));
    assert_eq!(answer(&run), None, "not known before the store is loaded");
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((answer(&run), offers(&run), decisions(&run)), (Some(done(&[1], Some("a copy"))), vec![], vec![(1, Decision::Applied)]));
    assert_eq!(disk.output("s"), 170.0);

    let (mut run, mut disk) = at_the_last_try();
    run.todo.clear();
    run.send(Event::NoAnswer(run.ticket()));
    run.settle(&mut disk);
    let refused = Trouble { code: TroubleCode::Refused, why: String::new() };
    assert_eq!((answer(&run), offers(&run).len()), (Some(Answer::NotNow(NotNow::Trouble(refused))), 1), "nor was it");
    assert_eq!(disk.output("s"), 200.0);
}

/// Kept beside what was taken out, the line could be taken out once more, by
/// its number and without a proof.
#[test]
fn what_landed_unheard_is_not_offered_once_the_store_can_be_loaded_again() {
    let (mut run, mut disk) = one();
    let offered = offers(&run);
    let job = apply_all(&run);
    ask(&mut run, job);
    until_it_corrects(&mut run, &mut disk);
    let ticket = run.ticket();
    run.carry_out(&mut disk);
    run.send(Event::NoAnswer(ticket));
    let Some(Effect::Load { ticket }) = run.todo.pop_front() else { panic!("{:?}", run.todo) };
    run.send(Event::NotLoaded { ticket, trouble: refused() });
    assert_eq!(answer(&run), Some(Answer::NotNow(NotNow::Unheard(refused()))));

    assert!(run.timer());
    run.settle(&mut disk);
    run.matches(&disk);
    let listed = run.state.repairs().unwrap();
    assert_eq!((listed.checking, listed.offered.len(), decisions(&run)), (true, 0, vec![(1, Decision::Applied)]));
    assert_eq!(asked(&mut run, &mut disk, Job::Keep(offered.clone())), not_done(Pick::Offered(offered[0].clone()), NotDone::Changed));
    assert_eq!(read_all(&mut run, &mut disk), ["s"]);
    let listed = run.state.repairs().unwrap();
    assert_eq!((listed.checking, listed.offered.len(), disk.output("s")), (false, 0, 170.0));
}

#[test]
fn what_another_keepdeck_decided_is_not_offered_here() {
    let (mut run, mut disk) = one();
    let offered = offers(&run);
    let mut other = looked_through(&mut disk);
    let job = apply_all(&other);
    asked(&mut other, &mut disk, job);
    disk.version += 1;
    assert_eq!(asked(&mut run, &mut disk, Job::Keep(offered.clone())), not_done(Pick::Offered(offered[0].clone()), NotDone::Changed));
    run.matches(&disk);
    assert_eq!((disk.output("s"), decisions(&run)), (170.0, vec![(1, Decision::Applied)]));
    assert!(checking(&run), "what the other decided can uncover a line here too");
    assert_eq!((read_all(&mut run, &mut disk), checking(&run), offers(&run)), (vec!["s".to_owned()], false, vec![]));
}

#[test]
fn a_decision_gets_no_number_of_one_that_cannot_be_read() {
    let (_, mut disk) = one();
    disk.unread_decision = 7;
    let mut run = looked_through(&mut disk);
    let kept = offers(&run);
    assert_eq!(asked(&mut run, &mut disk, Job::Keep(kept)), done(&[8], None));
}

#[test]
fn a_line_without_a_tick_stays_undecided() {
    let mut disk = with_sessions(&["s", "tt"]);
    let mut run = looked_through(&mut disk);
    let Job::Apply { mut picks, files } = apply_all(&run) else { unreachable!() };
    picks.truncate(1);
    assert_eq!(asked(&mut run, &mut disk, Job::Apply { picks, files }), done(&[1], Some("a copy")));
    assert_eq!((offers(&run).len(), decisions(&run)), (1, vec![(1, Decision::Applied)]));
    assert_eq!(offers(&looked_through(&mut disk)).len(), 1);
}

/// Neither the calls nor the file are there any more.
#[test]
fn a_kept_line_is_taken_out_later_by_what_was_kept_of_it() {
    let (mut run, mut disk) = one();
    let offers_made = offers(&run);
    let twice = [offers_made.clone(), offers_made.clone()].concat();
    assert_eq!(asked(&mut run, &mut disk, Job::Keep(twice)), done(&[1], None));
    run.matches(&disk);
    assert_eq!((disk.output("s"), run.copies, offers(&run), decisions(&run)), (200.0, 0, vec![], vec![(1, Decision::Kept)]));
    assert_eq!(asked(&mut run, &mut disk, Job::Keep(offers_made.clone())), not_done(Pick::Offered(offers_made[0].clone()), NotDone::Changed));
    disk.calls.clear();
    let mut run = restarted(&mut disk);
    for copy in [Some("a copy"), None] {
        assert_eq!(asked(&mut run, &mut disk, again(1)), done(&[1], copy));
        assert_eq!((disk.output("s"), decisions(&run)), (170.0, vec![(1, Decision::Applied)]));
    }
}

#[test]
fn no_figure_falls_below_nothing() {
    let (mut run, mut disk) = one();
    let kept = offers(&run);
    asked(&mut run, &mut disk, Job::Keep(kept));
    disk.buckets.values_mut().find(|bucket| bucket.tokens.output == Some(70.0)).unwrap().tokens.output = Some(29.0);
    let mut run = restarted(&mut disk);
    assert_eq!(asked(&mut run, &mut disk, again(1)), not_done(Pick::Decided { id: 1 }, NotDone::NotHeld));
    assert_eq!((disk.output("s"), decisions(&run), run.copies), (159.0, vec![(1, Decision::Kept)], 0));
    assert_eq!(asked(&mut run, &mut disk, again(2)), not_done(Pick::Decided { id: 2 }, NotDone::Unknown));
}

#[test]
fn without_a_good_copy_nothing_is_changed() {
    let (mut run, mut disk) = one();
    run.no_copy = Some(NoBackup::Unsound);
    let job = apply_all(&run);
    assert_eq!(asked(&mut run, &mut disk, job), Answer::NotNow(NotNow::NoCopy(NoBackup::Unsound)));
    assert_eq!((disk.output("s"), offers(&run).len()), (200.0, 1));
}

#[test]
fn what_is_put_back_goes_to_what_is_there_now() {
    let taken_out = || {
        let (mut run, mut disk) = one();
        let job = apply_all(&run);
        asked(&mut run, &mut disk, job);
        (run, disk)
    };
    let (mut run, mut disk) = taken_out();
    let version = run.state.repair_input().unwrap().version;
    run.send(batch("s", NOW, vec![call("later", at(62.0), 7.0)]));
    run.settle(&mut disk);
    let current = run.state.repair_input().unwrap();
    assert!(!Arc::ptr_eq(&version, &current.version), "the page needs the new amount before undo");
    assert_eq!(current.listed().decided[0].row.booked.as_ref().unwrap().output, Some(47.0));
    let before = disk.output("s");
    asked(&mut run, &mut disk, Job::Undo(vec![1]));
    assert_eq!(disk.output("s"), before + 30.0, "what was booked since stays");

    let (_, mut disk) = taken_out();
    let its = disk.buckets.iter().find(|((_, slot), _)| slot.start() == at(60.0)).map(|(at, bucket)| (at.clone(), bucket.clone())).unwrap();
    disk.buckets.remove(&its.0);
    let mut run = restarted(&mut disk);
    assert_eq!(asked(&mut run, &mut disk, Job::Undo(vec![1])), not_done(Pick::Decided { id: 1 }, NotDone::NoBucket));
    assert_eq!((disk.output("s"), decisions(&run)), (130.0, vec![(1, Decision::Applied)]));
    let mut fresh = its.1;
    fresh.tokens.output = Some(5.0);
    disk.buckets.insert(its.0, fresh);
    let mut run = restarted(&mut disk);
    assert_eq!(asked(&mut run, &mut disk, Job::Undo(vec![1])), done(&[1], None));
    assert_eq!(disk.output("s"), 165.0);
}

/// 40 were booked that no call shows. Reckoned from a bucket that holds 30
/// too much they seem to be 70, and a late call of 45 would be lost whole.
#[test]
fn a_late_call_is_booked_by_the_figures_put_right() {
    let (mut run, mut disk) = one();
    run.send(batch("s", NOW, vec![call("next", at(70.0), 1.0)]));
    run.settle(&mut disk);
    let unexplained = |disk: &Disk| disk.accounts.values().next().unwrap().1.amounts.map(|amounts| amounts.unexplained.output);
    assert_eq!(unexplained(&disk), Some(70.0));
    let job = apply_all(&run);
    asked(&mut run, &mut disk, job);
    assert_eq!((disk.output("s"), unexplained(&disk)), (171.0, None));
    run.send(batch("s", NOW, vec![call("late", at(50.0), 45.0)]));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("s"), unexplained(&disk)), (176.0, Some(0.0)));
    asked(&mut run, &mut disk, Job::Undo(vec![1]));
    assert_eq!(unexplained(&disk), None, "to be worked out from the store as it is then");
}

/// A call of over 90 days ago, and what an older build left of a total then.
fn with_old_rows(disk: &mut Disk) {
    let long_ago = NOW - HORIZON_MS - DAY;
    disk.book("old", long_ago, vec![]);
    let kept = |output: f64| Kept::Whole(crate::domain::model::TokenCounts { output: Some(output), ..Default::default() });
    disk.calls.insert(Key::of_call("claude", "old"), crate::domain::ledger::disk::Remembered { session: session("old"), at: long_ago, model: None, tokens: kept(1.0) });
    let last = crate::domain::booking::KnownTotal { at: long_ago, tokens: kept(1.0) };
    let account = Account { model: None, began: long_ago, last: Some(last), base_at: None, own_at: long_ago, until: None, amounts: None };
    disk.accounts.insert(Key::of_total("claude", "old", "old"), (session("old"), account));
}

fn old_rows(disk: &Disk) -> (usize, usize) {
    let old = NOW - HORIZON_MS;
    (disk.calls.values().filter(|call| call.at < old).count(), disk.accounts.values().filter(|(_, account)| account.began < old).count())
}

#[test]
fn old_calls_and_totals_go_once_nothing_is_left_to_decide() {
    let mut disk = Disk::default();
    counted_twice(&mut disk, "s");
    with_old_rows(&mut disk);
    disk.seen.insert(session("t"), MADE);
    let mut run = restarted(&mut disk);
    let book = |run: &mut Run, disk: &mut Disk, id: &str| {
        run.send(batch("t", NOW, vec![call(id, NOW, 1.0)]));
        run.settle(disk);
    };
    book(&mut run, &mut disk, "before anybody asked");
    assert_eq!(old_rows(&disk), (1, 1));
    page_reads(&mut run, &mut disk);
    book(&mut run, &mut disk, "before it was looked through");
    assert_eq!(old_rows(&disk), (1, 1));
    assert_eq!(read_all(&mut run, &mut disk), ["s"]);
    book(&mut run, &mut disk, "before it was decided");
    assert_eq!(old_rows(&disk), (1, 1));
    let kept = offers(&run);
    asked(&mut run, &mut disk, Job::Keep(kept));
    assert_eq!((old_rows(&disk), checking(&run)), ((1, 1), true), "the decision may uncover another line");
    assert_eq!(read_all(&mut run, &mut disk), ["s"]);
    run.matches(&disk);
    assert_eq!((old_rows(&disk), disk.calls.len()), ((0, 0), 5), "all younger ones stay");
}

#[test]
fn a_session_that_cannot_be_checked_holds_up_nothing() {
    let mut disk = Disk::default();
    counted_twice(&mut disk, "s");
    with_old_rows(&mut disk);
    let mut run = restarted(&mut disk);
    page_reads(&mut run, &mut disk);
    assert!(checking(&run));
    read(&mut run, Vec::new());
    run.settle(&mut disk);
    run.matches(&disk);
    let listed = run.state.repairs().unwrap();
    assert_eq!((listed.checking, listed.offered.len(), &listed.unchecked[0].why[..]), (false, 0, &[Why::NotInFile][..]));
    assert_eq!(old_rows(&disk), (0, 0));
}

/// The calls after the last total are no sign of anything.
#[test]
fn only_sessions_with_more_than_their_totals_explain_are_named() {
    let named = |disk: &mut Disk| {
        let mut run = restarted(disk);
        page_reads(&mut run, disk);
        read_all(&mut run, disk)
    };
    let mut disk = Disk::default();
    counted_twice(&mut disk, "s");
    disk.book("fine", NOW, vec![call("x", at(10.0), 100.0), total(at(20.0), MADE, 130.0)]);
    disk.book("fine", NOW, vec![call("y", at(40.0), 9.0)]);
    disk.book("no total", NOW, vec![call("z", at(10.0), 100.0)]);
    assert_eq!(named(&mut disk), ["s"]);
    // As release 0.38.9 leaves it: no model is known of a total.
    for (_, account) in disk.accounts.values_mut() {
        (account.model, account.amounts, account.base_at) = (None, None, None);
    }
    assert_eq!(named(&mut disk), ["s"]);
}

#[test]
fn each_session_named_is_asked_for_once_and_only_of_a_page_that_reads() {
    let mut disk = with_sessions(&["s", "tt"]);
    let mut run = restarted(&mut disk);
    let mut later = 0.0;
    let mut book = |run: &mut Run, disk: &mut Disk| {
        later += 1.0;
        run.send(batch("t", NOW, vec![call(&format!("t {later}"), NOW + later, 1.0)]));
        run.settle(disk);
    };
    book(&mut run, &mut disk);
    assert_eq!((out(&run), checking(&run)), (None, true), "nobody is there to read");
    page_reads(&mut run, &mut disk);
    let first = out(&run);
    assert_eq!(first.as_ref().map(|(_, id)| &id[..]), Some("s"));
    book(&mut run, &mut disk);
    assert_eq!(out(&run), first, "no other one, and not anew");
    assert_eq!(read_all(&mut run, &mut disk), ["s", "tt"]);
    assert_eq!((checking(&run), offers(&run).len()), (false, 2));
    book(&mut run, &mut disk);
    page_reads(&mut run, &mut disk);
    assert_eq!((out(&run), checking(&run)), (None, false), "nor by the next page");
}

#[test]
fn a_store_that_takes_no_change_asks_for_nothing_and_goes_on_with_what_is_left() {
    let mut disk = with_sessions(&["s", "tt", "uuu"]);
    let mut run = restarted(&mut disk);
    trouble(&mut run);
    page_reads(&mut run, &mut disk);
    assert_eq!(out(&run), None);
    assert!(run.timer());
    run.settle(&mut disk);
    read(&mut run, vec![file("s")]);
    run.settle(&mut disk);
    let second = out(&run);
    trouble(&mut run);
    assert_eq!(out(&run), second, "it is being read, and not asked for anew");
    assert!(run.timer());
    run.settle(&mut disk);
    assert_eq!(out(&run), second);
    assert_eq!(read_all(&mut run, &mut disk), ["tt", "uuu"]);
    assert_eq!((checking(&run), offers(&run).len()), (false, 3));
}

#[test]
fn files_that_come_while_the_store_cannot_be_used_are_looked_through_once_it_can() {
    let mut disk = with_sessions(&["s"]);
    let mut run = restarted(&mut disk);
    page_reads(&mut run, &mut disk);
    trouble(&mut run);
    read(&mut run, vec![file("s")]);
    assert_eq!((out(&run), checking(&run)), (None, true));
    assert!(run.timer());
    run.settle(&mut disk);
    assert_eq!((out(&run), checking(&run), offers(&run).len()), (None, false, 1));
}

#[test]
fn a_page_that_comes_anew_is_asked_for_the_same_session_and_the_one_before_no_more() {
    let mut disk = with_sessions(&["s"]);
    let mut run = restarted(&mut disk);
    page_reads(&mut run, &mut disk);
    let (before, _) = out(&run).unwrap();
    page_reads(&mut run, &mut disk);
    let (now, id) = out(&run).unwrap();
    assert_eq!((id.as_str(), before == now), ("s", false));
    let files_read = |attempt: u64, files: Vec<SessionFile>| Event::FilesRead { attempt, files, now: NOW };
    run.send(files_read(before, Vec::new()));
    run.settle(&mut disk);
    assert_eq!((out(&run), checking(&run)), (Some((now, id)), true));
    run.send(files_read(now, vec![file("s")]));
    // Before the first answer was looked through.
    run.send(files_read(now, Vec::new()));
    run.settle(&mut disk);
    assert_eq!((out(&run), checking(&run), offers(&run).len()), (None, false, 1));
}

#[test]
fn the_session_of_every_decision_is_looked_through_once_more() {
    let (mut run, mut disk) = one();
    let kept = Job::Keep(offers(&run));
    let of_its_own = |run: &mut Run, disk: &mut Disk, job: Job| {
        let answer = asked(run, disk, job);
        assert!(matches!(&answer, Answer::Decided(outcome) if outcome.done == [1]), "{answer:?}");
        assert!(checking(run));
        assert_eq!((read_all(run, disk), checking(run)), (vec!["s".to_owned()], false));
    };
    of_its_own(&mut run, &mut disk, kept);
    of_its_own(&mut run, &mut disk, again(1));
    of_its_own(&mut run, &mut disk, Job::Undo(vec![1]));
    // Of a run before this one, which does not name the session.
    let mut run = looked_through(&mut disk);
    of_its_own(&mut run, &mut disk, again(1));
    of_its_own(&mut run, &mut disk, Job::Undo(vec![1]));

    let (mut run, mut disk) = one();
    let offered = apply_all(&run);
    of_its_own(&mut run, &mut disk, offered);
}

#[test]
fn calls_that_cannot_be_read_rest_and_hold_up_no_booking() {
    let unread = |effect: &Effect| matches!(effect, Effect::ReadCalls { .. });
    let mut disk = with_sessions(&["s"]);
    disk.seen.insert(session("t"), MADE);
    let mut run = restarted(&mut disk);
    let book = |run: &mut Run, disk: &mut Disk, id: &str| {
        run.send(batch("t", NOW, vec![call(id, NOW, 1.0)]));
        run.settle_but(disk, None, unread)
    };
    run.send(Event::PageReads { now: NOW });
    assert_eq!(run.settle_but(&mut disk, None, unread), 3);
    assert_eq!((out(&run), book(&mut run, &mut disk, "beside the naming"), disk.output("t")), (None, 0, 1.0));
    assert_eq!((run.rest_over(), run.settle_but(&mut disk, None, unread)), (1, 1), "once more, and it rests again");
    assert_eq!(run.rest_over(), 1);
    run.settle(&mut disk);

    read(&mut run, vec![file("s")]);
    assert_eq!(run.settle_but(&mut disk, None, unread), 3, "what went before does not count");
    assert_eq!((out(&run), book(&mut run, &mut disk, "beside the look"), disk.output("t")), (None, 0, 2.0));
    assert_eq!(run.rest_over(), 1);
    run.settle(&mut disk);
    assert_eq!((out(&run), checking(&run), offers(&run).len()), (None, false, 1), "by the files that came");
}

#[test]
fn a_decision_is_carried_out_while_files_are_being_read() {
    let mut disk = with_sessions(&["s", "tt"]);
    let mut run = restarted(&mut disk);
    page_reads(&mut run, &mut disk);
    read(&mut run, vec![file("s")]);
    run.settle(&mut disk);
    let being_read = out(&run);
    let job = apply_all(&run);
    assert_eq!(asked(&mut run, &mut disk, job), done(&[1], Some("a copy")));
    assert_eq!((disk.output("s"), out(&run)), (170.0, being_read));
    assert_eq!(read_all(&mut run, &mut disk), ["tt", "s"]);
}

/// The look goes by what the store still holds then.
#[test]
fn nothing_old_goes_while_a_session_is_being_read() {
    let mut disk = with_sessions(&["s"]);
    with_old_rows(&mut disk);
    let mut run = looked_through(&mut disk);
    let (kept, late) = (Job::Keep(offers(&run)), apply_all(&run));
    asked(&mut run, &mut disk, kept);
    // It looks through the session by itself, and finds nothing left.
    let answer = asked(&mut run, &mut disk, late);
    assert!(matches!(&answer, Answer::Decided(outcome) if outcome.done.is_empty()), "{answer:?}");
    assert_eq!((old_rows(&disk), out(&run).is_some()), ((1, 1), true));
    read_all(&mut run, &mut disk);
    assert_eq!(old_rows(&disk), (0, 0));
}

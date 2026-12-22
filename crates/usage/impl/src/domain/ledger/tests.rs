use super::*;
use crate::domain::booking::{Kept, KnownCall, KnownTotal, SessionCall, TotalFacts};
use crate::domain::key::Key;
use crate::domain::model::{CallTokens, Tally, TokenCounts, UsageCall};
use keepdeck_fsm::Work;

const MINUTE: f64 = 60_000.0;
/// When the store began to keep totals.
const MADE: f64 = 1_000.0 * 24.0 * 60.0 * MINUTE;

fn session(id: &str) -> Session {
    Session { agent: "claude".into(), id: id.into() }
}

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

fn call(id: &str, at: f64, output: f64) -> UsageCall {
    let tokens = CallTokens { output, ..CallTokens::default() };
    UsageCall { id: id.into(), at, provider: "anthropic".into(), model: "opus".into(), mode: None, tokens, tally: None }
}

fn total(at: f64, began: f64, output: f64) -> UsageCall {
    UsageCall { tally: Some(Tally { began }), ..call("total", at, output) }
}

fn batch(id: &str, at: f64, calls: Vec<UsageCall>) -> Event {
    Event::Arrived(Box::new(Batch { agent: "claude".into(), session: id.into(), place: place(), captured_at: at, calls }))
}

fn refused() -> Trouble {
    Trouble { code: TroubleCode::Refused, why: "disk I/O error".into() }
}

type Remembered = (Session, f64, String, TokenCounts);

/// The store as it lies on disk: it takes a write whole, and only at the
/// mark it was decided on.
#[derive(Clone, Debug, Default)]
struct Disk {
    revision: i64,
    version: i64,
    seen: BTreeMap<Session, f64>,
    calls: BTreeMap<Key, Remembered>,
    totals: BTreeMap<Key, (Session, f64, KnownTotal)>,
    buckets: BTreeMap<(Session, Slot), Bucket>,
    unreadable: BTreeMap<(Session, Slot), i64>,
    count_sum: Option<i64>,
    aside: Vec<Arc<Batch>>,
    rows_aside: u64,
    journal: Journal,
    looked: Looked,
    pruned: Vec<f64>,
}

impl Disk {
    fn mark(&self) -> Mark {
        Mark { revision: self.revision, version: self.version }
    }

    fn contents(&self) -> Contents {
        let spent = |session: &Session, first_seen: f64| Spent {
            first_seen,
            newest_call: self.calls.values().filter(|call| call.0 == *session).map(|call| call.1).reduce(f64::max),
            buckets: self.buckets.iter().filter(|((of, _), _)| of == session).map(|((_, slot), bucket)| (slot.clone(), bucket.clone())).collect(),
        };
        Contents {
            sessions: self.seen.iter().map(|(session, at)| (session.clone(), Arc::new(spent(session, *at)))).collect(),
            unreadable: self.unreadable.clone(),
            count_sum: self.count_sum,
            journal: Arc::new(self.journal.clone()),
            catalogue: self.looked.clone(),
            totals_since: MADE,
            per_model_since: None,
            complete: true,
            held_back: self.aside.len() as u64 + self.rows_aside,
        }
    }

    fn facts(&self, session: &Session, needs: &Needs) -> Facts {
        let known = |key: &Key| {
            let (of, at, model, tokens) = self.calls.get(key)?;
            Some((*key, Kept::Whole(KnownCall { ours: of == session, at: *at, model: Some(model.clone()), tokens: tokens.clone() })))
        };
        let mut facts = Facts { calls: needs.calls.iter().filter_map(known).collect(), ..Facts::default() };
        for need in &needs.totals {
            let last = self.totals.get(&need.key).map(|(_, _, last)| last.clone());
            let from = last.as_ref().map_or(need.from, |last| last.at);
            for (key, (of, at, model, tokens)) in &self.calls {
                if of == session && *model == need.model && *at > from {
                    facts.session_calls.push(SessionCall { key: *key, at: *at, model: model.clone(), tokens: Kept::Whole(tokens.clone()) });
                }
            }
            let inherited = self.totals.values().any(|(of, began, _)| of != session && *began == need.began);
            facts.totals.insert(need.key, TotalFacts { last: last.map(Kept::Whole), inherited });
        }
        facts
    }

    /// Whether the write landed.
    fn write(&mut self, mark: Mark, write: &Write, count_sum: Option<i64>) -> bool {
        if mark != self.mark() {
            return false;
        }
        self.revision += 1;
        self.count_sum = count_sum.or(self.count_sum);
        match write {
            Write::Seen(seen) => {
                for (session, at) in seen {
                    self.seen.entry(session.clone()).or_insert(*at);
                }
            }
            Write::Book(booking) => {
                for call in &booking.changes.calls {
                    let new = (booking.session.clone(), call.at, call.model.clone(), call.tokens.clone());
                    self.calls.entry(call.key).and_modify(|held| held.3 = call.tokens.clone()).or_insert(new);
                }
                for total in &booking.changes.totals {
                    self.totals.insert(total.key, (booking.session.clone(), total.began, total.last.clone()));
                }
                for (slot, bucket) in &booking.buckets {
                    self.buckets.insert((booking.session.clone(), slot.clone()), bucket.clone());
                }
            }
            Write::SetBatchAside(batch) => self.aside.push(batch.clone()),
            Write::SetBucketsAside(slots) => {
                self.unreadable.retain(|at, _| !slots.contains(at));
                self.rows_aside += slots.len() as u64;
            }
            Write::Recount => {}
            Write::Prices { rows, looked } => {
                self.journal = self.journal.with(rows);
                self.looked = looked.clone();
            }
            Write::Prune { before } => self.pruned.push(*before),
        }
        true
    }

    /// A build that knows neither the revision nor the sum books a call.
    fn older_build_books(&mut self, id: &str, call: &UsageCall) {
        let session = session(id);
        let first_seen = *self.seen.entry(session.clone()).or_insert(MADE);
        let batch = Batch { agent: "claude".into(), session: id.into(), place: place(), captured_at: call.at, calls: vec![call.clone()] };
        let facts = self.facts(&session, &Needs::of(&batch));
        let changes = decide(&batch, Since { first_seen, totals: MADE }, &facts, &self.journal);
        let mut buckets = BTreeMap::new();
        for entry in &changes.entries {
            let slot = Slot::of(entry);
            buckets.insert(slot.clone(), Bucket::with(self.buckets.get(&(session.clone(), slot)), entry, &batch.place));
        }
        let revision = self.revision;
        let booking = Booking { session, place: place(), captured_at: call.at, changes, buckets };
        assert!(self.write(self.mark(), &Write::Book(Box::new(booking)), None));
        self.revision = revision;
        self.version += 1;
    }

    /// Output tokens booked for the session.
    fn output(&self, id: &str) -> f64 {
        self.buckets.iter().filter(|((of, _), _)| of.id == id).filter_map(|(_, bucket)| bucket.tokens.output).sum()
    }
}

/// The machine as the runtime runs it: work begins once, when it is first
/// owed, and a timer lives while its state does.
#[derive(Default)]
struct Run {
    state: State,
    owed: Vec<Work<Effect, Event>>,
    /// Handed to the store, in order, not carried out yet.
    todo: VecDeque<Effect>,
    /// Told to whoever listens.
    told: Vec<Effect>,
    sent: u32,
}

impl Run {
    fn started() -> Run {
        let mut run = Run::default();
        run.owe();
        run
    }

    fn owe(&mut self) {
        let owed: Vec<_> = work(&self.state).into_iter().collect();
        for work in &owed {
            if let (Work::Run(effect), false) = (work, self.owed.contains(work)) {
                self.todo.push_back(effect.clone());
            }
        }
        self.owed = owed;
    }

    /// An event, and for calls the quarter second they gather in: what
    /// becomes of a batch begins after it.
    fn send(&mut self, event: Event) {
        let arrived = matches!(event, Event::Arrived(_));
        self.hear(event);
        if let (true, Some(Waiting { turn: Turn::Gathering(ticket), .. })) = (arrived, self.state.queue.back()) {
            self.hear(Event::Gathered(*ticket));
        }
    }

    fn hear(&mut self, event: Event) {
        self.sent += 1;
        assert!(self.sent < 5_000, "it never comes to rest: {:?}", self.state.store);
        let next = update(&self.state, event);
        self.state = next.state.unwrap_or_else(|| self.state.clone());
        self.told.extend(next.effects);
        self.owe();
    }

    /// Carry out the next effect on `disk`; its answer.
    fn carry_out(&mut self, disk: &mut Disk) -> Option<Event> {
        Some(match self.todo.pop_front()? {
            Effect::Prepare { ticket } => Event::Prepared { ticket, limited: None },
            Effect::Load { ticket } => Event::Loaded { ticket, mark: disk.mark(), contents: Box::new(disk.contents()) },
            Effect::ReadFacts { ticket, session, needs } => Event::Facts { ticket, facts: disk.facts(&session, &needs) },
            Effect::Write { ticket, mark, write, count_sum } => match disk.write(mark, &write, count_sum) {
                true => Event::Landed { ticket, mark: disk.mark() },
                false => Event::Refused { ticket },
            },
            told @ Effect::ReadFrom { .. } => unreachable!("not work: {told:?}"),
        })
    }

    /// Everything the machine asks for is done, until it asks for nothing.
    fn settle(&mut self, disk: &mut Disk) {
        self.settle_but(disk, None, |_| false);
    }

    /// The same, but what `fails` picks is not done, for `trouble` of the
    /// store or none of it; how often that was.
    fn settle_but(&mut self, disk: &mut Disk, trouble: Option<Trouble>, fails: impl Fn(&Effect) -> bool) -> usize {
        let mut failures = 0;
        while let Some(effect) = self.todo.front() {
            let answer = if fails(effect) {
                self.todo.pop_front();
                failures += 1;
                Event::Failed { ticket: self.ticket(), store: trouble.clone() }
            } else {
                self.carry_out(disk).unwrap()
            };
            self.send(answer);
        }
        failures
    }

    /// Ten minutes go by.
    fn rest_over(&mut self) -> usize {
        let due: Vec<_> = self.rests();
        for event in &due {
            self.send(event.clone());
        }
        due.len()
    }

    fn rests(&self) -> Vec<Event> {
        let rests = self.owed.iter().filter_map(|work| match work {
            Work::After(REST, event @ Event::RestOver(_)) => Some(event.clone()),
            _ => None,
        });
        rests.collect()
    }

    /// The timer of what it is about goes off.
    fn timer(&mut self) -> bool {
        let due = self.owed.iter().find_map(|work| match work {
            Work::After(_, Event::RestOver(_)) | Work::Run(_) => None,
            Work::After(_, event) => Some(event.clone()),
        });
        due.is_some_and(|event| {
            self.send(event);
            true
        })
    }

    fn ticket(&self) -> u64 {
        self.state.flight.as_ref().expect("something is under way").ticket
    }

    fn matches(&self, disk: &Disk) {
        assert_eq!(self.state.contents.as_ref(), Some(&disk.contents()), "memory is what a fresh load gives");
    }
}

/// A machine at rest on an empty store.
fn ready() -> (Run, Disk) {
    let (mut run, mut disk) = (Run::started(), Disk::default());
    run.settle(&mut disk);
    (run, disk)
}

/// The same, with the session seen.
fn bound(id: &str) -> (Run, Disk) {
    let (mut run, mut disk) = ready();
    run.send(Event::Bound { session: session(id), at: MADE });
    run.settle(&mut disk);
    (run, disk)
}

const AT: f64 = MADE + 10.0 * MINUTE;

/// The facts asked for the call `id` alone.
fn facts_of(id: &'static str) -> impl Fn(&Effect) -> bool {
    move |effect| matches!(effect, Effect::ReadFacts { needs, .. } if needs.calls == [Key::of_call("claude", id)])
}

fn writes(which: impl Fn(&Write) -> bool) -> impl Fn(&Effect) -> bool {
    move |effect| matches!(effect, Effect::Write { write, .. } if which(write))
}

/// Up to the write of a batch of 100, not carried out.
fn about_to_write() -> (Run, Disk) {
    let (mut run, mut disk) = bound("s");
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    let facts = run.carry_out(&mut disk).unwrap();
    run.send(facts);
    assert!(matches!(run.todo.front(), Some(Effect::Write { write, .. }) if matches!(**write, Write::Book(_))), "{:?}", run.todo);
    (run, disk)
}

#[test]
fn a_batch_is_shown_only_once_its_write_has_landed() {
    let (mut run, mut disk) = about_to_write();
    let landed = run.carry_out(&mut disk).unwrap();
    assert!(run.state.contents().unwrap().sessions[&session("s")].buckets.is_empty(), "written, and not heard of yet");
    run.send(landed);
    run.matches(&disk);
    assert_eq!(disk.output("s"), 100.0);
}

/// A total that comes ahead of a call it holds is set against it all the
/// same: a subagent's file is read right behind its parent's.
#[test]
fn the_calls_a_pane_reports_in_a_quarter_second_are_one_batch() {
    let (mut run, mut disk) = bound("s");
    run.hear(batch("s", AT, vec![total(AT, MADE, 130.0)]));
    run.hear(batch("t", AT, vec![call("t", AT + 1.0, 5.0)]));
    run.hear(batch("s", AT + 100.0, vec![call("a", AT - 1.0, 100.0)]));
    run.settle(&mut disk);
    assert_eq!((run.state.status().waiting, run.state.status().delayed, disk.output("s")), (2, 0, 0.0), "they gather");
    assert_eq!(run.owed.iter().filter(|work| matches!(work, Work::After(GATHERING, Event::Gathered(_)))).count(), 2);
    let Turn::Gathering(ticket) = run.state.queue[0].turn else { panic!("{:?}", run.state.queue) };
    run.hear(Event::Gathered(ticket));
    run.settle(&mut disk);
    assert_eq!((run.state.status().waiting, disk.output("s"), disk.output("t")), (1, 130.0, 0.0), "each in its own time");
    run.hear(batch("s", AT + 300.0, vec![call("b", AT + 300.0, 7.0)]));
    assert_eq!(run.state.queue.len(), 2, "what comes later is the next batch");
}

#[test]
fn two_panes_on_one_session_gather_apart_and_each_calls_place_is_its_own() {
    let (mut run, mut disk) = bound("s");
    let from = |pane: &str, id: &str| {
        let place = Place { pane_id: pane.into(), ..place() };
        Event::Arrived(Box::new(Batch { agent: "claude".into(), session: "s".into(), place, captured_at: AT, calls: vec![call(id, AT, 5.0)] }))
    };
    for (pane, id) in [("pane-1", "a"), ("pane-2", "b"), ("pane-1", "c")] {
        run.hear(from(pane, id));
    }
    let gathered = run.state.queue.iter().map(|waiting| (waiting.batch.place.pane_id.as_str(), waiting.batch.calls.len()));
    assert_eq!(gathered.collect::<Vec<_>>(), [("pane-1", 2), ("pane-2", 1)]);
    while run.timer() {
        run.settle(&mut disk);
    }
    assert_eq!((run.state.status().waiting, disk.output("s")), (0, 15.0));
}

#[test]
fn a_write_whose_answer_never_comes_is_decided_again_and_booked_once() {
    let (mut run, mut disk) = about_to_write();
    run.carry_out(&mut disk);
    assert!(run.timer(), "it is given up on");
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("s"), run.state.status().waiting), (100.0, 0));
}

#[test]
fn a_write_that_never_landed_is_decided_again_and_booked_once() {
    let (mut run, mut disk) = about_to_write();
    run.todo.clear();
    assert!(run.timer());
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("s"), run.state.status().waiting), (100.0, 0));
}

#[test]
fn an_answer_that_comes_too_late_changes_nothing() {
    let (mut run, mut disk) = about_to_write();
    let late = run.carry_out(&mut disk).unwrap();
    assert!(run.timer());
    run.settle(&mut disk);
    run.send(batch("s", AT, vec![call("b", AT, 7.0)]));
    let ticket = run.ticket();
    run.send(late);
    assert_eq!(run.ticket(), ticket, "what is under way goes on");
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!(disk.output("s"), 107.0);
}

#[test]
fn a_write_given_up_on_that_is_carried_out_later_after_all_changes_nothing() {
    let (mut run, mut disk) = about_to_write();
    let slow = run.todo.pop_front().unwrap();
    assert!(run.timer());
    run.settle(&mut disk);
    run.send(batch("s", AT, vec![call("b", AT, 7.0)]));
    run.settle(&mut disk);
    run.todo.push_back(slow);
    let answer = run.carry_out(&mut disk).unwrap();
    assert!(matches!(answer, Event::Refused { .. }), "{answer:?}");
    run.send(answer);
    run.matches(&disk);
    assert_eq!(disk.output("s"), 107.0, "its bucket is not put back over the newer one");
}

#[test]
fn what_another_build_books_between_the_facts_and_the_write_is_kept() {
    let (mut run, mut disk) = about_to_write();
    disk.older_build_books("s", &call("theirs", AT, 30.0));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!(disk.output("s"), 130.0);
    assert_eq!(disk.count_sum, Some(2), "and the sum is right again");
}

#[test]
fn an_older_build_that_booked_between_two_starts_is_noticed() {
    let (_, mut disk) = bound("s");
    disk.older_build_books("s", &call("theirs", AT, 30.0));
    let mut run = Run::started();
    for _ in 0..2 {
        let answer = run.carry_out(&mut disk).unwrap();
        run.send(answer);
    }
    assert!(matches!(run.todo.front(), Some(Effect::Write { write, .. }) if **write == Write::Recount), "{:?}", run.todo);
    run.settle(&mut disk);
    assert_eq!(disk.count_sum, Some(1));
}

#[test]
fn a_recount_that_failed_stays_owed_whatever_is_written_meanwhile() {
    let mut disk = with_unreadable("s");
    let mut run = Run::started();
    let recount = |write: &Write| matches!(write, Write::Recount);
    run.send(batch("other", AT, vec![call("ours", AT, 9.0)]));
    assert_eq!(run.settle_but(&mut disk, None, writes(recount)), 3);
    assert_eq!((disk.output("other"), disk.rows_aside), (9.0, 0), "calls go on; no count is taken away");
    assert_ne!(disk.count_sum, Some(disk.contents().counted()));
    run.matches(&disk);
    let mut run = Run::started();
    let mut recounts = 0;
    while let Some(effect) = run.todo.front() {
        recounts += usize::from(writes(recount)(effect));
        let answer = run.carry_out(&mut disk).unwrap();
        run.send(answer);
    }
    assert_eq!((recounts, disk.count_sum, disk.rows_aside), (1, Some(disk.contents().counted()), 1));
}

#[test]
fn a_file_read_again_is_a_sight_of_its_session() {
    let (mut run, mut disk) = ready();
    run.send(Event::ReadAgain { ask: Ask(1), session: session("found"), seen: AT, now: AT });
    run.send(batch("found", AT + 2.0 * MINUTE, vec![call("a", AT + MINUTE, 7.0)]));
    run.settle(&mut disk);
    assert_eq!((disk.seen[&session("found")], disk.output("found")), (AT, 7.0));
}

#[test]
fn the_earliest_sight_counts_until_one_is_kept() {
    let (mut run, mut disk) = (Run::started(), Disk::default());
    for at in [AT, MADE, AT + MINUTE] {
        run.send(Event::Bound { session: session("s"), at });
    }
    run.settle(&mut disk);
    run.send(Event::Bound { session: session("s"), at: MADE - MINUTE });
    run.settle(&mut disk);
    assert_eq!(disk.seen[&session("s")], MADE);
    run.matches(&disk);
}

#[test]
fn a_first_sight_is_kept_ahead_of_the_batches_that_wait_and_never_moves() {
    let (mut run, mut disk) = (Run::started(), Disk::default());
    run.send(Event::Bound { session: session("s"), at: MADE });
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    // Gathered from AT on: the first was made before it arrived.
    run.send(batch("t", AT, vec![call("t", AT - 1.0, 5.0), call("t2", AT + 100.0, 1.0)]));
    run.send(Event::Bound { session: session("s"), at: AT + MINUTE });
    let mut booked = 0;
    while let Some(effect) = run.todo.front().cloned() {
        if let Effect::Write { write, .. } = effect {
            match &*write {
                Write::Seen(_) => assert_eq!(booked, 0, "ahead of every batch"),
                Write::Book(_) => booked += 1,
                _ => {}
            }
        }
        let answer = run.carry_out(&mut disk).unwrap();
        run.send(answer);
    }
    assert_eq!(booked, 2);
    assert_eq!(disk.seen, BTreeMap::from([(session("s"), MADE), (session("t"), AT)]), "one never bound is seen as its first call arrives");
    assert_eq!((disk.output("s"), disk.output("t")), (100.0, 1.0));
}

#[test]
fn a_batch_that_always_fails_is_set_aside_at_its_later_try_and_not_before() {
    let (mut run, mut disk) = bound("s");
    run.send(batch("s", AT, vec![call("bad", AT, 100.0)]));
    run.send(batch("s", AT, vec![call("good", AT, 7.0)]));
    assert_eq!(run.settle_but(&mut disk, None, facts_of("bad")), 3);
    assert_eq!((disk.aside.len(), disk.output("s"), run.state.status().waiting), (0, 0.0, 2), "it rests, and its session with it");
    assert_eq!(run.rest_over(), 1);
    assert_eq!(run.settle_but(&mut disk, None, facts_of("bad")), 1);
    assert_eq!((disk.aside.len(), disk.aside[0].calls[0].id.as_str()), (1, "bad"));
    assert_eq!((disk.output("s"), run.state.status().waiting, run.state.status().held_back), (7.0, 0, 1));
    run.matches(&disk);
}

#[test]
fn a_batch_that_fails_for_a_moment_is_booked_later_and_others_meanwhile() {
    let (mut run, mut disk) = bound("s");
    run.send(Event::Bound { session: session("t"), at: MADE });
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    run.settle_but(&mut disk, None, facts_of("a"));
    run.send(batch("t", AT, vec![call("t", AT, 7.0)]));
    run.settle(&mut disk);
    assert_eq!((disk.output("s"), disk.output("t")), (0.0, 7.0));
    run.rest_over();
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("s"), disk.aside.len(), run.rests().len()), (100.0, 0, 0));
}

#[test]
fn a_batch_that_cannot_be_set_aside_either_has_one_try_more_each_time() {
    let (mut run, mut disk) = bound("s");
    run.send(batch("s", AT, vec![call("bad", AT, 100.0)]));
    let fails = |effect: &Effect| facts_of("bad")(effect) || writes(|write| matches!(write, Write::SetBatchAside(_)))(effect);
    assert_eq!(run.settle_but(&mut disk, None, fails), 3);
    for _ in 0..3 {
        run.rest_over();
        assert_eq!(run.settle_but(&mut disk, None, fails), 2, "booking it, then setting it aside");
    }
    run.rest_over();
    run.settle(&mut disk);
    assert_eq!((disk.output("s"), disk.aside.len()), (100.0, 0));
}

#[test]
fn a_batch_whose_last_write_landed_unheard_is_not_set_aside_as_well() {
    let (mut run, mut disk) = bound("s");
    run.send(batch("s", AT, vec![call("a", AT, 100.0), total(AT, MADE, 130.0)]));
    run.send(batch("s", AT + 1.0, vec![call("b", AT + 1.0, 10.0)]));
    let books = writes(|write| matches!(write, Write::Book(_)));
    assert_eq!(run.settle_but(&mut disk, None, &books), 3);
    assert_eq!(run.rest_over(), 1);
    while !run.todo.front().is_some_and(&books) {
        let answer = run.carry_out(&mut disk).unwrap();
        run.send(answer);
    }
    run.carry_out(&mut disk).unwrap();
    run.send(Event::NoAnswer(run.ticket()));
    run.settle(&mut disk);
    assert_eq!((disk.output("s"), disk.aside.len(), run.state.queue.len()), (140.0, 0, 0));
    assert_eq!(run.state.status().held_back, 0);
    run.matches(&disk);
}

#[test]
fn a_rest_is_not_begun_anew_by_what_goes_on_meanwhile() {
    let (mut run, mut disk) = bound("s");
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    run.settle_but(&mut disk, None, facts_of("a"));
    let resting = run.rests();
    assert_eq!(resting.len(), 1);
    run.send(batch("t", AT, vec![call("t", AT + 1.0, 7.0)]));
    disk.older_build_books("elsewhere", &call("e", AT, 1.0));
    while !run.todo.is_empty() {
        let answer = run.carry_out(&mut disk).unwrap();
        run.send(answer);
        assert_eq!(run.rests(), resting, "at {:?}", run.state.store);
    }
}

#[test]
fn each_rest_is_over_in_its_own_time() {
    let (mut run, mut disk) = bound("s");
    run.send(Event::Bound { session: session("t"), at: MADE });
    run.settle(&mut disk);
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    run.send(batch("t", AT, vec![call("b", AT, 10.0)]));
    let both = |effect: &Effect| facts_of("a")(effect) || facts_of("b")(effect);
    run.settle_but(&mut disk, None, both);
    let rests = run.rests();
    assert_eq!(rests.len(), 2);
    run.send(rests[0].clone());
    run.settle(&mut disk);
    assert_eq!((disk.output("s"), disk.output("t")), (100.0, 0.0), "the other still rests");
    assert_eq!(run.rests(), rests[1..]);
}

#[test]
fn failures_are_forgotten_once_what_failed_is_found_done() {
    let (mut run, mut disk) = ready();
    run.send(Event::Bound { session: session("s"), at: MADE });
    run.carry_out(&mut disk).unwrap();
    run.send(Event::NoAnswer(run.ticket()));
    run.settle(&mut disk);
    assert!(disk.seen.contains_key(&session("s")), "it landed unheard");
    run.send(Event::Bound { session: session("t"), at: MADE });
    let left = std::cell::Cell::new(TRIES - 1);
    let seen = writes(|write| matches!(write, Write::Seen(_)));
    let failures = run.settle_but(&mut disk, None, |effect| {
        let fails = seen(effect) && left.get() > 0;
        left.set(left.get() - u32::from(fails));
        fails
    });
    assert_eq!((failures, run.rests()), (2, vec![]), "another sight has all its tries");
    assert!(disk.seen.contains_key(&session("t")));
}

#[test]
fn a_full_disk_counts_against_no_batch() {
    let (mut run, mut disk) = bound("s");
    let full = Trouble { code: TroubleCode::Full, why: "database or disk is full".into() };
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    for _ in 0..30 {
        assert_eq!(run.settle_but(&mut disk, Some(full.clone()), writes(|_| true)), 1);
        assert_eq!((run.state.status().trouble, run.rest_over()), (Some(full.clone()), 0));
        assert!(run.timer());
        let status = run.state.status();
        assert_eq!((status.trouble, status.delayed), (Some(full.clone()), 1), "it is not over because it is tried again");
    }
    run.settle(&mut disk);
    run.matches(&disk);
    let status = run.state.status();
    assert_eq!((disk.output("s"), disk.aside.len(), status.trouble, status.delayed), (100.0, 0, None, 0));
}

#[test]
fn a_write_that_stays_silent_every_time_does_not_hold_up_the_others() {
    let (mut run, mut disk) = bound("s");
    run.send(Event::Bound { session: session("t"), at: MADE });
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    run.send(batch("t", AT, vec![call("t", AT, 7.0)]));
    let mut silences = 0;
    while let Some(effect) = run.todo.front() {
        if writes(|write| matches!(write, Write::Book(booking) if booking.session.id == "s"))(effect) {
            run.todo.pop_front();
            silences += 1;
            assert!(run.timer());
        } else {
            let answer = run.carry_out(&mut disk).unwrap();
            run.send(answer);
        }
    }
    assert_eq!((silences, disk.output("t"), run.rests().len()), (3, 7.0, 1));
}

#[test]
fn a_store_that_refuses_again_and_again_is_not_loaded_without_a_pause() {
    let (mut run, mut disk) = bound("s");
    run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
    let mut loads = 0;
    while let Some(effect) = run.todo.front() {
        match effect {
            Effect::Write { .. } => disk.version += 1,
            Effect::Load { .. } => loads += 1,
            _ => {}
        }
        let answer = run.carry_out(&mut disk).unwrap();
        run.send(answer);
    }
    assert_eq!((loads, run.state.status().trouble.map(|trouble| trouble.code)), (2, Some(TroubleCode::Busy)));
    assert!(run.timer());
    run.settle(&mut disk);
    assert_eq!((disk.output("s"), run.state.refusals), (100.0, 0));
}

#[test]
fn a_store_put_in_its_place_gets_the_first_sights_the_waiting_batches_need() {
    let (mut run, _) = about_to_write();
    let mut other = Disk { version: 7, ..Disk::default() };
    run.settle(&mut other);
    run.matches(&other);
    assert_eq!((other.seen[&session("s")], other.output("s")), (MADE, 100.0), "as it was known before");
}

#[test]
fn a_store_put_in_its_place_gets_the_sights_of_sessions_nothing_waits_for_too() {
    let (mut run, mut disk) = (Run::started(), Disk::default());
    disk.seen.extend([(session("early"), MADE), (session("later"), MADE)]);
    run.send(Event::Bound { session: session("early"), at: AT });
    run.settle(&mut disk);
    run.send(Event::Bound { session: session("later"), at: MADE - MINUTE });
    run.send(batch("t", AT, vec![call("t", AT + 1.0, 1.0)]));
    let mut other = Disk { version: 7, ..Disk::default() };
    run.settle(&mut other);
    let as_it_was_dated = [(session("early"), MADE), (session("later"), MADE), (session("t"), AT)];
    assert_eq!(other.seen, BTreeMap::from(as_it_was_dated));
}

#[test]
fn first_sights_that_could_not_be_kept_hold_back_their_sessions_until_a_later_try() {
    let (mut run, mut disk) = ready();
    run.send(Event::Bound { session: session("s"), at: MADE });
    run.send(batch("s", AT, vec![call("a", AT, 7.0)]));
    let seen = |write: &Write| matches!(write, Write::Seen(_));
    assert_eq!(run.settle_but(&mut disk, None, writes(seen)), 3);
    run.send(Event::Bound { session: session("t"), at: AT });
    assert_eq!((run.todo.len(), run.state.status().waiting), (0, 1));
    run.rest_over();
    assert_eq!(run.settle_but(&mut disk, None, writes(seen)), 1, "one try, not three");
    run.rest_over();
    run.settle(&mut disk);
    assert_eq!((disk.seen.len(), disk.output("s")), (2, 7.0));
}

/// A machine that could make no good copy, on `disk`.
fn limited(disk: &mut Disk) -> Run {
    let mut run = Run::started();
    run.todo.clear();
    run.send(Event::Prepared { ticket: 0, limited: Some(NoBackup::Unsound) });
    run.settle(disk);
    run
}

#[test]
fn where_nothing_can_be_set_aside_a_batch_that_fails_has_one_try_each_time() {
    let (_, mut disk) = bound("s");
    let mut run = limited(&mut disk);
    run.send(batch("s", AT, vec![call("bad", AT, 100.0)]));
    assert_eq!(run.settle_but(&mut disk, None, facts_of("bad")), 3);
    for _ in 0..3 {
        run.rest_over();
        assert_eq!(run.settle_but(&mut disk, None, facts_of("bad")), 1);
    }
    assert_eq!((disk.aside.len(), run.state.status().waiting), (0, 1));
}

/// A bucket at `AT` that cannot be read.
fn with_unreadable(id: &str) -> Disk {
    let (_, mut disk) = bound(id);
    disk.seen.insert(session("other"), MADE);
    disk.older_build_books(id, &call("old", AT, 50.0));
    let (at, bucket) = disk.buckets.pop_first().unwrap();
    disk.unreadable.insert(at, bucket.count);
    disk
}

#[test]
fn a_bucket_that_cannot_be_read_is_set_aside_and_a_fresh_one_booked() {
    let mut disk = with_unreadable("s");
    let mut run = Run::started();
    run.send(batch("s", AT, vec![call("a", AT, 7.0)]));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("s"), disk.rows_aside, disk.count_sum), (7.0, 1, Some(1)));
}

#[test]
fn a_batch_goes_on_once_the_bucket_it_waited_for_is_set_aside_after_all() {
    let mut disk = with_unreadable("s");
    let mut run = Run::started();
    run.send(batch("s", AT, vec![call("a", AT, 7.0)]));
    run.settle_but(&mut disk, None, writes(|write| matches!(write, Write::SetBucketsAside(_))));
    assert_eq!((disk.output("s"), run.state.status().waiting), (0.0, 1));
    run.rest_over();
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!(disk.output("s"), 7.0);
}

#[test]
fn where_nothing_can_be_set_aside_a_batch_waits_with_its_session_and_the_others_go_on() {
    let mut disk = with_unreadable("s");
    let mut run = limited(&mut disk);
    run.send(batch("s", AT, vec![call("a", AT, 7.0)]));
    run.send(batch("s", AT + 60.0 * MINUTE, vec![call("later", AT + 60.0 * MINUTE, 1.0)]));
    run.send(batch("other", AT, vec![call("theirs", AT, 9.0)]));
    run.settle(&mut disk);
    let status = run.state.status();
    assert_eq!((status.waiting, status.delayed, status.held_back, status.limited), (2, 2, 0, Some(NoBackup::Unsound)));
    assert_eq!((disk.output("s"), disk.output("other")), (0.0, 9.0));
}

#[test]
fn a_store_that_takes_no_write_is_tried_again_and_loses_no_batch() {
    let (mut run, mut disk) = about_to_write();
    run.todo.clear();
    run.send(Event::Failed { ticket: run.ticket(), store: Some(refused()) });
    assert_eq!(run.state.status().trouble, Some(refused()));
    assert!(run.state.contents().is_some(), "what was read is still shown");
    run.send(batch("s", AT, vec![call("b", AT, 7.0)]));
    assert_eq!((run.todo.len(), run.state.status().waiting), (0, 2));
    assert!(run.timer(), "tried again after a pause");
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("s"), run.state.status().trouble), (107.0, None));
}

#[test]
fn a_trouble_is_over_once_the_store_is_read_and_nothing_is_owed() {
    let mut run = Run::default();
    let mut disk = Disk::default();
    run.send(Event::NotLoaded { ticket: 0, trouble: refused() });
    assert_eq!(run.state.status().trouble, Some(refused()));
    assert!(run.timer());
    assert_eq!(run.state.status().trouble, Some(refused()), "not known yet");
    run.settle(&mut disk);
    assert_eq!(run.state.status().trouble, None);
}

#[test]
fn a_trouble_that_is_over_makes_no_later_pause_longer() {
    let mut run = Run::default();
    let mut disk = Disk::default();
    let pause = |run: &Run| run.owed.iter().find_map(|work| match work {
        Work::After(delay, Event::RetryDue(_)) => Some(delay.as_secs()),
        _ => None,
    });
    let mut pauses = Vec::new();
    for round in 0..3 {
        if round == 2 {
            run.settle(&mut disk);
            run.send(batch("s", AT, vec![call("a", AT, 100.0)]));
            let ticket = run.ticket();
            run.todo.clear();
            run.send(Event::Failed { ticket, store: Some(refused()) });
        } else {
            let (Store::Preparing { ticket } | Store::Loading { ticket }) = run.state.store else { panic!("{:?}", run.state.store) };
            run.todo.clear();
            run.send(Event::NotLoaded { ticket, trouble: refused() });
        }
        pauses.extend(pause(&run));
        run.timer();
    }
    assert_eq!(pauses, [5, 15, 5], "the store was read, and nothing was owed, before the last");
}

#[test]
fn the_pauses_grow_until_a_write_lands() {
    let (mut run, mut disk) = about_to_write();
    let mut pauses = Vec::new();
    for round in 0..6 {
        if round == 5 {
            run.settle(&mut disk);
            run.send(batch("s", AT, vec![call("b", AT, 7.0)]));
        }
        run.todo.clear();
        run.send(Event::Failed { ticket: run.ticket(), store: Some(refused()) });
        pauses.extend(run.owed.iter().filter_map(|work| match work {
            Work::After(delay, _) => Some(delay.as_secs()),
            Work::Run(_) => None,
        }));
        run.timer();
        for _ in 0..2 {
            let answer = run.carry_out(&mut disk).unwrap();
            run.send(answer);
        }
    }
    assert_eq!(pauses, [5, 15, 30, 60, 60, 5], "one landed before the last");
}

#[test]
fn a_store_that_cannot_be_opened_says_why_and_shows_no_figures() {
    let mut run = Run::started();
    let gone = Trouble { code: TroubleCode::Gone, why: String::new() };
    run.send(Event::NotLoaded { ticket: 0, trouble: gone.clone() });
    assert_eq!((run.state.status().loading, run.state.status().trouble), (true, Some(gone)));
    run.todo.clear();
    run.timer();
    assert!(matches!(run.todo.front(), Some(Effect::Prepare { .. })), "it is prepared before it is loaded");
}

/// From when a file of the session is read again at `now`, by a page that
/// sees it at `AT`.
fn read_from(run: &mut Run, id: &str, now: f64) -> Option<f64> {
    run.told.clear();
    run.send(Event::ReadAgain { ask: Ask(1), session: session(id), seen: AT, now });
    match run.told[..] {
        [Effect::ReadFrom { ask: Ask(1), at }] => Some(at),
        _ => None,
    }
}

const DAY: f64 = 24.0 * 60.0 * MINUTE;

/// A run after a restart, on what `disk` kept.
fn restarted(disk: &mut Disk) -> Run {
    let mut run = Run::started();
    run.settle(disk);
    run
}

#[test]
fn a_call_dated_ahead_of_the_clock_does_not_say_how_far_a_file_was_read() {
    let (mut run, mut disk) = bound("s");
    let now = AT + 60.0 * MINUTE;
    let (read, ahead) = (call("read", AT, 1.0), call("ahead", now + DAY, 10.0));
    run.send(batch("s", now, vec![read.clone(), ahead.clone()]));
    run.settle(&mut disk);
    let mut run = restarted(&mut disk);
    assert_eq!(read_from(&mut run, "s", now), Some(MADE), "from the first sight");
    run.send(batch("s", now, vec![read, call("missed", AT + MINUTE, 100.0), ahead]));
    run.settle(&mut disk);
    assert_eq!(disk.output("s"), 111.0, "what is read again counts nothing");
    assert_eq!(read_from(&mut restarted(&mut disk), "s", now + DAY), Some(now + DAY - CATCH_UP_MS), "its date has come");
}

#[test]
fn a_clock_set_back_reads_a_file_again_from_its_first_sight() {
    let (mut run, mut disk) = bound("s");
    let newest = AT + 60.0 * MINUTE;
    run.send(batch("s", newest, vec![call("a", newest, 1.0)]));
    run.settle(&mut disk);
    let mut run = restarted(&mut disk);
    assert_eq!(read_from(&mut run, "s", newest), Some(newest - CATCH_UP_MS));
    assert_eq!(read_from(&mut run, "s", newest - 60.0 * MINUTE), Some(MADE));
}

#[test]
fn a_file_with_a_call_dated_ahead_is_read_again_at_most_to_the_horizon() {
    let (mut run, mut disk) = bound("s");
    let now = MADE + 100.0 * DAY;
    run.send(batch("s", now, vec![call("ahead", now + DAY, 1.0)]));
    run.settle(&mut disk);
    assert_eq!(read_from(&mut restarted(&mut disk), "s", now), Some(now - HORIZON_MS));
}

#[test]
fn a_file_is_read_again_from_no_later_than_a_batch_that_waits() {
    let ask = |run: &mut Run, id: &str| read_from(run, id, AT + 90.0 * MINUTE);
    let (mut run, mut disk) = bound("s");
    assert_eq!(ask(&mut run, "s"), Some(MADE), "from its first sight, as kept");
    assert_eq!(ask(&mut run, "new"), Some(AT), "from the one it is told of");
    let newest = AT + 60.0 * MINUTE;
    run.send(batch("s", newest, vec![call("a", newest, 1.0)]));
    run.settle(&mut disk);
    assert_eq!(ask(&mut run, "s"), Some(newest - CATCH_UP_MS));
    run.hear(batch("s", newest, vec![call("behind", AT, 1.0)]));
    assert_eq!(ask(&mut run, "s"), Some(AT), "a call of the file that is still gathered");
    assert!(run.timer());
    assert_eq!(ask(&mut run, "s"), Some(AT), "or not booked yet");
    run.settle(&mut disk);
    assert_eq!(ask(&mut run, "s"), Some(newest - CATCH_UP_MS));
}

#[test]
fn a_file_is_read_again_only_once_the_store_answered() {
    let (mut run, mut disk) = (Run::started(), Disk::default());
    disk.seen.insert(session("s"), MADE);
    run.send(Event::ReadAgain { ask: Ask(1), session: session("s"), seen: AT, now: AT });
    assert_eq!(run.told, []);
    run.settle(&mut disk);
    assert_eq!(run.told, [Effect::ReadFrom { ask: Ask(1), at: MADE }]);
}

#[test]
fn a_file_is_read_again_whole_while_the_store_was_never_read() {
    let mut disk = Disk::default();
    disk.seen.insert(session("s"), MADE);
    let mut run = Run::started();
    run.todo.clear();
    run.send(Event::NotLoaded { ticket: 0, trouble: refused() });
    let now = AT + 60.0 * MINUTE;
    run.send(Event::ReadAgain { ask: Ask(1), session: session("s"), seen: now, now });
    assert_eq!(run.told, [Effect::ReadFrom { ask: Ask(1), at: now - HORIZON_MS }]);
    run.send(batch("s", now, vec![call("missed", AT, 100.0)]));
    assert!(run.timer());
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!(disk.output("s"), 100.0);
}

#[test]
fn the_newest_call_is_dated_as_the_store_dates_it() {
    let (mut run, mut disk) = bound("s");
    run.send(Event::Bound { session: session("t"), at: MADE });
    run.send(batch("s", AT, vec![call("a", AT, 1.0)]));
    run.send(batch("t", AT, vec![call("t", AT - MINUTE, 1.0)]));
    run.send(batch("s", AT, vec![call("a", AT + MINUTE, 5.0)]));
    run.send(batch("t", AT, vec![call("a", AT + MINUTE, 9.0)]));
    run.settle(&mut disk);
    run.matches(&disk);
    let newest = |id: &str| run.state.contents().unwrap().sessions[&session(id)].newest_call;
    assert_eq!((newest("s"), newest("t")), (Some(AT), Some(AT - MINUTE)), "neither restated, nor another session's");
}

#[test]
fn single_events_are_pruned_as_time_goes_on_and_not_at_every_booking() {
    let (mut run, mut disk) = bound("s");
    for (id, at) in [("a", AT), ("b", AT + 1.0), ("c", AT + 15.0 * MINUTE)] {
        run.send(batch("s", at, vec![call(id, at, 1.0)]));
        run.settle(&mut disk);
    }
    assert_eq!(disk.pruned, [AT - 10.0 * MINUTE - EVENTS_MS, AT + 5.0 * MINUTE - EVENTS_MS], "to the quarter hour");
}

#[test]
fn looked_up_prices_are_kept_with_the_time_of_the_look() {
    let entries = catalogue::parse_api(r#"{"anthropic":{"models":{"opus":{"id":"opus","name":"Opus","cost":{"input":4,"output":20}}}}}"#).unwrap();
    let (mut run, mut disk) = ready();
    run.send(Event::PricesLooked { entries: Some(entries), etag: Some("one".into()), at: AT });
    run.settle(&mut disk);
    assert_eq!(disk.journal.latest("anthropic/opus").map(|row| row.price.rates.output), Some(20.0));
    run.send(Event::PricesLooked { entries: None, etag: None, at: AT + 1.0 });
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!(disk.looked, Looked { etag: Some("one".into()), at: Some(AT + 1.0) }, "unchanged since: its validator still holds");
}

#[test]
fn the_newest_unlisted_model_is_dated_by_its_first_use() {
    let entries = catalogue::parse_api(r#"{"anthropic":{"models":{"opus":{"id":"opus","name":"Opus","cost":{"input":4,"output":20}}}}}"#).unwrap();
    let mut disk = Disk { journal: Journal::new(Vec::new(), vec!["anthropic".into()], BTreeMap::new()), ..Disk::default() };
    let mut run = Run::started();
    run.send(Event::Bound { session: session("s"), at: MADE });
    let of = |model: &str, id: &str, at: f64| UsageCall { model: model.into(), ..call(id, at, 1.0) };
    let hour = 60.0 * MINUTE;
    run.send(batch("s", AT, vec![of("old", "a", AT), of("new", "b", AT + hour)]));
    run.send(batch("t", AT, vec![of("new", "c", AT + 2.0 * hour), of("old", "d", AT + 3.0 * hour), of("opus", "e", AT + 4.0 * hour)]));
    run.settle(&mut disk);
    assert_eq!(run.state.contents().unwrap().newest_unlisted(), Some(AT + 4.0 * hour), "nothing is listed yet");
    run.send(Event::PricesLooked { entries: Some(entries), etag: None, at: AT });
    run.settle(&mut disk);
    assert_eq!(run.state.contents().unwrap().newest_unlisted(), Some(AT + hour));
}

/// Numbers in an order that is the same on every run.
struct Draw(u64);

impl Draw {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

/// Agents write calls that grow, and totals over them; answers are lost,
/// writes fail, another build books, the app is killed and starts again and
/// reads the files from where the ledger says. In the end every call is
/// booked once, at its last size, and what no call shows once beside them.
#[test]
fn whatever_goes_wrong_on_the_way_everything_is_booked_once() {
    let (mut lost, mut failed, mut restarts, mut foreign, mut rested, mut forgotten, mut whole) = (0, 0, 0, 0, 0, 0, 0);
    for seed in 1..=400_u64 {
        let mut draw = Draw(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let (mut run, mut disk) = (Run::started(), Disk::default());
        let ids = ["s", "t"];
        // On every other course the calls gather until some timer goes off.
        let arrives = |run: &mut Run, batch: Event| if seed % 2 == 0 { run.hear(batch) } else { run.send(batch) };
        let mut now = MADE + MINUTE;
        // Each session's file, and what its calls and its total say last.
        let mut files: BTreeMap<&str, Vec<UsageCall>> = BTreeMap::new();
        for (n, id) in ids.into_iter().enumerate() {
            files.insert(id, Vec::new());
            run.send(match seed % 3 {
                0 => Event::ReadAgain { ask: Ask(n as u64), session: session(id), seen: now, now },
                _ => Event::Bound { session: session(id), at: now },
            });
        }
        // Killed before the first sight is kept, the next one counts: that
        // moment is all that can be lost.
        run.settle(&mut disk);
        let began = |id: &str| if id == "s" { MADE + MINUTE } else { MADE + MINUTE + 1.0 };
        let spent = |file: &[UsageCall]| {
            let mut last: BTreeMap<&str, f64> = BTreeMap::new();
            for call in file.iter().filter(|call| call.tally.is_none()) {
                last.insert(&call.id, call.tokens.output);
            }
            last.values().sum::<f64>()
        };
        let mut hidden: BTreeMap<&str, f64> = BTreeMap::new();
        // How many more operations fail, whatever they are.
        let mut spell = 0;
        for _ in 0..80 {
            now += 1.0 + draw.below(90_000) as f64;
            let id = ids[draw.below(2) as usize];
            match draw.below(15) {
                0..=4 => {
                    let file = files.get_mut(id).unwrap();
                    // A call that grows after a total closed it is the
                    // booking rule's own limit, and none of the machine's.
                    let known = file.last().filter(|call| call.tally.is_none()).cloned();
                    let written = match known {
                        Some(known) if draw.one_in(3) => call(&known.id, known.at + draw.below(1_000) as f64, known.tokens.output + draw.below(40) as f64),
                        _ => call(&format!("{id}-{now}"), now, 1.0 + draw.below(100) as f64),
                    };
                    file.push(written.clone());
                    arrives(&mut run, batch(id, now, vec![written]));
                }
                5 => {
                    let file = files.get_mut(id).unwrap();
                    *hidden.entry(id).or_default() += draw.below(50) as f64;
                    let written = total(now, began(id), spent(file) + hidden[id]);
                    file.push(written.clone());
                    arrives(&mut run, batch(id, now, vec![written]));
                }
                6 if matches!(run.todo.front(), Some(Effect::ReadFacts { .. } | Effect::Write { .. })) => {
                    // Carried out, and nobody hears of it.
                    run.carry_out(&mut disk);
                    lost += 1;
                }
                7 if run.state.flight.is_some() && !run.todo.is_empty() => {
                    run.todo.pop_front();
                    let store = draw.one_in(2).then(refused);
                    spell = if draw.one_in(3) { draw.below(8) } else { 0 };
                    run.send(Event::Failed { ticket: run.ticket(), store });
                    failed += 1;
                }
                8 => {
                    disk.older_build_books("elsewhere", &call(&format!("e-{now}"), now, 3.0));
                    foreign += 1;
                }
                9 if draw.one_in(3) => {
                    run = Run::started();
                    restarts += 1;
                    let opens = draw.one_in(2);
                    if !opens {
                        run.todo.clear();
                        run.send(Event::NotLoaded { ticket: 0, trouble: refused() });
                    }
                    for (n, id) in ids.into_iter().enumerate() {
                        run.send(Event::Bound { session: session(id), at: now });
                        run.send(Event::ReadAgain { ask: Ask(n as u64), session: session(id), seen: now, now });
                    }
                    if opens {
                        run.settle(&mut disk);
                    }
                    for told in std::mem::take(&mut run.told) {
                        if let Effect::ReadFrom { ask, at } = told {
                            let id = ids[ask.0 as usize];
                            let again: Vec<_> = files[id].iter().filter(|call| call.at >= at).cloned().collect();
                            run.send(batch(id, now, again));
                        }
                    }
                }
                10 if run.todo.is_empty() => {
                    run.timer();
                }
                11 if draw.one_in(2) => {
                    rested += run.rest_over();
                }
                _ if spell > 0 && run.state.flight.is_some() && !run.todo.is_empty() => {
                    run.todo.pop_front();
                    run.send(Event::Failed { ticket: run.ticket(), store: None });
                    spell -= 1;
                    let recount = run.state.turns.get(&Chore::Recount);
                    forgotten += usize::from(matches!(recount, Some(Turn::Rest(_))));
                }
                _ => {
                    if let Some(answer) = run.carry_out(&mut disk) {
                        run.send(answer);
                    }
                }
            }
            if matches!(run.state.store, Store::Ready { mark } if mark == disk.mark()) && run.state.flight.is_none() {
                run.matches(&disk);
            }
        }
        // One more call: what another build booked is noticed at the next
        // write. Then, left alone, it comes to rest with nothing owed.
        let last = call("last", now + 1.0, 1.0);
        files.get_mut("s").unwrap().push(last.clone());
        run.send(batch("s", now + 1.0, vec![last]));
        for _ in 0..20 {
            run.settle(&mut disk);
            run.timer();
            run.rest_over();
        }
        run.settle(&mut disk);
        run.matches(&disk);
        assert_eq!(run.state.status().waiting, 0, "seed {seed}");
        assert_eq!(disk.count_sum, Some(disk.contents().counted()), "seed {seed}");
        if !disk.aside.is_empty() {
            continue;
        }
        whole += 1;
        for id in ids {
            // Only what a total reported is known of the hidden rest.
            let reported = files[id].iter().rposition(|call| call.tally.is_some()).map_or(0.0, |_| hidden[id]);
            assert_eq!(disk.output(id), spent(&files[id]) + reported, "seed {seed}, session {id}");
        }
    }
    assert!(lost > 200 && failed > 200 && restarts > 200 && foreign > 200, "it did go wrong: {lost} {failed} {restarts} {foreign}");
    assert!(rested > 50 && forgotten > 20 && whole > 300, "tries were used up: {rested} {forgotten} {whole}");
}

//! The ledger told to the page: how it stands and which state its figures are
//! of, to a page that subscribes and at every change. One page at a time, and
//! its messages in the order they were told: the channel keeps it. The
//! figures, asked of the state told last; what was won and the days with a
//! report belong to that state. What an older build counted twice, as it is
//! known by now. And what the page is asked for: to tell the user something,
//! and to read the files of a session.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use keepdeck_calendar::Zone;
use keepdeck_fsm_runtime::At;
use tokio::sync::watch;

use super::wire::{FilesForm, LedgerTold, StatusForm, TroubleForm, UsageTold};
use super::{now, LOG};
use crate::domain::activity::Days;
use crate::domain::awards::catalogue::{Ladder, LADDERS};
use crate::domain::awards::measures::Measured;
use crate::domain::awards::standing::{standing, Award};
use crate::domain::digest::Digest;
use crate::domain::figures::answer::{answer, Beside};
use crate::domain::figures::ask::{Question, Reply};
use crate::domain::figures::state::Figures;
use crate::domain::figures::window::{cuts, Cut, Overcounted};
use crate::domain::ledger::{self, Contents, Session};
use crate::domain::port::{AwardNotices, DigestNotices, SessionFiles};
use crate::domain::repair::listed::Listed;
use crate::domain::snapshot::Snapshot;
use crate::infrastructure::ledger::earlier::Earlier;

/// The page's end of the channel. A page gone is no failure: the next one
/// subscribes anew.
pub trait Page: Send + Sync + 'static {
    fn send(&self, told: UsageTold);
}

#[derive(Default)]
pub struct Told {
    held: Mutex<Held>,
    base: Mutex<Base>,
}

/// A rebuild can discard the last read version before allocating its
/// replacement. Remember its revision so an older reader cannot undo that.
#[derive(Default)]
struct Base {
    rev: u64,
    ready: Option<Arc<Published>>,
}

#[derive(Default)]
struct Held {
    status: Option<StatusForm>,
    files: FilesForm,
    /// None before anything is loaded.
    repairs: Option<Listed>,
    /// Of the figures, higher in every later state of them; 0 before there
    /// are any.
    rev: u64,
    published: Option<Arc<Published>>,
    /// None while they are not read.
    days: Option<Arc<Days>>,
    /// None while it is not read.
    won: Option<Arc<BTreeSet<String>>>,
    /// The last measuring for the awards: up to some seconds older than the
    /// figures, for it takes a pass over every row.
    measured: Option<Arc<Measured>>,
    /// Of the store, as it was when it was last told.
    revision: Option<i64>,
    page: Option<Arc<dyn Page>>,
    /// Whether some usage waits to be booked for longer than usual; none
    /// before anything is loaded.
    late: watch::Sender<Option<bool>>,
    /// None before anything is loaded.
    measurable: watch::Sender<Option<Measurable>>,
}

/// One state of the ledger, for whoever measures it.
#[derive(Clone)]
pub(super) struct Measurable {
    pub ledger: Arc<Published>,
    /// Some usage waits to be booked for longer than usual.
    pub delayed: bool,
}

/// How often the calls from before a window are read, when each time the store
/// is not the one of the state they are to be taken off.
const TRIES: usize = 3;

/// A state of the ledger that differs from the one before.
pub(super) struct Published {
    rev: u64,
    pub snapshot: Snapshot,
    /// Worked out for the first who asks: a state nobody asks about costs
    /// nothing.
    figures: OnceLock<Figures>,
}

/// What the figures are answered from, all of it at one moment.
struct State {
    rev: u64,
    published: Arc<Published>,
    days: Option<Arc<Days>>,
    won: Option<Arc<BTreeSet<String>>>,
    measured: Option<Arc<Measured>>,
}

impl Held {
    /// None before anything is loaded.
    fn state(&self) -> Option<State> {
        Some(State {
            rev: self.rev,
            published: self.published.clone()?,
            days: self.days.clone(),
            won: self.won.clone(),
            measured: self.measured.clone(),
        })
    }

    fn send(&self) {
        let (Some(page), Some(status)) = (&self.page, &self.status) else { return };
        page.send(UsageTold::Ledger(LedgerTold { status: status.clone(), rev: self.rev }));
    }

    fn send_repairs(&self) {
        let (Some(page), Some(repairs)) = (&self.page, &self.repairs) else { return };
        page.send(UsageTold::Repairs(repairs.clone()));
    }

    /// The figures may read otherwise, by something beside the ledger.
    fn figures_changed(&mut self) {
        if self.published.is_some() {
            self.rev += 1;
            self.send();
        }
    }
}

impl Told {
    /// The page from now on, told how it stands. Under the lock every message
    /// is sent under, so none is told ahead of it.
    pub fn subscribe(&self, page: Arc<dyn Page>) {
        let mut held = self.lock();
        held.page = Some(page);
        held.send();
        held.send_repairs();
    }

    /// What is asked, answered from the state told last; none before there is
    /// one. It takes the state and lets go of it: nothing the ledger does
    /// waits for an answer. `read` reads the store beside it, for the calls
    /// from before the windows asked about.
    pub fn ask(&self, questions: &[Question], now: i64, zone: &Zone, read: impl Fn(&[Cut]) -> Option<Earlier>) -> Option<Reply> {
        let (state, over) = self.state_for(questions, now, read)?;
        let State { rev, published, days, won, measured } = state;
        let figures = self.figures(&published);
        let awards = measured.zip(won).filter(|_| questions.contains(&Question::Awards)).map(|(measured, won)| standing(&measured, &won));
        let reports = days.as_deref().filter(|_| questions.contains(&Question::Streak)).map(instants);
        let beside = Beside { rev, over, reports, awards };
        let reply = answer(figures, questions, &beside, now, zone);
        if reply.is_none() {
            log::warn!(target: LOG, "no answer to {} questions asked at {now}: a day of theirs is past the calendar", questions.len());
        }
        reply
    }

    /// A state can be pinned before a newer one but read after it. Give it
    /// its own figures without rolling back the base for future readers.
    fn figures<'a>(&self, published: &'a Arc<Published>) -> &'a Figures {
        if let Some(figures) = published.figures.get() {
            return figures;
        }
        let figures = published.figures.get_or_init(|| {
            let before = {
                let base = self.base.lock().unwrap_or_else(PoisonError::into_inner);
                base.ready.as_ref().filter(|old| old.rev < published.rev).cloned()
            };
            if let Some(old) = before {
                if let Some(updated) = old.figures.get().and_then(|f| f.updated(&old.snapshot, &published.snapshot)) {
                    return updated;
                }
                // Drop only the base we tried. The last reference, if ours,
                // goes away after unlocking and before building the new index.
                let retired = {
                    let mut base = self.base.lock().unwrap_or_else(PoisonError::into_inner);
                    base.ready.take_if(|ready| Arc::ptr_eq(ready, &old))
                };
                drop(retired);
            }
            Figures::of(&published.snapshot)
        });
        let mut base = self.base.lock().unwrap_or_else(PoisonError::into_inner);
        if base.rev < published.rev {
            base.rev = published.rev;
            let previous = base.ready.replace(published.clone());
            drop(base);
            drop(previous);
        }
        figures
    }

    /// The state told last, and what it counts too much for the windows asked
    /// about. A booking is in the store a moment before it is told: then both
    /// are taken anew, and in the end the state alone, which counts the whole
    /// quarter hour a window begins in.
    fn state_for(&self, questions: &[Question], now: i64, read: impl Fn(&[Cut]) -> Option<Earlier>) -> Option<(State, Overcounted)> {
        for _ in 0..TRIES {
            let (state, revision) = {
                let held = self.lock();
                (held.state()?, held.revision)
            };
            let cuts = cuts(self.figures(&state.published), questions, now);
            if cuts.is_empty() {
                return Some((state, Overcounted::default()));
            }
            match read(&cuts) {
                Some(earlier) if Some(earlier.revision) == revision => {
                    let over = Overcounted::of(&cuts, &earlier.calls);
                    return Some((state, over));
                }
                Some(_) => {}
                None => break,
            }
        }
        Some((self.lock().state()?, Overcounted::default()))
    }

    /// Whether usage is late, as it changes. Whoever hears that none is any
    /// more, and asks then, gets figures that have what was.
    pub fn late(&self) -> watch::Receiver<Option<bool>> {
        self.lock().late.subscribe()
    }

    /// The state told last, as it changes.
    pub(super) fn measurable(&self) -> watch::Receiver<Option<Measurable>> {
        self.lock().measurable.subscribe()
    }

    /// `contents` are none only until the ledger is loaded; `revision` is that
    /// of the store they are in, none while it cannot be used.
    pub(super) fn tell(&self, mut status: StatusForm, mut contents: Option<Contents>, revision: Option<i64>) {
        // Keep both references until after unlocking. The last reader of a
        // snapshot can be here, in the watch, or answering a question.
        let mut previous = None;
        let mut watched = None;
        let mut held = self.lock();
        let delayed = status.delayed > 0;
        let late = contents.is_some().then_some(delayed);
        status.files = held.files.clone();
        held.revision = revision;
        let new = contents.take_if(|contents| !held.published.as_ref().is_some_and(|before| before.snapshot.tells(contents)));
        let is_new = new.is_some();
        if let Some(contents) = new {
            // In its place before the page is told: who asks then has it.
            let snapshot = Snapshot::of(contents, now());
            held.rev += 1;
            let rev = held.rev;
            previous = held.published.replace(Arc::new(Published { rev, snapshot, figures: OnceLock::new() }));
        }
        if is_new || held.status.as_ref() != Some(&status) {
            held.status = Some(status);
            held.send();
        }
        held.late.send_if_modified(|held| std::mem::replace(held, late) != late);
        if let Some(ledger) = held.published.clone() {
            held.measurable.send_if_modified(|held| {
                let same = held.as_ref().is_some_and(|held| Arc::ptr_eq(&held.ledger, &ledger) && held.delayed == delayed);
                if !same {
                    watched = held.replace(Measurable { ledger, delayed });
                }
                !same
            });
        }
        drop(held);
        drop((previous, watched, contents));
    }

    /// A look finds what it finds without a change of any figure, so the page
    /// is told of it apart from them.
    pub(super) fn tell_repairs(&self, repairs: Option<Listed>) {
        let mut held = self.lock();
        if held.repairs != repairs {
            held.repairs = repairs;
            held.send_repairs();
        }
    }

    pub(super) fn tell_won(&self, won: Option<BTreeSet<String>>) {
        let mut held = self.lock();
        if held.won.as_deref() != won.as_ref() {
            held.won = won.map(Arc::new);
            held.figures_changed();
        }
    }

    pub(super) fn tell_measured(&self, measured: Arc<Measured>) {
        let mut held = self.lock();
        if held.measured.as_ref() != Some(&measured) {
            held.measured = Some(measured);
            held.figures_changed();
        }
    }

    /// A later report on a day there is already changes no figure, but where
    /// the reader's zone changes: it is held for that, and not told.
    pub(super) fn tell_days(&self, days: Option<Days>) {
        let mut held = self.lock();
        let is_new = match (held.days.as_deref(), days.as_ref()) {
            (Some(before), Some(after)) => before.keys().ne(after.keys()),
            _ => held.days.is_some() != days.is_some(),
        };
        let previous = std::mem::replace(&mut held.days, days.map(Arc::new));
        if is_new {
            held.figures_changed();
        }
        drop(held);
        drop(previous);
    }

    pub(super) fn tell_files(&self, change: impl FnOnce(&mut FilesForm)) {
        let mut held = self.lock();
        change(&mut held.files);
        let files = held.files.clone();
        let Some(status) = &mut held.status else { return };
        if status.files != files {
            status.files = files;
            held.send();
        }
    }

    /// False where no page is there.
    fn ask_page(&self, ask: UsageTold) -> bool {
        let page = self.lock().page.clone();
        page.map(|page| page.send(ask)).is_some()
    }

    fn stop(&self) {
        let mut held = self.lock();
        if let Some(status) = &mut held.status {
            status.trouble = Some(TroubleForm::Stopped);
        }
        held.send();
        // There are no more states: whoever follows them ends.
        (held.late, held.measurable) = Default::default();
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AwardNotices for Told {
    fn won(&self, attempt: u64, ids: &[String]) -> bool {
        let tiers = LADDERS.iter().flat_map(Ladder::tiers).map(Award::from);
        self.ask_page(UsageTold::Won { attempt, awards: tiers.filter(|award| ids.contains(&award.id)).collect() })
    }
}

impl DigestNotices for Told {
    fn week_over(&self, attempt: u64, digest: &Digest) -> bool {
        self.ask_page(UsageTold::WeekOver { attempt, digest: Box::new(digest.clone().into()) })
    }
}

impl SessionFiles for Told {
    fn read(&self, attempt: u64, session: &Session) {
        self.ask_page(UsageTold::ReadFiles { attempt, session: session.clone() });
    }

    fn read_end(&self, attempt: u64, session: &Session, file: Option<&str>, from: f64) {
        self.ask_page(UsageTold::ReadEnd { attempt, session: session.clone(), file: file.map(Into::into), from });
    }
}

/// When there was a report, in the order it happened. A day read in another
/// zone can lie across the one before.
fn instants(days: &Days) -> Vec<i64> {
    let mut instants: Vec<i64> = days.values().flat_map(|reports| [reports.first, reports.last]).collect();
    instants.sort_unstable();
    instants
}

/// Tell `told` each state the ledger publishes, until its machine is gone.
pub async fn publish(states: watch::Receiver<At<ledger::State>>, told: Arc<Told>) {
    let of = |state: &ledger::State| (state.status().into(), state.contents().cloned(), state.revision());
    follow(states, of, |(status, contents, revision)| told.tell(status, contents, revision)).await;
    log::error!(target: LOG, "the ledger's machine is gone; the figures shown stay as they are");
    told.stop();
}

/// Hand on what `of` takes from each state, until the machine is gone. Taken
/// under the borrow, told outside it: the machine goes on.
pub(super) async fn follow<S, T>(mut states: watch::Receiver<At<S>>, of: impl Fn(&S) -> T, mut tell: impl FnMut(T)) {
    loop {
        let taken = of(&states.borrow_and_update().value);
        tell(taken);
        if states.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::wire::FileTroubleForm;
    use super::*;
    use crate::domain::activity::Reports;
    use crate::domain::awards::measures::Measurement;
    use crate::domain::awards::standing::Stands;
    use crate::domain::figures::ask::{Found, Window};
    use crate::domain::figures::spans::Period;
    use crate::domain::figures::sums::Measure;
    use crate::domain::ledger::disk::{call, Disk, MADE, MINUTE};
    use crate::domain::model::TokenCounts;
    use crate::domain::pricing::{Journal, Price, PriceRow, Rates};
    use keepdeck_calendar::Day;
    use std::cell::Cell;
    use std::collections::BTreeMap;

    /// Later than the session was first seen: a call of then is not booked.
    const AT: f64 = MADE + MINUTE;

    /// The rev of each message, in order.
    #[derive(Default)]
    struct Heard(Mutex<Vec<u64>>);

    impl Page for Heard {
        fn send(&self, told: UsageTold) {
            let UsageTold::Ledger(told) = told else { return };
            self.0.lock().unwrap().push(told.rev);
        }
    }

    fn told() -> (Told, Arc<Heard>) {
        let (told, page) = (Told::default(), Arc::new(Heard::default()));
        told.subscribe(page.clone());
        (told, page)
    }

    /// Everything spent so far, each time it is asked for in one request.
    fn spent(told: &Told, times: usize) -> Option<(u64, Vec<Option<f64>>)> {
        let question = Question::Totals { span: Period::All, scope: None, measure: Measure::Spend, compare: false };
        let reply = told.ask(&vec![question; times], AT as i64, &Zone::named("UTC").unwrap(), |_| None)?;
        let cost = |found: &Found| match found {
            Found::Totals { sum, .. } => sum.all.cost_usd,
            other => panic!("{other:?}"),
        };
        Some((reply.rev, reply.answers.iter().map(|answer| cost(&answer.found)).collect()))
    }

    #[test]
    fn a_price_alone_is_a_new_state_and_what_is_asked_then_has_it() {
        let (told, page) = told();
        assert_eq!(spent(&told, 1), None, "there are no figures, not none spent");
        told.tell(StatusForm { loading: true, ..StatusForm::default() }, None, Some(1));
        let mut disk = Disk::default();
        disk.book("s", MADE, vec![call("a", AT, 1e6)]);
        told.tell(StatusForm::default(), Some(disk.contents()), Some(1));
        assert_eq!(spent(&told, 2), Some((1, vec![None, None])));
        let rates = Rates { input: 1.0, output: 2.0, cache_read: None, cache_write: None, cache_write_1h: None };
        let price = PriceRow { model: "anthropic/opus".into(), from: 0.0, name: None, price: Price { rates, tiers: Vec::new(), modes: BTreeMap::new() } };
        disk.journal = Journal::new([price], vec!["anthropic".into()], BTreeMap::new());
        told.tell(StatusForm::default(), Some(disk.contents()), Some(1));
        assert_eq!(spent(&told, 2), Some((2, vec![Some(2.0), Some(2.0)])));
        assert_eq!(*page.0.lock().unwrap(), [0, 1, 2]);
    }

    /// Whoever hears that nothing is late, and asks then, has what was.
    #[test]
    fn that_usage_is_late_is_known_once_the_ledger_is_loaded_and_over_only_with_it_in_the_figures() {
        let told = Told::default();
        let mut late = told.late();
        told.tell(StatusForm { loading: true, delayed: 1, ..StatusForm::default() }, None, None);
        assert!(!late.has_changed().unwrap(), "nobody can tell yet");
        let mut disk = Disk::default();
        told.tell(StatusForm { delayed: 1, ..StatusForm::default() }, Some(disk.contents()), Some(1));
        assert_eq!(*late.borrow_and_update(), Some(true));
        disk.book("s", MADE, vec![call("a", AT, 1e6)]);
        told.tell(StatusForm::default(), Some(disk.contents()), Some(2));
        assert_eq!((*late.borrow_and_update(), spent(&told, 1).map(|(rev, _)| rev)), (Some(false), Some(2)));
        told.tell(StatusForm::default(), Some(disk.contents()), Some(2));
        assert!(!late.has_changed().unwrap());
    }

    #[test]
    fn a_state_is_new_only_when_a_figure_may_read_otherwise() {
        let (told, page) = told();
        let mut disk = Disk::default();
        disk.book("s", MADE, vec![call("a", AT, 1.0)]);
        let contents = disk.contents();
        told.tell(StatusForm::default(), Some(contents.clone()), Some(1));
        told.tell(StatusForm::default(), Some(contents.clone()), Some(1));
        told.tell(StatusForm { delayed: 1, ..StatusForm::default() }, Some(contents.clone()), Some(1));
        told.tell(StatusForm { delayed: 1, ..StatusForm::default() }, Some(Contents { held_back: 1, ..contents }), Some(1));
        assert_eq!(*page.0.lock().unwrap(), [1, 1, 2], "what is held back is told with the figures");
        told.stop();
        assert!(spent(&told, 1).is_some(), "what was told stays");
    }

    /// The ledger told last, measured.
    fn measured(told: &Told) -> Arc<Measured> {
        let ledger = told.measurable().borrow().clone().expect("it is loaded").ledger;
        Measurement::new(&ledger.snapshot.contents, &Zone::named("UTC").unwrap()).measured
    }

    fn day(day: i8) -> (Day, Reports) {
        let day = Day::new(1972, 9, day).unwrap();
        let at = day.begins(&Zone::named("UTC").unwrap()).unwrap();
        (day, Reports { first: at + 1, last: at + 2 })
    }

    #[test]
    fn what_the_figures_have_beside_the_ledger_is_a_new_state_too_once_there_are_figures() {
        let (told, page) = told();
        let ids = |of: &[&str]| Some(of.iter().map(|id| id.to_string()).collect());
        told.tell_won(ids(&["sessions-1"]));
        assert!(page.0.lock().unwrap().is_empty(), "there is nothing to ask for yet");
        told.tell(StatusForm::default(), Some(Disk::default().contents()), Some(1));
        let later = |(day, reports): (Day, Reports)| (day, Reports { last: reports.last + 1, ..reports });
        told.tell_days(Some([day(26)].into()));
        told.tell_days(Some([later(day(26))].into()));
        told.tell_days(Some([day(26), day(27)].into()));
        told.tell_won(ids(&["sessions-1"]));
        told.tell_won(ids(&["sessions-1", "sessions-5"]));
        told.tell_measured(measured(&told));
        told.tell_measured(measured(&told));
        assert_eq!(*page.0.lock().unwrap(), [1, 2, 3, 4, 5], "the same once more is nothing new");
    }

    #[test]
    fn the_streak_and_the_awards_are_loading_until_their_files_are_read_and_the_ledger_is_measured() {
        let told = Told::default();
        told.tell(StatusForm::default(), Some(Disk::default().contents()), Some(1));
        let ask = || {
            let at = day(27).1.last + 1;
            let reply = told.ask(&[Question::Streak, Question::Awards], at, &Zone::named("UTC").unwrap(), |_| None).unwrap();
            let [Found::Streak { days }, Found::Awards { awards }] = [&reply.answers[0].found, &reply.answers[1].found] else { panic!("{reply:?}") };
            (*days, awards.as_ref().map(|awards| awards.ladders[3].tiers[0].stands))
        };
        assert_eq!(ask(), (None, None));
        told.tell_days(Some([day(26), day(27)].into()));
        told.tell_won(Some(["sessions-1".to_string()].into()));
        assert_eq!(ask(), (Some(2), None), "no empty list of badges");
        told.tell_measured(measured(&told));
        assert_eq!(ask(), (Some(2), Some(Stands::Won { at: None })));
    }

    #[test]
    fn what_is_wrong_with_a_small_file_is_told_with_the_ledgers_state_and_stays() {
        let told = Told::default();
        let last: Arc<Mutex<Option<StatusForm>>> = Arc::default();
        struct Last(Arc<Mutex<Option<StatusForm>>>);
        impl Page for Last {
            fn send(&self, told: UsageTold) {
                let UsageTold::Ledger(told) = told else { return };
                *self.0.lock().unwrap() = Some(told.status);
            }
        }
        told.subscribe(Arc::new(Last(last.clone())));
        let digest = || last.lock().unwrap().as_ref().and_then(|status| status.files.digest.clone());
        told.tell_files(|files| files.digest = Some(FileTroubleForm::NotWritten));
        told.tell(StatusForm::default(), None, None);
        assert_eq!(digest(), Some(FileTroubleForm::NotWritten));
        told.tell(StatusForm { delayed: 1, ..StatusForm::default() }, None, None);
        assert_eq!(digest(), Some(FileTroubleForm::NotWritten), "whatever the ledger does");
        told.tell_files(|files| files.digest = None);
        assert_eq!(digest(), None);
    }

    /// Two calls in one quarter hour, and the window that begins between them.
    fn window() -> Question {
        let from = AT as i64 + 1;
        Question::Window(Window { agent: "claude".into(), from, to: from + 5 * 60 * MINUTE as i64 })
    }

    fn with_an_earlier_call(disk: &mut Disk) {
        disk.book("s", AT, vec![call("a", AT, 100.0), call("b", AT + 2.0, 10.0)]);
    }

    /// Its tokens, of which state, and how often the store was read for them.
    fn inside(told: &Told, read: impl Fn(usize, &[Cut]) -> Option<Earlier>) -> (u64, f64, usize) {
        let times = Cell::new(0);
        let read = |cuts: &[Cut]| {
            times.set(times.get() + 1);
            read(times.get(), cuts)
        };
        let reply = told.ask(&[window()], AT as i64 + 10, &Zone::named("UTC").unwrap(), read).expect("it is answered whatever the store says");
        let Found::Window { steps, .. } = &reply.answers[0].found else { panic!("{reply:?}") };
        (reply.rev, steps.iter().map(|step| step.tokens).sum(), times.get())
    }

    fn earlier(revision: i64, output: f64) -> Option<Earlier> {
        Some(Earlier { revision, calls: vec![vec![TokenCounts { output: Some(output), ..TokenCounts::default() }]] })
    }

    #[test]
    fn what_is_taken_off_a_state_was_read_of_that_state() {
        let (told, _) = told();
        let mut disk = Disk::default();
        with_an_earlier_call(&mut disk);
        told.tell(StatusForm::default(), Some(disk.contents()), Some(1));
        assert_eq!(inside(&told, |_, _| earlier(1, 100.0)), (1, 10.0, 1));
        // The first of them grows, and the store has it before it is told.
        disk.book("s", AT, vec![call("a", AT, 130.0)]);
        let grown = disk.contents();
        let read = |time, _: &[Cut]| {
            if time == 1 {
                told.tell(StatusForm::default(), Some(grown.clone()), Some(2));
            }
            earlier(2, 130.0)
        };
        assert_eq!(inside(&told, read), (2, 10.0, 2));
        // A write that changes no figure is a revision all the same.
        told.tell(StatusForm::default(), Some(grown.clone()), Some(3));
        assert_eq!(inside(&told, |_, _| earlier(3, 130.0)), (2, 10.0, 1));
    }

    #[test]
    fn a_window_is_told_whole_where_the_calls_before_it_cannot_be_had() {
        let (told, _) = told();
        let mut disk = Disk::default();
        with_an_earlier_call(&mut disk);
        told.tell(StatusForm::default(), Some(disk.contents()), Some(1));
        assert_eq!(inside(&told, |_, _| None), (1, 110.0, 1), "they cannot be read");
        assert_eq!(inside(&told, |_, _| earlier(9, 100.0)), (1, 110.0, 3), "the store stays ahead");
        told.tell(StatusForm::default(), Some(disk.contents()), None);
        assert_eq!(inside(&told, |_, _| earlier(1, 100.0)).1, 110.0, "the ledger does not know where the store is");
    }

    #[test]
    fn the_store_is_read_for_nothing_but_windows() {
        let (told, _) = told();
        let mut disk = Disk::default();
        with_an_earlier_call(&mut disk);
        told.tell(StatusForm::default(), Some(disk.contents()), Some(1));
        let question = Question::Totals { span: Period::All, scope: None, measure: Measure::Tokens, compare: false };
        assert!(told.ask(&[question], AT as i64, &Zone::named("UTC").unwrap(), |_| panic!("nobody asked for a window")).is_some());
    }
}

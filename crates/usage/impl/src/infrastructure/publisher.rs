//! The ledger told to the page: all of it to a page that subscribes, then
//! what each change of it changed. One page at a time, and its messages in
//! the order they were told: the channel keeps it. And the figures, asked of
//! the state told last.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use keepdeck_calendar::Zone;
use keepdeck_fsm_runtime::At;
use tokio::sync::watch;

use super::wire::{Change, LedgerTold, StatusForm, TroubleForm};
use super::{now, LOG};
use crate::domain::figures::answer::answer;
use crate::domain::figures::ask::{Question, Reply};
use crate::domain::figures::state::Figures;
use crate::domain::figures::window::{cuts, Cut, Overcounted};
use crate::domain::ledger::{Contents, State};
use crate::domain::rows;
use crate::domain::snapshot::Snapshot;
use crate::infrastructure::ledger::earlier::Earlier;

/// The page's end of the channel. A page gone is no failure: the next one
/// subscribes anew.
pub trait Page: Send + Sync + 'static {
    fn send(&self, told: LedgerTold);
}

#[derive(Default)]
pub struct Told(Mutex<Held>);

#[derive(Default)]
struct Held {
    status: Option<StatusForm>,
    published: Option<Arc<Published>>,
    /// Of the store, as it was when it was last told.
    revision: Option<i64>,
    page: Option<Arc<dyn Page>>,
    /// Whether some usage waits to be booked for longer than usual; none
    /// before anything is loaded.
    late: watch::Sender<Option<bool>>,
}

/// How often the calls from before a window are read, when each time the store
/// is not the one of the state they are to be taken off.
const TRIES: usize = 3;

/// A state of the ledger that differs from the one before.
struct Published {
    snapshot: Snapshot,
    /// Counted from one, for as long as the app runs.
    rev: u64,
    /// Worked out for the first who asks: a state nobody asks about costs
    /// nothing.
    figures: OnceLock<Figures>,
}

impl Held {
    fn send(&self, change: Option<Change>) {
        let (Some(page), Some(status)) = (&self.page, &self.status) else { return };
        page.send(LedgerTold { status: status.clone(), rev: self.rev(), change });
    }

    fn rev(&self) -> u64 {
        self.published.as_ref().map_or(0, |published| published.rev)
    }
}

fn all(snapshot: &Snapshot) -> Change {
    let Contents { complete, per_model_since, .. } = snapshot.contents;
    Change::All { rows: rows::rows(snapshot), complete, per_model_since }
}

/// None when a reader of `before` has nothing to change.
fn change(before: Option<&Snapshot>, now: &Snapshot) -> Option<Change> {
    let Some(before) = before else { return Some(all(now)) };
    let whole = |of: &Snapshot| (of.contents.complete, of.contents.per_model_since);
    if whole(before) != whole(now) {
        return Some(all(now));
    }
    match rows::changed(before, now) {
        None => Some(all(now)),
        Some(rows) if rows.is_empty() => None,
        Some(rows) => Some(Change::Rows { rows }),
    }
}

impl Told {
    /// The page from now on, told all there is. Under the lock every message
    /// is sent under, so none is told ahead of it.
    pub fn subscribe(&self, page: Arc<dyn Page>) {
        let mut held = self.lock();
        held.page = Some(page);
        held.send(held.published.as_ref().map(|published| all(&published.snapshot)));
    }

    /// What is asked, answered from the state told last; none before there is
    /// one. It takes the state and lets go of it: nothing the ledger does
    /// waits for an answer. `read` reads the store beside it, for the calls
    /// from before the windows asked about.
    pub fn ask(&self, questions: &[Question], now: i64, zone: &Zone, read: impl Fn(&[Cut]) -> Option<Earlier>) -> Option<Reply> {
        let (published, over) = self.state_for(questions, now, read)?;
        let figures = published.figures.get_or_init(|| Figures::of(&published.snapshot, published.rev));
        let reply = answer(figures, questions, &over, now, zone);
        if reply.is_none() {
            log::warn!(target: LOG, "no answer to {} questions asked at {now}: a day of theirs is past the calendar", questions.len());
        }
        reply
    }

    /// The state told last, and what it counts too much for the windows asked
    /// about. A booking is in the store a moment before it is told: then both
    /// are taken anew, and in the end the state alone, which counts the whole
    /// quarter hour a window begins in.
    fn state_for(&self, questions: &[Question], now: i64, read: impl Fn(&[Cut]) -> Option<Earlier>) -> Option<(Arc<Published>, Overcounted)> {
        for _ in 0..TRIES {
            let (published, revision) = {
                let held = self.lock();
                (held.published.clone()?, held.revision)
            };
            let cuts = cuts(&published.snapshot, questions, now);
            if cuts.is_empty() {
                return Some((published, Overcounted::default()));
            }
            match read(&cuts) {
                Some(earlier) if Some(earlier.revision) == revision => {
                    let over = Overcounted::of(&cuts, &earlier.calls);
                    return Some((published, over));
                }
                Some(_) => {}
                None => break,
            }
        }
        Some((self.lock().published.clone()?, Overcounted::default()))
    }

    /// Whether usage is late, as it changes. Whoever hears that none is any
    /// more, and asks then, gets figures that have what was.
    pub fn late(&self) -> watch::Receiver<Option<bool>> {
        self.lock().late.subscribe()
    }

    /// `contents` are none only until the ledger is loaded; `revision` is that
    /// of the store they are in, none while it cannot be used.
    pub(super) fn tell(&self, status: StatusForm, contents: Option<Contents>, revision: Option<i64>) {
        let mut held = self.lock();
        let late = contents.is_some().then_some(status.delayed > 0);
        held.revision = revision;
        let before = held.published.clone();
        let new = contents.filter(|contents| !before.as_ref().is_some_and(|before| before.snapshot.tells(contents)));
        let snapshot = new.map(|contents| Snapshot::of(contents, now()));
        let change = snapshot.as_ref().and_then(|snapshot| change(before.as_ref().map(|before| &before.snapshot), snapshot));
        let is_new = snapshot.is_some();
        if let Some(snapshot) = snapshot {
            // In its place before the page is told: who asks then has it.
            held.published = Some(Arc::new(Published { snapshot, rev: held.rev() + 1, figures: OnceLock::new() }));
        }
        if is_new || held.status.as_ref() != Some(&status) {
            held.status = Some(status);
            held.send(change);
        }
        held.late.send_if_modified(|held| std::mem::replace(held, late) != late);
    }

    fn stop(&self) {
        let mut held = self.lock();
        if let Some(status) = &mut held.status {
            status.trouble = Some(TroubleForm::Stopped);
        }
        held.send(None);
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Tell `told` each state `states` publishes, until the machine is gone.
pub async fn publish(mut states: watch::Receiver<At<State>>, told: Arc<Told>) {
    loop {
        // Taken under the borrow, told outside it: the machine goes on.
        let (status, contents, revision) = {
            let state = &states.borrow_and_update().value;
            (state.status().into(), state.contents().cloned(), state.revision())
        };
        told.tell(status, contents, revision);
        if states.changed().await.is_err() {
            log::error!(target: LOG, "the ledger's machine is gone; the figures shown stay as they are");
            told.stop();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::figures::ask::{Found, Window};
    use crate::domain::figures::spans::Period;
    use crate::domain::figures::sums::Measure;
    use crate::domain::ledger::disk::{call, Disk, MADE, MINUTE};
    use crate::domain::model::TokenCounts;
    use crate::domain::pricing::{Journal, Price, PriceRow, Rates};
    use std::cell::Cell;
    use std::collections::BTreeMap;

    /// Later than the session was first seen: a call of then is not booked.
    const AT: f64 = MADE + MINUTE;

    /// What was told, in order: the rev, and whether rows came with it.
    #[derive(Default)]
    struct Heard(Mutex<Vec<(u64, bool)>>);

    impl Page for Heard {
        fn send(&self, told: LedgerTold) {
            self.0.lock().unwrap().push((told.rev, told.change.is_some()));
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
        assert_eq!(*page.0.lock().unwrap(), [(0, false), (1, true), (2, true)]);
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
        assert_eq!(*page.0.lock().unwrap(), [(1, true), (1, false), (2, false)], "what is held back is told with the figures");
        told.stop();
        assert!(spent(&told, 1).is_some(), "what was told stays");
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
        let Found::Window { steps } = &reply.answers[0].found else { panic!("{reply:?}") };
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

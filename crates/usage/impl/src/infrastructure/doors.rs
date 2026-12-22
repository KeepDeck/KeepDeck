//! The usage of this run, for whoever builds it into the app: its machines
//! started and linked, and the doors to them. They tell the ledger what
//! happened and decide nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use keepdeck_calendar::Zone;
use keepdeck_fsm_runtime::request::Response;
use keepdeck_fsm_runtime::Runtime;

use super::ledger::{self, earlier, LedgerMachine, STORE_FILE};
use super::publisher::{follow, publish, Page, Told};
use super::wire::{CallReport, NotNowForm, RepairForm, TroubleForm};
use super::{now, prices};
use crate::domain::booking::{owner, Batch};
use crate::domain::{activity, awards, digest};
use crate::domain::figures::ask::{Question, Reply};
use crate::domain::ledger::repairs::{Answer, Job};
use crate::domain::ledger::{Event, Session};
use crate::domain::places::teams::KnownTeams;
use crate::domain::port::PriceList;
use crate::domain::repair::decided::{Offer, Pick};
use crate::domain::repair::listed::Listed;
use crate::domain::repair::SessionFile;

pub struct Usage {
    store: PathBuf,
    ledger: LedgerMachine,
    awards: Runtime<awards::machine::State, awards::machine::Event>,
    digest: Runtime<digest::State, digest::Event>,
    activity: Runtime<activity::State, activity::Event>,
    told: Arc<Told>,
}

impl Usage {
    /// Start on the store in `home`, whose prices `list` keeps up to date;
    /// with none, they stay as they are. Call it where a tokio runtime is
    /// entered.
    pub fn start_in(home: &Path, list: Option<Arc<dyn PriceList>>) -> Usage {
        let store = home.join(STORE_FILE);
        let ledger = ledger::start(store.clone());
        if let Some(list) = list {
            prices::start(&ledger, list);
        }
        let told = Arc::new(Told::default());
        let awards = super::awards::start(home, &told, told.clone());
        let digest = super::digest::start(home, told.clone(), told.clone());
        let activity = super::activity::start(home);
        tell_beside(&told, &awards, &digest, &activity);
        tokio::spawn(publish(ledger.machine().state(), Arc::clone(&told)));
        Usage { store, ledger, awards, digest, activity, told }
    }

    pub fn subscribe(&self, page: Arc<dyn Page>) {
        self.told.subscribe(page);
    }

    /// The figures asked for, all from one state of the ledger; none while
    /// nothing is loaded. It takes as long as it takes to count them.
    pub fn ask(&self, questions: &[Question]) -> Option<Reply> {
        self.told.ask(questions, now() as i64, &Zone::reader(), |cuts| earlier::read(&self.store, cuts))
    }

    /// The page can show notices now, or by other settings than before.
    pub fn page_listens(&self) {
        self.awards.send(awards::machine::Event::PageListens);
        self.digest.send(digest::Event::PageListens);
    }

    /// The page showed these of the awards it was asked to tell of.
    pub fn awards_shown(&self, attempt: u64, ids: BTreeSet<String>) {
        self.awards.send(awards::machine::Event::Answered { attempt, shown: ids });
    }

    pub fn digest_shown(&self, attempt: u64, shown: bool) {
        self.digest.send(digest::Event::Answered { attempt, shown });
    }

    /// An agent reported at these times, unix ms.
    pub fn reported(&self, at: &[f64]) {
        self.activity.send(activity::Event::Reported(activity::days(at, now() as i64, &Zone::reader())));
    }

    /// The deck accepted the session for a pane, at `at` by its clock.
    pub fn bound(&self, agent: String, session: String, at: f64) {
        self.ledger.send(Event::Bound { session: Session { agent, id: session }, at });
    }

    /// What the deck and its session journal knew of teams at the start.
    pub fn teams_known(&self, known: KnownTeams) {
        self.ledger.send(Event::TeamsKnown(Box::new(known)));
    }

    pub fn book(&self, report: CallReport) {
        let CallReport { agent, named, held, place, at, calls } = report;
        let Some(session) = owner(named, held) else { return };
        self.ledger.send(Event::Arrived(Box::new(Batch { agent, session, place, captured_at: at, calls })));
    }

    /// All it was handed is booked, or cannot be at the moment, or `patience`
    /// is over.
    pub async fn settled(&self, patience: Duration) {
        let mut state = self.ledger.machine().state();
        let settled = state.wait_for(|at| {
            let status = at.value.status();
            status.waiting == 0 || status.trouble.is_some()
        });
        // Whatever ended the wait, there is no more to be had.
        let _ = tokio::time::timeout(patience, settled).await;
    }

    /// From when a file of the session is read again, unix ms, asked by a
    /// page that sees it at `seen`; none when nobody can tell.
    pub async fn since(&self, agent: String, session: String, seen: f64) -> Option<f64> {
        let session = Session { agent, id: session };
        match self.ledger.request(|ask| Event::ReadAgain { ask, session, seen, now: now() }).await {
            Response::Replied(Answer::ReadFrom(at)) => Some(at),
            Response::Replied(_) | Response::NotSent | Response::Unanswered => None,
        }
    }

    /// The double counts an older build made, as they are known by now; none
    /// before anything is loaded.
    pub fn repairs(&self) -> Option<Listed> {
        self.ledger.machine().state().borrow().value.repairs()
    }

    /// The sessions that may hold one, by the store as it is now: whoever has
    /// their files hands them to [`Usage::check`]. None while the store takes
    /// no change: then it is to be asked again.
    pub async fn suspects(&self) -> Option<Vec<Session>> {
        match self.repair(Job::Suspects).await {
            Response::Replied(Answer::Suspects(sessions)) => Some(sessions),
            _ => None,
        }
    }

    /// Look through a session, by all that its files say. False where the
    /// store takes no change: then it is to be asked again.
    pub async fn check(&self, session: Session, files: Vec<SessionFile>) -> bool {
        matches!(self.repair(Job::Check { session, files }).await, Response::Replied(Answer::Checked))
    }

    /// Take the lines out of the figures. `files` are those of the sessions of
    /// the offered ones, read anew.
    pub async fn apply(&self, picks: Vec<Pick>, files: BTreeMap<Session, Vec<SessionFile>>) -> RepairForm {
        self.decide(Job::Apply { picks, files }).await
    }

    /// Leave the lines in the figures, and offer them no more.
    pub async fn keep(&self, offers: Vec<Offer>) -> RepairForm {
        self.decide(Job::Keep(offers)).await
    }

    /// Put back what the decisions of these numbers took out.
    pub async fn undo(&self, ids: Vec<i64>) -> RepairForm {
        self.decide(Job::Undo(ids)).await
    }

    async fn decide(&self, job: Job) -> RepairForm {
        match self.repair(job).await {
            Response::Replied(Answer::Decided(outcome)) => outcome.into(),
            Response::Replied(Answer::NotNow(why)) => why.into(),
            Response::Unanswered => RepairForm::NotNow { why: NotNowForm::Unheard { trouble: TroubleForm::Stopped } },
            Response::Replied(_) | Response::NotSent => RepairForm::NotNow { why: NotNowForm::Stopped },
        }
    }

    async fn repair(&self, job: Job) -> Response<Answer> {
        self.ledger.request(|ask| Event::Repair { ask, job: Arc::new(job), now: now() }).await
    }
}

/// What the figures have beside the ledger, and how the small files stand.
fn tell_beside(
    told: &Arc<Told>,
    awards: &Runtime<awards::machine::State, awards::machine::Event>,
    digest: &Runtime<digest::State, digest::Event>,
    activity: &Runtime<activity::State, activity::Event>,
) {
    let to = Arc::clone(told);
    tokio::spawn(follow(
        awards.state(),
        |state| (state.won().cloned(), state.trouble()),
        move |(won, trouble)| {
            to.tell_won(won);
            to.tell_files(|files| files.awards = trouble.map(Into::into));
        },
    ));
    let to = Arc::clone(told);
    tokio::spawn(follow(digest.state(), digest::State::trouble, move |trouble| to.tell_files(|files| files.digest = trouble.map(Into::into))));
    let to = Arc::clone(told);
    tokio::spawn(follow(
        activity.state(),
        |state| (state.days().cloned(), state.trouble()),
        move |(days, trouble)| {
            to.tell_days(days);
            to.tell_files(|files| files.activity = trouble.map(Into::into));
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::super::ledger::fixtures::{call, total, AT, MADE};
    use super::super::wire::{Change, FileTroubleForm, FilesForm, LedgerTold, StatusForm, TroubleForm, UsageTold};
    use super::*;
    use crate::domain::awards::standing::Stands;
    use crate::domain::figures::ask::{Found, Window};
    use crate::domain::figures::spans::Period;
    use crate::domain::figures::sums::Measure;
    use crate::domain::figures::window::Cut;
    use crate::domain::model::{LedgerRow, Place, UsageCall};
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use tokio::sync::Notify;

    /// A page that does with each message what the message says.
    #[derive(Default)]
    struct Reader {
        rows: Mutex<BTreeMap<String, LedgerRow>>,
        all: Mutex<u32>,
        last: Mutex<Option<LedgerTold>>,
        asked: Mutex<Vec<UsageTold>>,
        heard: Notify,
    }

    impl Page for Reader {
        fn send(&self, told: UsageTold) {
            let told = match told {
                UsageTold::Ledger(told) => told,
                ask => {
                    self.asked.lock().unwrap().push(ask);
                    return self.heard.notify_one();
                }
            };
            let by_id = |rows: &[LedgerRow]| rows.iter().map(|row| (row.event_id.clone(), row.clone())).collect::<Vec<_>>();
            let mut rows = self.rows.lock().unwrap();
            match &told.change {
                None => {}
                Some(Change::All { rows: all, .. }) => {
                    *self.all.lock().unwrap() += 1;
                    *rows = by_id(all).into_iter().collect();
                }
                Some(Change::Rows { rows: changed }) => rows.extend(by_id(changed)),
            }
            *self.last.lock().unwrap() = Some(told);
            self.heard.notify_one();
        }
    }

    impl Reader {
        fn output(&self) -> f64 {
            self.rows.lock().unwrap().values().filter_map(|row| row.tokens.output).sum()
        }

        fn rests(&self) -> bool {
            self.last.lock().unwrap().as_ref().is_some_and(|told| told.status == StatusForm::default())
        }

        async fn until(&self, holds: impl Fn(&Reader) -> bool) {
            let told = async {
                while !holds(self) {
                    self.heard.notified().await;
                }
            };
            tokio::time::timeout(Duration::from_secs(24 * 60 * 60), told).await.expect("it is never told");
        }
    }

    fn report(named: Option<&str>, held: Option<&str>, at: f64, calls: Vec<UsageCall>) -> CallReport {
        let place = Place {
            workspace_id: "ws".into(),
            workspace_name: "Workspace".into(),
            workspace_cwd: "/w".into(),
            pane_id: "pane-1".into(),
            pane_name: "claude".into(),
            worktree: None,
            team: None,
        };
        CallReport { agent: "claude".into(), named: named.map(Into::into), held: held.map(Into::into), place, at, calls }
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_has_every_figure_whenever_it_comes() {
        let dir = tempfile::tempdir().unwrap();
        let usage = Usage::start_in(dir.path(), None);
        let early = Arc::new(Reader::default());
        usage.subscribe(early.clone());
        usage.bound("claude".into(), "s".into(), MADE);
        usage.book(report(None, Some("s"), AT, vec![call("a", AT, 100.0)]));
        early.until(|page| page.output() == 100.0 && page.rests()).await;
        let everything = [Question::Totals { span: Period::All, scope: None, measure: Measure::Tokens, compare: false }];
        let reply = usage.told.ask(&everything, AT as i64, &Zone::named("UTC").unwrap(), |_| None).expect("it is loaded");
        let Found::Totals { sum, .. } = &reply.answers[0].found else { panic!("{reply:?}") };
        assert_eq!((sum.tokens, Some(reply.rev)), (100.0, early.last.lock().unwrap().as_ref().map(|told| told.rev)), "of the state it was told");
        assert_eq!(usage.since("claude".into(), "s".into(), AT).await, Some(MADE), "a little before the newest call, and not before the first sight");
        usage.book(report(Some("s"), Some("next"), AT + 1.0, vec![call("a", AT, 130.0), total(AT + 1.0, 150.0)]));
        usage.book(report(None, None, AT, vec![call("nobody's", AT, 1_000.0)]));
        early.until(|page| page.output() == 150.0 && page.rests()).await;
        assert_eq!(*early.all.lock().unwrap(), 1, "then only what changed");
        // What the total showed beside the call, by the store as it lies there.
        let inside = || {
            let window = Window { agent: "claude".into(), from: AT as i64 + 1, to: AT as i64 + 1_000 };
            let read = |cuts: &[Cut]| earlier::read(&usage.store, cuts);
            let reply = usage.told.ask(&[Question::Window(window)], AT as i64 + 2, &Zone::named("UTC").unwrap(), read).unwrap();
            match &reply.answers[0].found {
                Found::Window { steps } => steps[0].tokens,
                other => panic!("{other:?}"),
            }
        };
        let taken_off = async {
            while inside() != 20.0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(60), taken_off).await.expect("the state told last is that of the store");
        let late = Arc::new(Reader::default());
        usage.subscribe(late.clone());
        assert_eq!(*late.rows.lock().unwrap(), *early.rows.lock().unwrap());
        drop(usage);
        let stopped = |told: &LedgerTold| told.status.trouble == Some(TroubleForm::Stopped);
        late.until(|page| page.last.lock().unwrap().as_ref().is_some_and(stopped)).await;
        assert_eq!(late.output(), 150.0, "what is shown stays");
    }

    #[tokio::test(start_paused = true)]
    async fn an_award_is_told_once_and_a_day_with_a_report_stays_over_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let streak = |usage: &Usage| match usage.ask(&[Question::Streak]).map(|reply| reply.answers[0].found.clone()) {
            Some(Found::Streak { days }) => days,
            other => panic!("{other:?}"),
        };
        let usage = Usage::start_in(dir.path(), None);
        let page = Arc::new(Reader::default());
        usage.subscribe(page.clone());
        page.until(|page| page.rests()).await;
        usage.reported(&[now()]);
        usage.page_listens();
        usage.bound("claude".into(), "s".into(), MADE);
        usage.book(report(None, Some("s"), AT, vec![call("a", AT, 100.0)]));
        page.until(|page| !page.asked.lock().unwrap().is_empty()).await;
        let UsageTold::Won { attempt, awards } = page.asked.lock().unwrap()[0].clone() else { panic!("no usage last week, so no digest") };
        let ids: BTreeSet<String> = awards.into_iter().map(|award| award.id).collect();
        assert!(ids.contains("sessions-1"), "{ids:?}");
        usage.awards_shown(attempt, ids);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(streak(&usage), Some(1), "of today, though nothing of it is booked");
        drop(usage);
        let usage = Usage::start_in(dir.path(), None);
        let page = Arc::new(Reader::default());
        usage.subscribe(page.clone());
        usage.page_listens();
        page.until(|page| page.rests()).await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!((page.asked.lock().unwrap().len(), streak(&usage)), (0, Some(1)));
        let reply = usage.ask(&[Question::Awards]).unwrap();
        let Found::Awards { awards: Some(awards) } = &reply.answers[0].found else { panic!("{reply:?}") };
        let first = awards.ladders.iter().flat_map(|ladder| &ladder.tiers).find(|tier| tier.award.id == "sessions-1").unwrap();
        assert!(matches!(first.stands, Stands::Won { at: Some(_) }), "{first:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_wrong_with_each_small_file_is_told_as_that_file_s() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["achievements.json", "digest.json", "activity.json"] {
            std::fs::write(dir.path().join(file), "{").unwrap();
        }
        let usage = Usage::start_in(dir.path(), None);
        let page = Arc::new(Reader::default());
        usage.subscribe(page.clone());
        let kept = |name: &str| Some(FileTroubleForm::Damaged { kept_as: format!("{name}.unreadable.bak") });
        let files = FilesForm { awards: kept("achievements.json"), digest: kept("digest.json"), activity: kept("activity.json") };
        page.until(|page| page.last.lock().unwrap().as_ref().is_some_and(|told| told.status.files == files)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_session_was_looked_through_only_where_the_store_can_be_used() {
        let dir = tempfile::tempdir().unwrap();
        let session = || Session { agent: "claude".into(), id: "s".into() };
        let usage = Usage::start_in(dir.path(), None);
        assert!(usage.check(session(), Vec::new()).await, "that nothing is known of it is an answer");
        usage.settled(Duration::from_secs(60)).await;
        drop(usage);
        let newer = tempfile::tempdir().unwrap();
        let store = rusqlite::Connection::open(newer.path().join(STORE_FILE)).unwrap();
        store.execute_batch("CREATE TABLE of_a_later_build (id INTEGER); PRAGMA user_version = 1000;").unwrap();
        drop(store);
        let usage = Usage::start_in(newer.path(), None);
        assert_eq!((usage.suspects().await, usage.check(session(), Vec::new()).await), (None, false));
    }

    /// On the real clock, and one thread: nothing else moves the ledger on.
    #[tokio::test]
    async fn an_app_that_goes_waits_for_what_was_handed_over_and_no_longer_than_it_says() {
        let dir = tempfile::tempdir().unwrap();
        let usage = Usage::start_in(dir.path(), None);
        let page = Arc::new(Reader::default());
        usage.subscribe(page.clone());
        usage.bound("claude".into(), "s".into(), MADE);
        page.until(|page| page.rests()).await;
        usage.book(report(None, Some("s"), AT, vec![call("a", AT, 100.0)]));
        tokio::task::yield_now().await;
        usage.settled(Duration::from_secs(60)).await;
        drop(usage);
        let again = Arc::new(Reader::default());
        let usage = Usage::start_in(dir.path(), None);
        usage.subscribe(again.clone());
        again.until(|page| page.rests()).await;
        assert_eq!(again.output(), 100.0);
        usage.book(report(None, Some("s"), AT + 1.0, vec![call("b", AT + 1.0, 1.0)]));
        tokio::task::yield_now().await;
        let began = std::time::Instant::now();
        usage.settled(Duration::ZERO).await;
        assert!(began.elapsed() < Duration::from_millis(100));
    }
}

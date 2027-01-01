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
use crate::domain::ledger::ends::{EndAnswer, UnreadEnd};
use crate::domain::ledger::repairs::{Answer, Job};
use crate::domain::ledger::{Event, Session, State};
use crate::domain::model::Place;
use crate::domain::places::teams::KnownTeams;
use crate::domain::port::PriceList;
use crate::domain::repair::decided::{Offer, Pick};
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
        let told = Arc::new(Told::default());
        let ledger = ledger::start(store.clone(), told.clone());
        if let Some(list) = list {
            prices::start(&ledger, list);
        }
        let awards = super::awards::start(home, &told, told.clone());
        let digest = super::digest::start(home, told.clone(), told.clone());
        let activity = super::activity::start(home);
        tell_beside(&told, &awards, &digest, &activity);
        tokio::spawn(publish(ledger.machine().state(), Arc::clone(&told)));
        let to = Arc::clone(&told);
        let mut previous = None;
        tokio::spawn(follow(ledger.machine().state(), State::repair_input, move |input| {
            let Some(input) = input else { return };
            if previous.as_ref().is_some_and(|version| Arc::ptr_eq(version, &input.version)) {
                return;
            }
            previous = Some(Arc::clone(&input.version));
            to.tell_repairs(Some(input.listed()));
        }));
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

    /// All it was handed is in the store, or cannot be at the moment, or
    /// `patience` is over.
    pub async fn settled(&self, patience: Duration) {
        let mut state = self.ledger.machine().state();
        let settled = state.wait_for(|at| at.value.is_settled());
        // Whatever ended the wait, there is no more to be had.
        let _ = tokio::time::timeout(patience, settled).await;
    }

    /// From when a file of the session is read again, unix ms, asked by a
    /// page that sees it at `seen` and begins to follow `file` for the pane of
    /// `place`; none when nobody can tell.
    pub async fn since(&self, agent: String, session: String, seen: f64, place: Place, file: String) -> Option<f64> {
        let session = Session { agent, id: session };
        let end = Arc::new(UnreadEnd { place, file: Some(file) });
        match self.ledger.request(|ask| Event::ReadAgain { ask, session, seen, now: now(), end }).await {
            Response::Replied(Answer::ReadFrom(at)) => Some(at),
            Response::Replied(_) | Response::NotSent | Response::Unanswered => None,
        }
    }

    /// What to call when the process of a pane is over, with whether it was
    /// seen to end and nobody goes on writing for it.
    pub fn on_pane_over(&self) -> impl Fn(String, bool) + Send + 'static {
        let ledger = self.ledger.clone();
        move |pane, seen| {
            ledger.send(Event::PaneOver { pane, seen, now: now() });
        }
    }

    /// What the end of a file has that this attempt asked for.
    pub fn end_read(&self, attempt: u64, answer: EndAnswer) {
        self.ledger.send(Event::EndRead { attempt, answer, now: now() });
    }

    /// The page can read the files of sessions now: what is left at their
    /// ends, and for what an older build counted twice.
    pub fn page_reads(&self) {
        self.ledger.send(Event::PageReads { now: now() });
    }

    /// All that the files say of the session this attempt asked for; none
    /// where they cannot be read.
    pub fn files_read(&self, attempt: u64, files: Vec<SessionFile>) {
        self.ledger.send(Event::FilesRead { attempt, files, now: now() });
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
        match self.ledger.request(|ask| Event::Repair { ask, job: Arc::new(job), now: now() }).await {
            Response::Replied(Answer::Decided(outcome)) => outcome.into(),
            Response::Replied(Answer::NotNow(why)) => why.into(),
            Response::Unanswered => RepairForm::NotNow { why: NotNowForm::Unheard { trouble: TroubleForm::Stopped } },
            Response::Replied(_) | Response::NotSent => RepairForm::NotNow { why: NotNowForm::Stopped },
        }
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
    use super::super::wire::{FileTroubleForm, FilesForm, LedgerTold, StatusForm, TroubleForm, UsageTold};
    use super::*;
    use crate::domain::awards::standing::Stands;
    use crate::domain::figures::ask::{Found, Window};
    use crate::domain::figures::spans::Period;
    use crate::domain::figures::sums::Measure;
    use crate::domain::figures::window::Cut;
    use crate::domain::model::UsageCall;
    use crate::domain::repair::listed::Listed;
    use crate::domain::repair::Why;
    use std::sync::Mutex;
    use tokio::sync::Notify;

    /// A page that keeps what it was told last.
    #[derive(Default)]
    struct Reader {
        last: Mutex<Option<LedgerTold>>,
        repairs: Mutex<Option<Listed>>,
        asked: Mutex<Vec<UsageTold>>,
        heard: Notify,
    }

    impl Page for Reader {
        fn send(&self, told: UsageTold) {
            match told {
                UsageTold::Ledger(told) => *self.last.lock().unwrap() = Some(told),
                UsageTold::Repairs(told) => *self.repairs.lock().unwrap() = Some(told),
                ask => self.asked.lock().unwrap().push(ask),
            }
            self.heard.notify_one();
        }
    }

    /// The tokens of all that is booked, and the state they are of; none while
    /// nothing is loaded.
    fn booked(told: &Told) -> Option<(f64, u64)> {
        let everything = [Question::Totals { span: Period::All, scope: None, measure: Measure::Tokens, compare: false }];
        let reply = told.ask(&everything, AT as i64 + 1_000, &Zone::named("UTC").unwrap(), |_| None)?;
        let Found::Totals { sum, .. } = &reply.answers[0].found else { panic!("{reply:?}") };
        Some((sum.tokens, reply.rev))
    }

    impl Reader {
        /// Whether it is told that all is well, of a state with so many tokens.
        fn rests_with(&self, told: &Told, tokens: f64) -> bool {
            let rev = self.last.lock().unwrap().as_ref().map(|told| told.rev);
            self.rests() && booked(told).is_some_and(|(booked, of)| (booked, Some(of)) == (tokens, rev))
        }

        /// Whether it is told that every session was looked through.
        fn has_all_looked_through(&self) -> bool {
            self.repairs.lock().unwrap().as_ref().is_some_and(|told| !told.checking)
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

    fn report(named: Option<&str>, held: Option<&str>, at: f64, calls: Vec<UsageCall>) -> CallReport {
        CallReport { agent: "claude".into(), named: named.map(Into::into), held: held.map(Into::into), place: place(), at, calls }
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_has_every_figure_whenever_it_comes() {
        let dir = tempfile::tempdir().unwrap();
        let usage = Usage::start_in(dir.path(), None);
        let early = Arc::new(Reader::default());
        usage.subscribe(early.clone());
        usage.bound("claude".into(), "s".into(), MADE);
        usage.book(report(None, Some("s"), AT, vec![call("a", AT, 100.0)]));
        early.until(|page| page.rests_with(&usage.told, 100.0)).await;
        assert_eq!(usage.since("claude".into(), "s".into(), AT, place(), "/s.jsonl".into()).await, Some(MADE), "a little before the newest call, and not before the first sight");
        usage.book(report(Some("s"), Some("next"), AT + 1.0, vec![call("a", AT, 130.0), total(AT + 1.0, 150.0)]));
        usage.book(report(None, None, AT, vec![call("nobody's", AT, 1_000.0)]));
        early.until(|page| page.rests_with(&usage.told, 150.0)).await;
        // What the total showed beside the call, by the store as it lies there.
        let inside = || {
            let window = Window { agent: "claude".into(), from: AT as i64 + 1, to: AT as i64 + 1_000 };
            let read = |cuts: &[Cut]| earlier::read(&usage.store, cuts);
            let reply = usage.told.ask(&[Question::Window(window)], AT as i64 + 2, &Zone::named("UTC").unwrap(), read).unwrap();
            match &reply.answers[0].found {
                Found::Window { steps, .. } => steps[0].tokens,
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
        assert_eq!(*late.last.lock().unwrap(), *early.last.lock().unwrap(), "at once");
        let told = Arc::clone(&usage.told);
        drop(usage);
        let stopped = |told: &LedgerTold| told.status.trouble == Some(TroubleForm::Stopped);
        late.until(|page| page.last.lock().unwrap().as_ref().is_some_and(stopped)).await;
        assert_eq!(booked(&told).map(|(tokens, _)| tokens), Some(150.0), "what is shown stays");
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
    async fn a_page_that_reads_the_files_it_is_asked_for_is_told_what_was_found() {
        let dir = tempfile::tempdir().unwrap();
        let usage = Usage::start_in(dir.path(), None);
        let page = Arc::new(Reader::default());
        usage.subscribe(page.clone());
        usage.bound("claude".into(), "s".into(), MADE);
        usage.book(report(None, Some("s"), AT, vec![call("a", AT, 100.0), total(AT + 1.0, 100.0)]));
        page.until(|page| page.rests_with(&usage.told, 100.0)).await;
        drop(usage);
        let store = rusqlite::Connection::open(dir.path().join(STORE_FILE)).unwrap();
        let more = "UPDATE bucket SET tokens = json_set(tokens, '$.output', 130.0, '$.total', 130.0)";
        assert_eq!(store.execute(more, []).unwrap(), 1);
        drop(store);

        let usage = Usage::start_in(dir.path(), None);
        let page = Arc::new(Reader::default());
        usage.subscribe(page.clone());
        page.until(|page| page.repairs.lock().unwrap().is_some()).await;
        assert!(!page.has_all_looked_through());
        usage.page_reads();
        page.until(|page| !page.asked.lock().unwrap().is_empty()).await;
        let UsageTold::ReadFiles { attempt, session } = page.asked.lock().unwrap()[0].clone() else { panic!("nobody listens to notices") };
        assert_eq!(session.id, "s");
        usage.files_read(attempt, Vec::new());
        page.until(Reader::has_all_looked_through).await;
        let told = page.repairs.lock().unwrap().clone().unwrap();
        assert_eq!((told.offered.len(), &told.unchecked[0].why[..]), (0, &[Why::NotInFile][..]));

        let late = Arc::new(Reader::default());
        usage.subscribe(late.clone());
        assert_eq!(late.repairs.lock().unwrap().as_ref(), Some(&told), "at once");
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
        assert_eq!(booked(&usage.told).map(|(tokens, _)| tokens), Some(100.0));
        usage.book(report(None, Some("s"), AT + 1.0, vec![call("b", AT + 1.0, 1.0)]));
        tokio::task::yield_now().await;
        let began = std::time::Instant::now();
        usage.settled(Duration::ZERO).await;
        assert!(began.elapsed() < Duration::from_millis(100));
    }
}

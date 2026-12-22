//! The ledger's part in what an older build counted twice: it looks through
//! the sessions that may hold some, and takes lines away, keeps them or puts
//! them back as it is asked to. What a double count is, and what a decision
//! changes, is [`super::super::repair`]'s.
//!
//! - THE FILES ARE THE PAGE'S TO READ, AND THE LEDGER ASKS FOR THEM: one
//!   session at a time, from when a page says that it can read any, and on a
//!   store that takes changes. The sessions are named once per run. After
//!   trouble it goes on with those that are left.
//! - EACH IS ONE OPERATION IN THE QUEUE, on the calls and buckets of one
//!   moment. Nothing it goes by is older: a line is proven anew before it is
//!   taken away. What the user decided goes ahead of a look, and does not wait
//!   for files that are being read.
//! - A LOOK THAT FAILS holds nothing up: after three tries it rests like a
//!   batch, and what was read for it stays.
//! - A COPY OF THE STORE COMES FIRST, checked, and one is enough for all its
//!   tries. Without one nothing is taken away.
//! - WHERE ANOTHER BUILD WROTE IN BETWEEN it is worked out anew without
//!   asking. After three tries in all nothing is done, and that is said.
//! - A WRITE THAT LANDED UNHEARD is found by its decisions once the store is
//!   loaded again, after the last try too, and not repeated. While the store
//!   cannot be loaded nobody is told that nothing was done.
//! - WHAT WAS FOUND IN A SESSION HOLDS ONLY WITH THE DECISIONS IT WAS FOUND
//!   BESIDE. One that a load brings to light, from whomever it is, and nothing
//!   is offered there before it was looked through again.
//! - CALLS AND TOTALS OVER 90 DAYS OLD ARE THE PROOF, so they are kept until
//!   every session named was looked through and nothing is left to decide. A
//!   decision can uncover another line: its session is looked through again
//!   first.

use super::super::repair::decided::{apply, keep, left, undo, Correcting, NotNow, Offer, Outcome, Pick};
use super::super::repair::listed::{listed, Listed};
use super::super::repair::{check, sieve, Checked, Line, SessionFile, Stored};
use super::*;
use crate::domain::booking::SessionCall;

/// How long until calls and totals that grew too old are looked for again.
const FORGET_EVERY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

/// What the user decided.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Take lines away. `files` are those of the sessions of the offered ones,
    /// read anew.
    Apply { picks: Vec<Pick>, files: BTreeMap<Session, Vec<SessionFile>> },
    Keep(Vec<Offer>),
    /// Put back what the decisions of these numbers took away.
    Undo(Vec<i64>),
}

/// What is said to it.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// From when a file is read again, unix ms.
    ReadFrom(f64),
    Decided(Outcome),
    NotNow(NotNow),
}

/// A job, and how far it got.
#[derive(Clone, Debug)]
pub(super) struct Asking {
    ask: Ask,
    job: Arc<Job>,
    now: f64,
    tries: u32,
    copy: Option<String>,
    /// What was decided and is to be written, or was, unheard.
    written: Option<(Arc<Correcting>, Outcome)>,
    /// How a write of it ended is not known, and the store was not loaded
    /// since.
    unheard: bool,
    /// It had its last try, and that is what is said if it did not land.
    over: Option<TroubleCode>,
}

/// A session that was named: what was found in it, once it was looked through.
type Look = Option<Arc<Checked>>;

/// A session whose files the page is asked for.
#[derive(Clone, Debug)]
struct Reading {
    attempt: u64,
    session: Session,
    /// Kept until the session was looked through.
    came: Option<Came>,
}

#[derive(Clone, Debug)]
struct Came {
    files: Arc<Vec<SessionFile>>,
    now: f64,
}

/// What calls are read for.
#[derive(Clone, Copy, Debug)]
pub(super) enum CallsFor {
    /// The first of the jobs.
    Job,
    /// Naming the sessions to look through, by what is known at `now`.
    Naming { now: f64 },
    /// The session whose files came.
    Look,
}

#[derive(Clone, Debug)]
pub(super) struct Repairs {
    jobs: VecDeque<Asking>,
    /// None before the sessions were named.
    looks: Option<BTreeMap<Session, Look>>,
    /// Those a line was decided in since they were looked through.
    once_more: BTreeSet<Session>,
    /// When a page last said that it can read files.
    reader: Option<f64>,
    /// One at a time.
    reading: Option<Reading>,
    /// Of the naming and the looks.
    pub(super) turn: Turn,
    /// The latest the clock is known to have been.
    today: f64,
    /// Calls and totals from before this are to go.
    forget: Option<f64>,
    forgotten: f64,
}

impl Default for Repairs {
    fn default() -> Repairs {
        Repairs {
            jobs: VecDeque::new(),
            looks: None,
            once_more: BTreeSet::new(),
            reader: None,
            reading: None,
            turn: Turn::Try(0),
            today: f64::NEG_INFINITY,
            forget: None,
            forgotten: f64::NEG_INFINITY,
        }
    }
}

impl Repairs {
    /// Every session named was looked through, none is about to be, and no
    /// line is undecided. One that nothing can be proven of holds nothing up.
    fn settled(&self) -> bool {
        let settled = |look: &Look| look.as_ref().is_some_and(|checked| checked.lines.is_empty());
        self.reading.is_none() && self.once_more.is_empty() && self.looks.as_ref().is_some_and(|looks| looks.values().all(settled))
    }

    /// The next session that needs a look: one the user just decided in goes
    /// first.
    fn unseen(&self) -> Option<&Session> {
        let looks = self.looks.as_ref()?;
        self.once_more.first().or_else(|| looks.iter().find(|(_, look)| look.is_none()).map(|(session, _)| session))
    }

    /// The files the page is to read, and the attempt it answers by.
    pub(super) fn to_read(&self) -> Option<(u64, &Session)> {
        self.reading.as_ref().filter(|reading| reading.came.is_none()).map(|reading| (reading.attempt, &reading.session))
    }

    pub(super) fn forget(&self) -> Option<f64> {
        self.forget.filter(|_| self.settled())
    }

    pub(super) fn it_is(&mut self, now: f64) {
        self.today = self.today.max(now);
        let before = self.today - HORIZON_MS;
        if self.settled() && before - self.forgotten >= FORGET_EVERY_MS {
            self.forget = Some(before);
        }
    }

    pub(super) fn forgot(&mut self, before: f64) {
        self.forgotten = before;
        self.forget = None;
    }
}

impl State {
    /// The double counts, to show; none before anything is loaded.
    pub fn repairs(&self) -> Option<Listed> {
        let looks = self.repairs.looks.as_ref();
        let checked = looks.map(|looks| looks.iter().map(|(session, look)| (session.clone(), look.as_deref())).collect());
        let listed = listed(self.contents.as_ref()?, checked.as_ref());
        Some(Listed { checking: listed.checking || !self.repairs.once_more.is_empty(), ..listed })
    }

    pub(super) fn ask_repair(&mut self, ask: Ask, job: Arc<Job>, now: f64) {
        self.repairs.jobs.push_back(Asking { ask, job, now, tries: 0, copy: None, written: None, unheard: false, over: None });
    }

    /// A page can read files. Whichever was asked before is gone, and does not
    /// answer any more.
    pub(super) fn page_reads(&mut self, now: f64) {
        self.repairs.reader = Some(now);
        let attempt = self.ticket();
        if let Some(reading) = self.repairs.reading.as_mut().filter(|reading| reading.came.is_none()) {
            reading.attempt = attempt;
        }
    }

    pub(super) fn files_read(&mut self, attempt: u64, files: Vec<SessionFile>, now: f64) {
        let is_out = |reading: &&mut Reading| reading.came.is_none() && reading.attempt == attempt;
        if let Some(reading) = self.repairs.reading.as_mut().filter(is_out) {
            reading.came = Some(Came { files: Arc::new(files), now });
        }
    }

    /// The page is asked for the files of the next session that needs a look.
    pub(super) fn ask_for_files(&mut self) {
        let Repairs { reader, reading, .. } = &self.repairs;
        let is_usable = matches!(self.store, Store::Ready { .. }) && self.limited.is_none();
        if reader.is_none() || reading.is_some() || !is_usable {
            return;
        }
        if let Some(session) = self.repairs.unseen().cloned() {
            self.repairs.reading = Some(Reading { attempt: self.ticket(), session, came: None });
        }
    }

    /// Nobody is left waiting for a store that takes no change.
    pub(super) fn turn_repairs_away(&mut self) {
        let why = match (&self.store, &self.limited, &self.trouble) {
            (Store::Unusable { .. }, _, Some(trouble)) => NotNow::Trouble(trouble.clone()),
            (Store::Ready { .. }, Some(_), _) => NotNow::Limited,
            _ => return,
        };
        for asking in std::mem::take(&mut self.repairs.jobs) {
            let why = match why.clone() {
                NotNow::Trouble(trouble) if asking.unheard => NotNow::Unheard(trouble),
                why => why,
            };
            self.replies.push((asking.ask, Answer::NotNow(why)));
        }
    }

    /// The first step of what is next, the calls it goes by: of the job that
    /// waits first, and without one of the naming or of a look.
    pub(super) fn next_repair(&self, contents: &Contents) -> Option<Step> {
        let Some(Asking { job, .. }) = self.repairs.jobs.front() else { return self.next_look(contents) };
        let of = match &**job {
            Job::Apply { picks, .. } => {
                let offered = picks.iter().filter_map(|pick| match pick {
                    Pick::Offered(offer) => Some((offer.session.clone(), f64::NEG_INFINITY)),
                    Pick::Decided { .. } => None,
                });
                offered.collect()
            }
            Job::Keep(_) | Job::Undo(_) => BTreeMap::new(),
        };
        Some(Step::Calls { of: Arc::new(of), what_for: CallsFor::Job })
    }

    fn next_look(&self, contents: &Contents) -> Option<Step> {
        let Repairs { reader, reading, turn, looks, .. } = &self.repairs;
        let now = reader.filter(|_| self.limited.is_none() && !matches!(turn, Turn::Rest(_)))?;
        if looks.is_none() {
            let from = |suspects: &Vec<sieve::Suspect>| suspects.iter().map(|suspect| suspect.after).fold(f64::INFINITY, f64::min);
            let of = sieve::suspects(contents, now).iter().map(|(session, suspects)| (session.clone(), from(suspects))).collect();
            return Some(Step::Calls { of: Arc::new(of), what_for: CallsFor::Naming { now } });
        }
        let Reading { session, .. } = reading.as_ref().filter(|reading| reading.came.is_some())?;
        Some(Step::Calls { of: Arc::new(BTreeMap::from([(session.clone(), f64::NEG_INFINITY)])), what_for: CallsFor::Look })
    }

    /// The calls are here.
    pub(super) fn heard_calls(&mut self, what_for: CallsFor, calls: &BTreeMap<Session, Vec<SessionCall>>) {
        match what_for {
            CallsFor::Job => self.decide_job(calls),
            CallsFor::Naming { now } => self.name(now, calls),
            CallsFor::Look => self.look(calls),
        }
    }

    fn name(&mut self, now: f64, calls: &BTreeMap<Session, Vec<SessionCall>>) {
        let Some(contents) = &self.contents else { return };
        let named = sieve::named(sieve::suspects(contents, now), calls);
        self.repairs.looks = Some(named.into_iter().map(|session| (session, None)).collect());
        self.repairs.once_more.clear();
        self.repairs.turn = Turn::Try(0);
        self.repairs.it_is(now);
    }

    fn look(&mut self, calls: &BTreeMap<Session, Vec<SessionCall>>) {
        let Some(contents) = &self.contents else { return };
        let Some(Reading { session, came: Some(Came { files, now }), .. }) = self.repairs.reading.take() else { return };
        let checked = looked(contents, &session, calls, &files, now);
        self.looked_through(&session, checked);
        self.repairs.turn = Turn::Try(0);
        self.repairs.it_is(now);
    }

    /// The job that waits first is decided by `calls`.
    fn decide_job(&mut self, calls: &BTreeMap<Session, Vec<SessionCall>>) {
        let Some(contents) = self.contents.clone() else { return };
        let Some(asking) = self.repairs.jobs.pop_front() else { return };
        let now = asking.now;
        let (correcting, outcome) = match &*asking.job {
            Job::Apply { picks, files } => {
                let sessions: BTreeSet<&Session> = picks.iter().filter_map(|pick| if let Pick::Offered(offer) = pick { Some(&offer.session) } else { None }).collect();
                let files = |session: &Session| files.get(session).map(Vec::as_slice).unwrap_or_default();
                let look = |session: &Session| looked(&contents, session, calls, files(session), now);
                let checked: BTreeMap<Session, Checked> = sessions.into_iter().map(|session| (session.clone(), look(session))).collect();
                let decided = apply(&contents, picks, &checked);
                // Shown as they are now, whatever becomes of the change.
                for (session, checked) in checked {
                    self.looked_through(&session, checked);
                }
                decided
            }
            Job::Keep(offers) => {
                let looks = &self.repairs.looks;
                let offered = |session: &Session| -> &[Line] {
                    let look = looks.as_ref().and_then(|looks| looks.get(session)?.as_deref());
                    look.map(|checked| checked.lines.as_slice()).unwrap_or_default()
                };
                keep(&contents, offers, offered)
            }
            Job::Undo(ids) => undo(&contents, ids),
        };
        if correcting.corrections.is_empty() {
            self.repairs.it_is(now);
            return self.replies.push((asking.ask, Answer::Decided(outcome)));
        }
        let copies = asking.copy.is_none() && matches!(&*asking.job, Job::Apply { .. });
        self.repairs.jobs.push_front(Asking { written: Some((Arc::new(correcting), outcome)), ..asking });
        let step = if copies { Some(Step::Copy(CopyFor::Repair)) } else { self.correction(&contents) };
        self.flight = step.map(|step| Flight { ticket: self.ticket(), step });
    }

    /// Of a session that was named, or of one a line was chosen in.
    fn looked_through(&mut self, session: &Session, checked: Checked) {
        if let Some(looks) = &mut self.repairs.looks {
            looks.insert(session.clone(), Some(Arc::new(checked)));
            self.repairs.once_more.remove(session);
        }
    }

    /// The write of the job under way.
    fn correction(&self, contents: &Contents) -> Option<Step> {
        let (written, _) = self.repairs.jobs.front()?.written.as_ref()?;
        let write = Arc::new(Write::Correct(written.clone()));
        Some(Step::Write { of: Origin::Repair, write, count_sum: self.sum(contents.counted()) })
    }

    pub(super) fn copied_for_a_repair(&mut self, kept: Result<String, NoBackup>) {
        match kept {
            Ok(name) => {
                if let Some(asking) = self.repairs.jobs.front_mut() {
                    asking.copy = Some(name);
                }
                // Nothing of ours came between, and whatever else did, the
                // write notices.
                let step = self.contents.as_ref().and_then(|contents| self.correction(contents));
                self.flight = step.map(|step| Flight { ticket: self.ticket(), step });
            }
            Err(why) => {
                if let Some(asking) = self.repairs.jobs.pop_front() {
                    self.replies.push((asking.ask, Answer::NotNow(NotNow::NoCopy(why))));
                }
            }
        }
    }

    /// A step of the job under way did not succeed, as far as is known, and
    /// the store is loaded again. `code` is what is said if that was its last
    /// try and did not land.
    pub(super) fn repair_failed(&mut self, code: TroubleCode) {
        let Some(asking) = self.repairs.jobs.front_mut() else { return };
        asking.tries += 1;
        asking.over = (asking.tries >= TRIES).then_some(code);
    }

    /// No word came of `step`, or one that does not tell whether it landed.
    pub(super) fn unheard_of(&mut self, step: &Step) {
        if let (Step::Write { of: Origin::Repair, .. }, Some(asking)) = (step, self.repairs.jobs.front_mut()) {
            asking.unheard = true;
        }
    }

    /// The store was loaded again: how a write ended that nobody heard of is
    /// plain now. `before` is what was held until then.
    pub(super) fn repairs_loaded(&mut self, before: Option<&Contents>) {
        let Some(contents) = &self.contents else { return };
        if let Some(looks) = &mut self.repairs.looks {
            let is_news = |(id, correction): &(&i64, &Correction)| before.and_then(|before| before.corrections.get(*id)) != Some(*correction);
            for (_, correction) in contents.corrections.iter().filter(is_news) {
                if let Some(look) = looks.get_mut(&correction.session) {
                    *look = None;
                }
            }
        }
        let Some(asking) = self.repairs.jobs.front_mut() else { return };
        asking.unheard = false;
        let landed = asking.written.as_ref().is_some_and(|(written, _)| written.is_in(contents));
        if !landed && asking.over.is_none() {
            return;
        }
        let Some(asking) = self.repairs.jobs.pop_front() else { return };
        match asking.over {
            Some(code) if !landed => self.replies.push((asking.ask, Answer::NotNow(NotNow::Trouble(Trouble { code, why: String::new() })))),
            _ => self.repaired(asking),
        }
    }

    /// The write of the job under way landed.
    pub(super) fn repair_landed(&mut self) {
        if let Some(asking) = self.repairs.jobs.pop_front() {
            self.repaired(asking);
        }
    }

    /// What was decided holds: its lines are offered no more, and whichever
    /// session it is in is looked through once more.
    fn repaired(&mut self, Asking { ask, written, copy, now, .. }: Asking) {
        let Some((written, outcome)) = written else { return };
        for correction in written.corrections.values() {
            let look = self.repairs.looks.as_mut().and_then(|looks| looks.get_mut(&correction.session)?.as_mut());
            if let Some(checked) = look.filter(|checked| checked.lines.contains(&correction.line)) {
                Arc::make_mut(checked).lines.retain(|line| *line != correction.line);
            }
            self.repairs.once_more.insert(correction.session.clone());
        }
        self.repairs.it_is(now);
        self.replies.push((ask, Answer::Decided(Outcome { copy, ..outcome })));
    }
}

/// What `files` show in the session, by its calls and what is booked of it.
fn looked(contents: &Contents, session: &Session, calls: &BTreeMap<Session, Vec<SessionCall>>, files: &[SessionFile], now: f64) -> Checked {
    let Some(held) = contents.held(session) else { return Checked::default() };
    let calls = calls.get(session).map(Vec::as_slice).unwrap_or_default();
    check(&Stored { session, held: &held, calls, left: &left(contents, session) }, files, now)
}

impl Contents {
    /// As the decisions leave it.
    pub(super) fn correct(&mut self, correcting: &Correcting) {
        for ((session, slot), tokens) in &correcting.buckets {
            let spent = self.sessions.get_mut(session).map(Arc::make_mut);
            if let Some(bucket) = spent.and_then(|spent| spent.buckets.get_mut(slot)) {
                bucket.tokens = tokens.clone();
            }
        }
        for (session, model) in &correcting.anew {
            let Some(spent) = self.sessions.get_mut(session).map(Arc::make_mut) else { continue };
            for account in spent.accounts.values_mut().filter(|account| account.model.as_ref() == Some(model)) {
                account.amounts = None;
            }
        }
        self.corrections.extend(correcting.corrections.iter().map(|(id, correction)| (*id, correction.clone())));
    }

    /// Without the calls and totals from before then. An account goes on
    /// without its total, but for one the store has nothing else of.
    pub(super) fn forget(&mut self, before: f64) {
        for spent in self.sessions.values_mut() {
            let is_old = |account: &Account| account.last.as_ref().is_some_and(|last| last.at < before);
            let newest_is_old = spent.newest_call.is_some_and(|newest| newest < before);
            if !newest_is_old && !spent.accounts.values().any(is_old) {
                continue;
            }
            let spent = Arc::make_mut(spent);
            spent.newest_call = spent.newest_call.filter(|_| !newest_is_old);
            spent.accounts.retain(|_, account| !is_old(account) || account.model.is_some());
            for account in spent.accounts.values_mut().filter(|account| is_old(account)) {
                account.last = None;
            }
        }
    }
}

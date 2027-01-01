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

use super::*;
use crate::domain::booking::SessionCall;
use crate::domain::repair::decided::{apply, keep, left, undo, Correcting, NotNow, Offer, Outcome, Pick};
use crate::domain::repair::listed::{listed, Listed};
use crate::domain::repair::{check, sieve, Checked, Line, SessionFile, Stored};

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

/// Only the inputs the page needs. A reader can build the list after
/// releasing the ledger, and keep just the version until the next change.
pub(crate) struct RepairInput {
    pub(crate) version: Arc<()>,
    contents: Contents,
    checked: Map<Session, Arc<Checked>>,
    checking: bool,
}

impl RepairInput {
    pub(crate) fn listed(self) -> Listed {
        listed(&self.contents, &self.checked, self.checking)
    }
}

/// A session whose files the page is asked for.
#[derive(Clone, Debug)]
struct Reading {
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
#[derive(Clone, Debug)]
pub(super) enum CallsFor {
    /// The first of the jobs.
    Job,
    /// Naming the sessions to look through, by what is known at `now`.
    Naming { now: f64, suspects: Arc<BTreeMap<Session, Vec<sieve::Suspect>>> },
    /// The session whose files came.
    Look,
}

#[derive(Clone, Debug)]
pub(super) struct Repairs {
    jobs: Arc<VecDeque<Asking>>,
    /// None before the sessions were named.
    looks: Option<Map<Session, Arc<Checked>>>,
    /// Named, but not looked through yet.
    pending: Set<Session>,
    /// Only changes to these buckets can change a row already on the page.
    offered: Set<(Session, Slot)>,
    decided: Set<(Session, Slot)>,
    version: Arc<()>,
    /// Those a line was decided in since they were looked through.
    once_more: Set<Session>,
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
            jobs: Arc::default(),
            looks: None,
            pending: Set::default(),
            offered: Set::default(),
            decided: Set::default(),
            version: Arc::default(),
            once_more: Set::default(),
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
        self.reading.is_none() && !self.checking() && self.offered.is_empty()
    }

    fn checking(&self) -> bool {
        self.looks.is_none() || !self.pending.is_empty() || !self.once_more.is_empty()
    }

    pub(super) fn changed(&mut self) {
        self.version = Arc::new(());
    }

    pub(super) fn bucket_changed(&mut self, session: &Session, slot: &Slot) {
        if self.offered.is_empty() && self.decided.is_empty() {
            return;
        }
        let key = (session.clone(), slot.clone());
        if self.offered.contains(&key) || self.decided.contains(&key) {
            self.changed();
        }
    }

    /// Replace all the lines for this session together. More than one line
    /// can use the same bucket.
    fn replace(&mut self, session: &Session, checked: Option<Checked>) {
        let Some(looks) = &mut self.looks else { return };
        if let Some(old) = looks.get(session) {
            for line in &old.lines {
                self.offered.remove_mut(&(session.clone(), line.slot()));
            }
        }
        if let Some(checked) = checked {
            for line in &checked.lines {
                self.offered.insert_mut((session.clone(), line.slot()));
            }
            looks.insert_mut(session.clone(), Arc::new(checked));
            self.pending.remove_mut(session);
        } else {
            looks.remove_mut(session);
            self.pending.insert_mut(session.clone());
        }
    }

    /// The next session that needs a look: one the user just decided in goes
    /// first.
    fn unseen(&self) -> Option<&Session> {
        self.looks.as_ref()?;
        self.once_more.first().or_else(|| self.pending.first())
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
        self.repair_input().map(RepairInput::listed)
    }

    pub(crate) fn repair_input(&self) -> Option<RepairInput> {
        Some(RepairInput {
            contents: self.contents.clone()?,
            checked: self.repairs.looks.clone().unwrap_or_default(),
            checking: self.repairs.checking(),
            version: Arc::clone(&self.repairs.version),
        })
    }

    pub(super) fn ask_repair(&mut self, ask: Ask, job: Arc<Job>, now: f64) {
        Arc::make_mut(&mut self.repairs.jobs).push_back(Asking { ask, job, now, tries: 0, copy: None, written: None, unheard: false, over: None });
    }

    pub(super) fn files_read(&mut self, attempt: u64, files: Vec<SessionFile>, now: f64) {
        if !self.readings.files_read(attempt) {
            return;
        }
        if let Some(reading) = &mut self.repairs.reading {
            reading.came = Some(Came { files: Arc::new(files), now });
        }
    }

    /// The files of the next session that needs a look, to be asked for. Only
    /// a store that was ready, and a page that reads, had any named: see
    /// [`State::next_look`].
    pub(super) fn next_files(&mut self) -> Option<Want> {
        let session = self.repairs.unseen().filter(|_| self.repairs.reading.is_none())?.clone();
        self.repairs.reading = Some(Reading { session: session.clone(), came: None });
        Some(Want::Files(session))
    }

    /// Nobody is left waiting for a store that takes no change.
    pub(super) fn turn_repairs_away(&mut self) {
        let (Store::Unusable { .. }, Some(trouble)) = (&self.store, &self.trouble) else { return };
        for asking in Arc::unwrap_or_clone(std::mem::take(&mut self.repairs.jobs)) {
            let why = if asking.unheard { NotNow::Unheard } else { NotNow::Trouble };
            self.replies.push((asking.ask, Answer::NotNow(why(trouble.clone()))));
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
        let Repairs { reading, turn, looks, .. } = &self.repairs;
        let now = self.readings.reader.filter(|_| !matches!(turn, Turn::Rest(_)))?;
        if looks.is_none() {
            // They are named by all that will be booked of them.
            if self.ends.any_left() {
                return None;
            }
            let from = |suspects: &Vec<sieve::Suspect>| suspects.iter().map(|suspect| suspect.after).fold(f64::INFINITY, f64::min);
            let suspects = Arc::new(sieve::suspects(contents, now));
            let of = suspects.iter().map(|(session, suspects)| (session.clone(), from(suspects))).collect();
            return Some(Step::Calls { of: Arc::new(of), what_for: CallsFor::Naming { now, suspects } });
        }
        let Reading { session, .. } = reading.as_ref().filter(|reading| reading.came.is_some())?;
        Some(Step::Calls { of: Arc::new(BTreeMap::from([(session.clone(), f64::NEG_INFINITY)])), what_for: CallsFor::Look })
    }

    /// The calls are here.
    pub(super) fn heard_calls(&mut self, what_for: CallsFor, calls: &BTreeMap<Session, Vec<SessionCall>>) {
        match what_for {
            CallsFor::Job => self.decide_job(calls),
            CallsFor::Naming { now, suspects } => self.name(now, sieve::named(&suspects, calls)),
            CallsFor::Look => self.look(calls),
        }
    }

    fn name(&mut self, now: f64, named: BTreeSet<Session>) {
        self.repairs.looks = Some(Map::default());
        self.repairs.pending = named.into_iter().collect();
        self.repairs.once_more = Set::default();
        if !self.repairs.checking() {
            self.repairs.changed();
        }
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
        let Some(asking) = Arc::make_mut(&mut self.repairs.jobs).pop_front() else { return };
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
                    let look = looks.as_ref().and_then(|looks| looks.get(session));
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
        Arc::make_mut(&mut self.repairs.jobs).push_front(Asking { written: Some((Arc::new(correcting), outcome)), ..asking });
        let step = if copies { Some(Step::Copy(CopyFor::Repair)) } else { self.correction() };
        self.flight = step.map(|step| Flight { ticket: self.ticket(), step });
    }

    /// Of a session that was named, or of one a line was chosen in.
    fn looked_through(&mut self, session: &Session, checked: Checked) {
        let Some(looks) = &self.repairs.looks else { return };
        let visible = |look: &Checked| !look.lines.is_empty() || !look.refused.is_empty();
        let rows = visible(&checked) || looks.get(session).is_some_and(|old| visible(old));
        let checking = self.repairs.checking();
        self.repairs.replace(session, Some(checked));
        self.repairs.once_more.remove_mut(session);
        if rows || checking != self.repairs.checking() {
            self.repairs.changed();
        }
    }

    /// The write of the job under way.
    fn correction(&self) -> Option<Step> {
        let (written, _) = self.repairs.jobs.front()?.written.as_ref()?;
        let write = Arc::new(Write::Correct(written.clone()));
        Some(Step::Write { of: Origin::Repair, write })
    }

    pub(super) fn copied_for_a_repair(&mut self, kept: Result<String, NoBackup>) {
        match kept {
            Ok(name) => {
                if let Some(asking) = Arc::make_mut(&mut self.repairs.jobs).front_mut() {
                    asking.copy = Some(name);
                }
                // Nothing of ours came between, and whatever else did, the
                // write notices.
                let step = self.correction();
                self.flight = step.map(|step| Flight { ticket: self.ticket(), step });
            }
            Err(why) => {
                if let Some(asking) = Arc::make_mut(&mut self.repairs.jobs).pop_front() {
                    self.replies.push((asking.ask, Answer::NotNow(NotNow::NoCopy(why))));
                }
            }
        }
    }

    /// A step of the job under way did not succeed, as far as is known, and
    /// the store is loaded again. `code` is what is said if that was its last
    /// try and did not land.
    pub(super) fn repair_failed(&mut self, code: TroubleCode) {
        let Some(asking) = Arc::make_mut(&mut self.repairs.jobs).front_mut() else { return };
        asking.tries += 1;
        asking.over = (asking.tries >= TRIES).then_some(code);
    }

    /// No word came of `step`, or one that does not tell whether it landed.
    pub(super) fn unheard_of(&mut self, step: &Step) {
        if let (Step::Write { of: Origin::Repair, .. }, Some(asking)) = (step, Arc::make_mut(&mut self.repairs.jobs).front_mut()) {
            asking.unheard = true;
        }
    }

    /// The store was loaded again: how a write ended that nobody heard of is
    /// plain now. `before` is what was held until then.
    pub(super) fn repairs_loaded(&mut self, before: Option<&Contents>) {
        let Some(contents) = &self.contents else { return };
        self.repairs.changed();
        self.repairs.decided = Set::default();
        for (id, correction) in &contents.corrections {
            let session = &correction.session;
            self.repairs.decided.insert_mut((session.clone(), correction.line.slot()));
            if before.and_then(|before| before.corrections.get(id)) != Some(correction)
                && self.repairs.looks.as_ref().is_some_and(|looks| looks.contains_key(session))
            {
                self.repairs.replace(session, None);
            }
        }
        let Some(asking) = Arc::make_mut(&mut self.repairs.jobs).front_mut() else { return };
        asking.unheard = false;
        let landed = asking.written.as_ref().is_some_and(|(written, _)| written.is_in(contents));
        if !landed && asking.over.is_none() {
            return;
        }
        let Some(asking) = Arc::make_mut(&mut self.repairs.jobs).pop_front() else { return };
        match asking.over {
            Some(code) if !landed => self.replies.push((asking.ask, Answer::NotNow(NotNow::Trouble(Trouble { code, why: String::new() })))),
            _ => self.repaired(asking),
        }
    }

    /// The write of the job under way landed.
    pub(super) fn repair_landed(&mut self) {
        if let Some(asking) = Arc::make_mut(&mut self.repairs.jobs).pop_front() {
            self.repaired(asking);
        }
    }

    /// What was decided holds: its lines are offered no more, and whichever
    /// session it is in is looked through once more.
    fn repaired(&mut self, Asking { ask, written, copy, now, .. }: Asking) {
        let Some((written, outcome)) = written else { return };
        self.repairs.changed();
        // A look proves at most one line per model and quarter. Several
        // decisions can use its bucket, so still compare the entire line.
        let mut decided: BTreeMap<&Session, BTreeMap<Slot, Vec<&Line>>> = BTreeMap::new();
        for correction in written.corrections.values() {
            decided.entry(&correction.session).or_default().entry(correction.line.slot()).or_default().push(&correction.line);
        }
        for (session, slots) in decided {
            self.repairs.once_more.insert_mut(session.clone());
            for slot in slots.keys() {
                self.repairs.decided.insert_mut((session.clone(), slot.clone()));
            }
            let Some(look) = self.repairs.looks.as_ref().and_then(|looks| looks.get(session)) else { continue };
            let mut checked = (**look).clone();
            checked.lines.retain(|line| slots.get(&line.slot()).is_none_or(|lines| !lines.contains(&line)));
            if checked.lines.len() != look.lines.len() {
                self.repairs.replace(session, Some(checked));
            }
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
            let spent = session_mut(&mut self.sessions, session);
            if let Some(bucket) = spent.and_then(|spent| spent.buckets.get_mut(slot)) {
                bucket.tokens = tokens.clone();
                self.recent.record(session, slot);
            }
        }
        for (session, model) in &correcting.anew {
            let Some(spent) = session_mut(&mut self.sessions, session) else { continue };
            let index = spent.index.clone();
            for key in index.of_model(model) {
                let account = &spent.accounts[key];
                if account.amounts.is_some() {
                    spent.account(&mut self.starts, *key, Some(Account { amounts: None, ..account.clone() }));
                }
            }
        }
        for (id, correction) in &correcting.corrections {
            self.corrections.insert_mut(*id, correction.clone());
        }
    }

    /// Without the calls and totals from before then. An account goes on
    /// without its total, but for one the store has nothing else of.
    pub(super) fn forget(&mut self, before: f64) {
        for (session, spent) in &self.sessions.clone() {
            let is_old = |account: &Account| account.last.as_ref().is_some_and(|last| last.at < before);
            let newest_is_old = spent.newest_call.is_some_and(|newest| newest < before);
            if !newest_is_old && !spent.accounts.values().any(is_old) {
                continue;
            }
            let updated = session_mut(&mut self.sessions, session).expect("a session just read");
            updated.newest_call = spent.newest_call.filter(|_| !newest_is_old);
            for (key, account) in spent.accounts.iter().filter(|(_, account)| is_old(account)) {
                let kept = account.model.as_ref().map(|_| Account { last: None, ..account.clone() });
                updated.account(&mut self.starts, *key, kept);
            }
        }
    }
}

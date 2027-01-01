//! The ledger's machine: the one owner of what is booked, and of every write
//! to the store it is kept in. The rule of what a batch adds is
//! [`super::booking`]'s; this decides when it is asked, and what becomes of
//! a write whose end is not known.
//!
//! The rules it holds:
//!
//! - ONE OPERATION AT A TIME. A batch is read for, decided and written with
//!   no other write of ours in between.
//! - A WRITE HOLDS ONLY ON THE STORE IT WAS DECIDED ON. It names the [`Mark`]
//!   the store had; one that moved on — our own write landed unheard, somebody
//!   else wrote — refuses it, and nothing is written.
//! - WHEN IN DOUBT, LOAD AGAIN. A write that failed, was refused or never
//!   answered is not repeated: the store is loaded, and the batch decided
//!   anew from what is there. If it had landed, the facts say so and nothing
//!   is booked twice.
//! - WHAT IS SHOWN IS WHAT WAS KEPT. A figure changes in memory only once its
//!   write has landed.
//! - A SESSION'S FIRST SIGHT IS KEPT AHEAD OF ITS CALLS, and never moved: a
//!   call from before it is not the deck's to book, so losing it to an app
//!   that is killed would lose every call made before the next one.
//! - NOTHING BLOCKS THE QUEUE FOR GOOD. What failed three times in a row, on
//!   a store that takes other writes, rests: ten minutes later it has one
//!   more try, and so on. A batch waits with the later ones of its session
//!   meanwhile, and all others go on. One whose later try fails too is set
//!   aside as it came, where that is possible — unless the facts then say
//!   that its write had landed.
//! - A FULL DISK IS THE STORE'S TROUBLE, and never counts against a batch.
//! - OLD USAGE GETS ITS TEAM ONCE, from what the deck and its session journal
//!   knew at the start, and only with a good copy of the store beside it.
//!   What it gets is [`super::places::teams`]' rule.
//! - ONE COPY FROM BEFORE A CHANGE IS ENOUGH: once the store was loaded, the
//!   older ones go. Which one stays is [`super::restore::which_stays`]'s to say.
//! - WHAT AN OLDER BUILD COUNTED TWICE leaves the figures only as the user
//!   decides, in the queue like everything else: see [`repairs`].
//! - WHAT AN AGENT WROTE AS IT WENT is read once its process has ended: see
//!   [`ends`].

#[cfg(test)]
pub(crate) mod disk;
pub mod ends;
mod price_index;
mod readings;
mod recent;
pub mod repairs;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm::pause::pause;
use keepdeck_fsm::{to, Next, Owed};
use rpds::{RedBlackTreeMapSync as Map, RedBlackTreeSetSync as Set};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::booking::account::Account;
use super::booking::runs::Runs;
use super::booking::{decide, AccountIndex, Batch, Changes, Facts, Held, Needs, SessionCall, Since, Starts, HORIZON_MS};
use super::bucket::{Bucket, Slot};
use super::catalogue::{self, CatalogueEntry};
use super::key::Key;
use super::model::Place;
use super::places::teams::{filling, Filling, KnownTeams};
use super::pricing::{Journal, PriceRow};
use super::repair::decided::{Correcting, Correction};
use super::repair::SessionFile;
use self::ends::{EndAnswer, Ends, UnreadEnd, PEACE};
use self::price_index::PriceIndex;
use self::recent::Recent;
use self::readings::{Readings, Want};
use self::repairs::{Answer, CallsFor, Job, Repairs};

/// How long a read of facts or a write may take before its answer is given up
/// on.
const DEADLINE: Duration = Duration::from_secs(60);

/// How often in a row an operation may fail, on a store that takes other
/// writes, before it rests; and how often a write may be refused before the
/// next load waits.
const TRIES: u32 = 3;

/// How long what used up its tries rests before it has one more.
const REST: Duration = Duration::from_secs(10 * 60);

/// How far before a session's newest booked call its file is read again — a
/// subagent's file is read on its own schedule, so its calls can land
/// slightly behind the root's.
const CATCH_UP_MS: f64 = 10.0 * 60.0 * 1000.0;

/// How long the calls of a report wait for more of their pane: a file read
/// again comes as a burst of them, and a subagent's calls right behind the
/// total that counts them.
const GATHERING: Duration = Duration::from_millis(250);

/// A conversation of one agent.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageSession")]
pub struct Session {
    pub agent: String,
    pub id: String,
}

impl Session {
    fn of(batch: &Batch) -> Session {
        Session { agent: batch.agent.clone(), id: batch.session.clone() }
    }
}

/// Which state of the store something was read from or decided on. The
/// store's to make and to compare; here it is only passed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// Raised by every write of ours.
    pub revision: i64,
    /// Changed by every write of anyone else.
    pub version: i64,
}

/// What is booked for one session.
#[derive(Clone, Debug, PartialEq)]
pub struct Spent {
    pub first_seen: f64,
    pub newest_call: Option<f64>,
    pub buckets: Map<Slot, Bucket>,
    /// Of its running totals.
    pub accounts: Map<Key, Account>,
    pub(crate) index: AccountIndex,
    /// The processes of its counts.
    pub runs: Runs,
}

impl Spent {
    pub(crate) fn seen(first_seen: f64) -> Spent {
        Spent { first_seen, newest_call: None, buckets: Map::default(), accounts: Map::default(), index: AccountIndex::default(), runs: Runs::default() }
    }
}

/// What the store holds, all of one moment.
#[derive(Clone, Debug, Default)]
pub struct Contents {
    /// A reader keeps its version while a writer replaces only the changed paths.
    pub sessions: Map<Session, Arc<Spent>>,
    pub(crate) starts: Starts,
    pub(crate) price_index: PriceIndex,
    pub(crate) recent: Recent,
    /// The buckets that are there and cannot be read.
    pub unreadable: Set<(Session, Slot)>,
    pub journal: Arc<Journal>,
    pub catalogue: Looked,
    /// Since when running totals are kept.
    pub totals_since: f64,
    /// How many rows and batches were set aside.
    pub held_back: u64,
    /// Old usage has all the teams it will ever get.
    pub teams_filled: bool,
    /// What was decided of double counts, by its number.
    pub corrections: Map<i64, Correction>,
    /// The highest number of a decision that is there and cannot be read; 0
    /// without one. No other gets it.
    pub unread_decision: i64,
    /// The ends of files that are owed, those that can be read.
    pub ends: Map<Session, Arc<UnreadEnd>>,
}

// A fresh load has its own change history even when the store is identical.
impl PartialEq for Contents {
    fn eq(&self, other: &Self) -> bool {
        self.sessions == other.sessions
            && self.starts == other.starts
            && self.price_index == other.price_index
            && self.unreadable == other.unreadable
            && self.journal == other.journal
            && self.catalogue == other.catalogue
            && self.totals_since == other.totals_since
            && self.held_back == other.held_back
            && self.teams_filled == other.teams_filled
            && self.corrections == other.corrections
            && self.unread_decision == other.unread_decision
            && self.ends == other.ends
    }
}

impl Spent {
    fn account(&mut self, starts: &mut Starts, key: Key, new: Option<Account>) {
        self.index.update(starts, self.first_seen, key, self.accounts.get(&key), new.as_ref());
        match new {
            Some(account) => self.accounts.insert_mut(key, account),
            None => {
                self.accounts.remove_mut(&key);
            }
        }
    }
}

// Even an unsuccessful get_mut can detach the root of a shared tree.
fn session_mut<'a>(sessions: &'a mut Map<Session, Arc<Spent>>, session: &Session) -> Option<&'a mut Spent> {
    if !sessions.contains_key(session) {
        return None;
    }
    sessions.get_mut(session).map(Arc::make_mut)
}

impl Contents {
    /// Build the derived data while the store still owns each session outright.
    pub(crate) fn with_sessions(mut self, sessions: impl Iterator<Item = (Session, Spent)>) -> Self {
        for (session, mut spent) in sessions {
            for (key, account) in &spent.accounts {
                spent.index.update(&mut self.starts, spent.first_seen, *key, None, Some(account));
            }
            for (slot, bucket) in &spent.buckets {
                self.price_index.record(slot, bucket, &self.journal);
            }
            self.sessions.insert_mut(session, Arc::new(spent));
        }
        self
    }

    /// Loaded: amounts are true only where their total is as we left it.
    pub fn checked(mut self) -> Contents {
        self.recent = Recent::default();
        for (session, spent) in &self.sessions.clone() {
            for (key, account) in &spent.accounts {
                let amounts = account.checked();
                if account.amounts != amounts {
                    let spent = session_mut(&mut self.sessions, session).expect("a session just read");
                    spent.account(&mut self.starts, *key, Some(Account { amounts, ..account.clone() }));
                }
            }
        }
        self
    }

    /// What a batch of `session` is decided on; none of one never seen.
    pub fn held(&self, session: &Session) -> Option<Held<'_>> {
        let spent = self.sessions.get(session)?;
        let first = Slot { quarter: i64::MIN, model: String::new(), mode: String::new(), tier: 0 };
        let unreadable = self.unreadable.range((session.clone(), first)..).take_while(|(of, _)| of == session);
        Some(Held {
            since: Since { first_seen: spent.first_seen, totals: self.totals_since },
            buckets: &spent.buckets,
            unreadable: unreadable.map(|(_, slot)| slot).collect(),
            accounts: &spent.accounts,
            runs: &spent.runs,
            starts: &self.starts,
            index: &spent.index,
        })
    }

    /// Whether every row reads the same in both, told without reading them:
    /// a false may be wrong, as after a load.
    pub fn same_rows(&self, other: &Contents) -> bool {
        Arc::ptr_eq(&self.journal, &other.journal) && self.sessions.ptr_eq(&other.sessions)
    }

    /// Distinct buckets touched since a reader's last snapshot. None means
    /// the reader must start over from this whole snapshot.
    pub fn changes_since(&self, before: &Contents) -> Option<Vec<(Session, Slot)>> {
        self.recent.since(&before.recent)
    }

    /// Of the booked models no maker lists, when the newest one was first used.
    pub fn newest_unlisted(&self) -> Option<f64> {
        self.price_index.newest_unlisted()
    }
}

/// When the makers' price list was last looked at, and its validator.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looked {
    pub etag: Option<String>,
    pub at: Option<f64>,
}

/// Why the store cannot be used. The world's words are data, for the log:
/// nothing decides by them.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub code: TroubleCode,
    pub why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TroubleCode {
    /// A newer build made it.
    Newer,
    /// It is gone, and copies of it are there: an empty one is not made in
    /// its place.
    Gone,
    /// There is no room to write.
    Full,
    /// Another program holds it, or kept writing between our writes.
    Busy,
    /// It could not be opened, read or written.
    Refused,
}

/// Why there is no good copy of the store as it was, so that it is left
/// unchanged.
#[derive(Clone, Debug, PartialEq)]
pub enum NoBackup {
    Space { needed: u64, free: u64 },
    /// The copy was made and is not the same.
    Unsound,
    Refused { why: String },
}

/// A caller waiting for an answer, by a number of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ask(pub u64);

/// One change of the store, whole or not at all.
#[derive(Clone, Debug, PartialEq)]
pub enum Write {
    /// When sessions were first seen.
    Seen(Map<Session, f64>),
    Book(Box<Booking>),
    /// A batch that cannot be booked, as it came.
    SetBatchAside(Arc<Batch>),
    /// The buckets that cannot be read, as they stand.
    SetBucketsAside(Set<(Session, Slot)>),
    Prices { rows: Vec<PriceRow>, looked: Looked },
    /// Old usage gets its teams: each bucket's place alone changes, and only
    /// one that names no team.
    Teams(Arc<Filling>),
    /// What the user decided of double counts, and what that changes.
    Correct(Arc<Correcting>),
    /// The calls and totals from before this instant go.
    Forget { before: f64 },
    /// The ends of files that are owed now, and none for one that is not any
    /// more.
    Ends(BTreeMap<Session, Option<Arc<UnreadEnd>>>),
}

/// A batch, decided: the changes, and each bucket they touch as it is then.
#[derive(Clone, Debug, PartialEq)]
pub struct Booking {
    pub session: Session,
    pub captured_at: f64,
    pub changes: Changes,
    pub buckets: BTreeMap<Slot, Bucket>,
}

/// What is done beside the batches, in the order it goes ahead of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Chore {
    SetBucketsAside,
    Seen,
    Ends,
    Prices,
    Teams,
    Forget,
}

const CHORES: [Chore; 6] = [Chore::SetBucketsAside, Chore::Seen, Chore::Ends, Chore::Prices, Chore::Teams, Chore::Forget];

#[derive(Clone, Debug, PartialEq)]
enum Store {
    /// It is brought to what this build needs, a copy of it first.
    Preparing { ticket: u64 },
    Loading { ticket: u64 },
    /// It is tried again when the ticket is due.
    Unusable { ticket: u64 },
    Ready { mark: Mark },
}

/// What comes next for something that may fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// More calls of its pane may join it until the ticket is due.
    Gathering(u64),
    /// It is tried, having failed so often in a row.
    Try(u32),
    /// It used up its tries. When the ticket is due it has one more.
    Rest(u64),
    OnceMore,
    /// A batch whose later write failed too, as far as was heard: were it
    /// booked after all, the facts say so now. If not, it is set aside.
    LastLook,
    /// It is set aside.
    Aside,
}

impl Turn {
    fn after_failure(self, wrote: bool, may_go_aside: bool, ticket: u64) -> Turn {
        match self {
            Turn::Try(failures) if failures + 1 < TRIES => Turn::Try(failures + 1),
            Turn::OnceMore if may_go_aside && wrote => Turn::LastLook,
            Turn::OnceMore | Turn::LastLook if may_go_aside => Turn::Aside,
            Turn::Gathering(_) | Turn::Try(_) | Turn::Rest(_) | Turn::OnceMore | Turn::LastLook | Turn::Aside => Turn::Rest(ticket),
        }
    }
}

#[derive(Clone, Debug)]
struct Waiting {
    number: u64,
    batch: Arc<Batch>,
    turn: Turn,
    /// It adds to a bucket that can be neither read nor set aside.
    stuck: bool,
    /// It waits, or waited, for longer than a booking takes.
    late: bool,
    /// The number of the end it was read from.
    end: Option<u64>,
}

impl Waiting {
    fn failed(&self) -> bool {
        self.stuck || matches!(self.turn, Turn::Rest(_) | Turn::OnceMore | Turn::LastLook | Turn::Aside)
    }
}

#[derive(Clone, Debug)]
struct Flight {
    ticket: u64,
    step: Step,
}

#[derive(Clone, Debug)]
enum Step {
    Facts { number: u64, session: Session, needs: Arc<Needs> },
    /// A batch's write, or a chore's.
    Write { of: Origin, write: Arc<Write> },
    /// A copy of the store is seen to, before it is changed.
    Copy(CopyFor),
    /// The calls of these sessions, each one's from after an instant.
    Calls { of: Arc<BTreeMap<Session, f64>>, what_for: CallsFor },
}

/// What a copy of the store is made before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyFor {
    /// Old usage gets its teams: any copy from before a change of ours will do.
    Teams,
    /// Double counts are taken away: it holds all that is booked by now.
    Repair,
}

#[derive(Clone, Copy, Debug)]
enum Origin {
    Batch(u64),
    Chore(Chore),
    /// The first job of the repairs.
    Repair,
}

#[derive(Clone, Debug)]
struct Asked {
    ask: Ask,
    session: Session,
    now: f64,
}

#[derive(Clone, Debug)]
pub struct State {
    store: Store,
    prepared: bool,
    /// As last loaded, and changed by every write that landed since.
    contents: Option<Contents>,
    /// Every session seen since the start, as the store dates it, or the
    /// earliest sight of one it does not hold. Never emptied: another store
    /// may come to lie in this one's place.
    sights: Map<Session, f64>,
    unkept: Map<Session, f64>,
    queue: VecDeque<Waiting>,
    flight: Option<Flight>,
    asked: Vec<Asked>,
    prices: Option<(Vec<PriceRow>, Looked)>,
    /// What the deck knows of teams, until it is taken over or cannot be in
    /// this run.
    known: Option<Arc<KnownTeams>>,
    /// What the store as loaded gets from it.
    filling: Option<Arc<Filling>>,
    /// There is a good copy of the store to go back to.
    copied: bool,
    /// Of the chores that failed.
    turns: BTreeMap<Chore, Turn>,
    /// Kept through the next tries, until one shows that it is over.
    trouble: Option<Trouble>,
    troubles: u32,
    /// How often in a row a write was refused.
    refusals: u32,
    readings: Readings,
    ends: Ends,
    repairs: Repairs,
    /// Not said yet.
    replies: Vec<(Ask, Answer)>,
    /// The next ticket or number; never used twice.
    next: u64,
}

impl Default for State {
    fn default() -> State {
        State {
            store: Store::Preparing { ticket: 0 },
            prepared: false,
            contents: None,
            sights: Map::default(),
            unkept: Map::default(),
            queue: VecDeque::new(),
            flight: None,
            asked: Vec::new(),
            prices: None,
            known: None,
            filling: None,
            copied: false,
            turns: BTreeMap::new(),
            trouble: None,
            troubles: 0,
            refusals: 0,
            readings: Readings::default(),
            ends: Ends::default(),
            repairs: Repairs::default(),
            replies: Vec::new(),
            next: 1,
        }
    }
}

/// What a reader of the figures is told beside them.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// Nothing was loaded yet: there are no figures, not none.
    pub loading: bool,
    pub trouble: Option<Trouble>,
    /// Batches not booked yet, the one gathering among them.
    pub waiting: usize,
    /// Those of them that wait for longer than a booking takes: the store was
    /// in trouble, or one of their session used up its tries. Each counts
    /// until it is booked or set aside, and not only until that is over.
    pub delayed: usize,
    pub held_back: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The store is as this build needs it.
    Prepared { ticket: u64 },
    Loaded { ticket: u64, mark: Mark, contents: Box<Contents> },
    /// The store could be neither prepared nor loaded.
    NotLoaded { ticket: u64, trouble: Trouble },
    RetryDue(u64),
    /// The deck accepted the session for a pane at this instant.
    Bound { session: Session, at: f64 },
    /// Calls a pane reported for a session.
    Arrived(Box<Batch>),
    /// Nothing joins the batch that waited for more any longer.
    Gathered(u64),
    Facts { ticket: u64, facts: Facts },
    Landed { ticket: u64, mark: Mark },
    /// The store was no longer at the write's mark: nothing was written.
    Refused { ticket: u64 },
    /// It ended in an error; a write may have landed all the same. No trouble
    /// when a small write beside it works: then it is the operation that
    /// cannot be done, and not the store. A full disk is always the store's.
    Failed { ticket: u64, store: Option<Trouble> },
    NoAnswer(u64),
    /// Something rested long enough.
    RestOver(u64),
    /// The makers' price list was looked at; no entries when it had not
    /// changed.
    PricesLooked { entries: Option<Vec<CatalogueEntry>>, etag: Option<String>, at: f64 },
    /// From when is a file of the session read again? The question is a sight
    /// of the session too, at `seen`, and with it a pane begins to follow the
    /// file: its `end` is owed.
    ReadAgain { ask: Ask, session: Session, seen: f64, now: f64, end: Arc<UnreadEnd> },
    /// The process of a pane is over, and whether it was `seen` to end, with
    /// nobody who goes on writing for it.
    PaneOver { pane: String, seen: bool, now: f64 },
    /// The panes that come back had their time.
    PeaceOver(u64),
    /// What the page found at the end that was asked for by this attempt.
    EndRead { attempt: u64, answer: EndAnswer, now: f64 },
    /// The deck and its session journal were read: this is what they know of
    /// teams.
    TeamsKnown(Box<KnownTeams>),
    /// There is a good copy of the store, of this name, or none can be made.
    Copied { ticket: u64, kept: Result<String, NoBackup> },
    /// The user decided something about double counts, at `now`.
    Repair { ask: Ask, job: Arc<Job>, now: f64 },
    /// A page is there that can read the files of sessions.
    PageReads { now: f64 },
    /// What the files say of the session that was asked for by this attempt;
    /// none where they cannot be read.
    FilesRead { attempt: u64, files: Vec<SessionFile>, now: f64 },
    /// The calls that were asked for.
    Calls { ticket: u64, calls: BTreeMap<Session, Vec<SessionCall>> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Bring the store to what this build needs, once a copy of it is made
    /// and checked; without one, leave it as it is and say so.
    ///
    /// This and a load are answered whatever happens, by a handler that also
    /// speaks for work that died: a large store may take long, so no deadline
    /// can tell a slow one from a lost one.
    Prepare { ticket: u64 },
    Load { ticket: u64 },
    ReadFacts { ticket: u64, session: Session, needs: Arc<Needs> },
    /// Write it if the store is still at `mark`.
    Write { ticket: u64, mark: Mark, write: Arc<Write> },
    /// See that there is such a copy of the store, or make one and check it.
    /// Answered whatever happens, as a load is.
    KeepCopy { ticket: u64, before: CopyFor },
    /// Of the copies from before a change of ours leave one. Nothing waits
    /// for it: what stays too long is found by the next start.
    LeaveOneCopy,
    /// Read each session's calls from after its instant.
    ReadCalls { ticket: u64, of: Arc<BTreeMap<Session, f64>> },
    /// Have the page read the files of the session. There is no deadline: it
    /// always answers, and one that is gone is followed by another, which says
    /// that it can read.
    ReadFiles { attempt: u64, session: Session },
    /// Have the page read the end of the session's file, whatever is in it
    /// since `from`; where no file is named, it finds it by the session. It
    /// answers as it does for the files.
    ReadEnd { attempt: u64, session: Session, file: Option<String>, from: f64 },
    /// The answer to [`Event::ReadAgain`], or to [`Event::Repair`].
    Reply { ask: Ask, reply: Answer },
}

impl State {
    /// What is booked; none before the first load.
    pub fn contents(&self) -> Option<&Contents> {
        self.contents.as_ref()
    }

    /// The revision of the store as far as it is known; none while it cannot
    /// be used.
    pub fn revision(&self) -> Option<i64> {
        match self.store {
            Store::Ready { mark } => Some(mark.revision),
            Store::Preparing { .. } | Store::Loading { .. } | Store::Unusable { .. } => None,
        }
    }

    pub fn status(&self) -> Status {
        Status {
            loading: self.contents.is_none(),
            trouble: self.trouble.clone(),
            waiting: self.queue.len(),
            delayed: self.queue.iter().filter(|waiting| waiting.late).count(),
            held_back: self.contents.as_ref().map_or(0, |contents| contents.held_back),
        }
    }

    /// All that was heard is in the store, or cannot be at the moment.
    pub fn is_settled(&self) -> bool {
        self.trouble.is_some() || (self.queue.is_empty() && self.ends_are_kept())
    }

    /// What is late now stays late until it has left the queue: once the way
    /// is free again, the batches behind the first are not booked yet.
    fn see_what_is_late(&mut self) {
        if self.trouble.is_some() {
            self.queue.iter_mut().for_each(|waiting| waiting.late = true);
            return;
        }
        let failed: BTreeSet<Session> = self.queue.iter().filter(|waiting| waiting.failed()).map(|waiting| Session::of(&waiting.batch)).collect();
        for waiting in &mut self.queue {
            waiting.late |= failed.contains(&Session::of(&waiting.batch));
        }
    }

    fn ticket(&mut self) -> u64 {
        let ticket = self.next;
        self.next += 1;
        ticket
    }

    /// The flight of `ticket`, over now; none for an answer that comes too
    /// late.
    fn ended(&mut self, ticket: u64) -> Option<Step> {
        self.flight.take_if(|flight| flight.ticket == ticket).map(|flight| flight.step)
    }

    fn load(&mut self) {
        self.flight = None;
        self.store = Store::Loading { ticket: self.ticket() };
    }

    fn unusable(&mut self, trouble: Trouble) {
        self.flight = None;
        self.troubles += 1;
        self.trouble = Some(trouble);
        self.store = Store::Unusable { ticket: self.ticket() };
    }

    fn first_seen(&self, session: &Session) -> Option<f64> {
        let kept = self.contents.as_ref().and_then(|contents| contents.sessions.get(session));
        kept.map(|spent| spent.first_seen).or_else(|| self.sights.get(session).copied())
    }

    fn see(&mut self, session: &Session, at: f64) {
        let first = self.first_seen(session).unwrap_or(at);
        let held = self.contents.as_ref().is_some_and(|contents| contents.sessions.contains_key(session));
        let at = if held { first } else { first.min(at) };
        if self.sights.get(session) != Some(&at) {
            self.sights.insert_mut(session.clone(), at);
            if !held {
                self.unkept.insert_mut(session.clone(), at);
            }
        }
    }

    fn chore(&self, chore: Chore, contents: &Contents) -> Option<Write> {
        match chore {
            Chore::SetBucketsAside => (!contents.unreadable.is_empty()).then(|| Write::SetBucketsAside(contents.unreadable.clone())),
            Chore::Seen => (!self.unkept.is_empty()).then(|| Write::Seen(self.unkept.clone())),
            Chore::Ends => self.ends_to_keep(contents),
            Chore::Prices => self.prices.clone().map(|(rows, looked)| Write::Prices { rows, looked }),
            Chore::Teams => self.filling.clone().map(Write::Teams),
            Chore::Forget => self.repairs.forget().map(|before| Write::Forget { before }),
        }
    }

    /// Work out what `contents` get from what is known of teams.
    fn fill(&mut self, contents: &Contents) {
        self.filling = None;
        if contents.teams_filled {
            return;
        }
        let Some(known) = &self.known else { return };
        let buckets = contents.sessions.iter().flat_map(|(session, spent)| spent.buckets.iter().map(move |(slot, bucket)| (session, slot, bucket)));
        self.filling = filling(known, buckets).map(Arc::new);
    }

    /// The next step due on a store that is ready.
    fn due(&self, contents: &Contents) -> Option<Step> {
        for chore in CHORES {
            if matches!(self.turns.get(&chore), Some(Turn::Rest(_))) {
                continue;
            }
            if let Some(write) = self.chore(chore, contents) {
                if matches!(&write, Write::Teams(filling) if !filling.teams.is_empty() && !self.copied) {
                    return Some(Step::Copy(CopyFor::Teams));
                }
                return Some(Step::Write { of: Origin::Chore(chore), write: Arc::new(write) });
            }
        }
        if let Some(step) = self.next_repair(contents) {
            return Some(step);
        }
        // The later batches of a session wait behind one that waits: each is
        // decided on what the ones before it left.
        let mut behind: BTreeSet<Session> = BTreeSet::new();
        for waiting in &self.queue {
            let session = Session::of(&waiting.batch);
            if self.unkept.contains_key(&session) || behind.contains(&session) {
                continue;
            }
            match waiting.turn {
                Turn::Try(_) | Turn::OnceMore | Turn::LastLook if !waiting.stuck => {
                    let Some(held) = contents.held(&session) else { continue };
                    let needs = Arc::new(Needs::of(&waiting.batch, &held));
                    return Some(Step::Facts { number: waiting.number, session, needs });
                }
                Turn::Aside => {
                    let write = Arc::new(Write::SetBatchAside(waiting.batch.clone()));
                    return Some(Step::Write { of: Origin::Batch(waiting.number), write });
                }
                Turn::Gathering(_) | Turn::Try(_) | Turn::OnceMore | Turn::LastLook | Turn::Rest(_) => {
                    behind.insert(session);
                }
            }
        }
        None
    }

    /// Start the step that is due, and answer whoever waited for a store that
    /// is loaded, or cannot be.
    fn go_on(mut self) -> Next<State, Effect> {
        let mut effects = Vec::new();
        self.see_what_is_late();
        self.turn_repairs_away();
        let waiting = &self.queue;
        self.ends.settle(|number| waiting.iter().any(|waiting| waiting.end == Some(number)));
        self.ask_the_page();
        if matches!(self.store, Store::Ready { .. }) && self.flight.is_none() {
            if let Some(step) = self.contents.as_ref().and_then(|contents| self.due(contents)) {
                self.flight = Some(Flight { ticket: self.ticket(), step });
            } else {
                self.trouble = None;
                self.troubles = 0;
                self.refusals = 0;
            }
        }
        if matches!(self.store, Store::Ready { .. } | Store::Unusable { .. }) {
            for asked in std::mem::take(&mut self.asked) {
                effects.push(Effect::Reply { ask: asked.ask, reply: Answer::ReadFrom(self.read_from(&asked.session, asked.now)) });
            }
        }
        effects.extend(std::mem::take(&mut self.replies).into_iter().map(|(ask, reply)| Effect::Reply { ask, reply }));
        effects.into_iter().fold(to(self), Next::run)
    }

    /// The page has one thing to read at a time: an end goes first, for what
    /// is proven of a session is proven by all that is booked of it.
    fn ask_the_page(&mut self) {
        if self.readings.out().is_some() {
            return;
        }
        if let Some(want) = self.next_end().or_else(|| self.next_files()) {
            let attempt = self.ticket();
            self.readings.ask(attempt, want);
        }
    }

    /// The latest instant before which every call of the session is booked or
    /// refused already.
    fn read_from(&self, session: &Session, now: f64) -> f64 {
        let horizon = now - HORIZON_MS;
        // Of a store never read, nothing is known: a sight of today can be one
        // of an old session, with calls that are not booked yet.
        let Some(contents) = &self.contents else { return horizon };
        let since = self.first_seen(session).map_or(horizon, |seen| seen.max(horizon));
        // One dated ahead of the clock says nothing of how far the file was
        // read.
        let newest = contents.sessions.get(session).and_then(|spent| spent.newest_call).filter(|newest| *newest <= now);
        let booked_to = newest.map_or(since, |newest| since.max(newest - CATCH_UP_MS));
        // Not past a batch that still waits: were the app to end now, only
        // the file would have it.
        self.queue
            .iter()
            .filter(|waiting| Session::of(&waiting.batch) == *session)
            .flat_map(|waiting| &waiting.batch.calls)
            .fold(booked_to, |from, call| from.min(call.at))
            .max(since)
    }

    /// Decide the batch `number` by `facts`, and write it unless it adds
    /// nothing.
    fn decided(&mut self, number: u64, facts: &Facts) {
        let Some(at) = self.queue.iter().position(|waiting| waiting.number == number) else { return };
        let batch = self.queue[at].batch.clone();
        let session = Session::of(&batch);
        let Some(contents) = &self.contents else { return };
        let Some(held) = contents.held(&session) else { return };
        let changes = decide(&batch, &held, facts, &contents.journal);
        let last_look = self.queue[at].turn == Turn::LastLook;
        if last_look && changes.tell_something() {
            self.queue[at].turn = Turn::Aside;
            return;
        }
        if last_look || changes == Changes::default() {
            self.queue.remove(at);
            return;
        }
        let mut buckets: BTreeMap<Slot, Bucket> = BTreeMap::new();
        for entry in &changes.entries {
            let slot = Slot::of(entry);
            if contents.unreadable.contains(&(session.clone(), slot.clone())) {
                self.queue[at].stuck = true;
                return;
            }
            let bucket = Bucket::with(buckets.get(&slot).or_else(|| held.buckets.get(&slot)), entry, &batch.place);
            buckets.insert(slot, bucket);
        }
        let booking = Booking { session, captured_at: batch.captured_at, changes, buckets };
        let step = Step::Write { of: Origin::Batch(number), write: Arc::new(Write::Book(Box::new(booking))) };
        self.flight = Some(Flight { ticket: self.ticket(), step });
    }

    /// The write landed: memory follows the store.
    fn landed(&mut self, of: Origin, write: &Write) {
        match of {
            Origin::Batch(number) => self.queue.retain(|waiting| waiting.number != number),
            Origin::Chore(chore) => {
                self.turns.remove(&chore);
            }
            Origin::Repair => {}
        }
        let Some(contents) = &mut self.contents else { return };
        match write {
            Write::Seen(seen) => {
                for (session, at) in seen {
                    if !contents.sessions.contains_key(session) {
                        contents.sessions.insert_mut(session.clone(), Arc::new(Spent::seen(*at)));
                    }
                    self.unkept.remove_mut(session);
                }
            }
            Write::Book(booking) => {
                if let Some(spent) = session_mut(&mut contents.sessions, &booking.session) {
                    let newest = booking.changes.calls.iter().filter(|call| call.ours).map(|call| call.at).reduce(f64::max);
                    spent.newest_call = [spent.newest_call, newest].into_iter().flatten().reduce(f64::max);
                    for (slot, bucket) in &booking.buckets {
                        contents.price_index.record(slot, bucket, &contents.journal);
                        contents.recent.record(&booking.session, slot);
                        spent.buckets.insert_mut(slot.clone(), bucket.clone());
                    }
                    for change in &booking.changes.accounts {
                        spent.account(&mut contents.starts, change.key, Some(change.account.clone()));
                    }
                    for change in &booking.changes.runs {
                        spent.runs.keep(change.process);
                    }
                }
                self.repairs.it_is(booking.captured_at);
            }
            Write::SetBatchAside(_) => contents.held_back += 1,
            Write::SetBucketsAside(slots) => {
                for at in slots {
                    contents.unreadable.remove_mut(at);
                }
                contents.held_back += slots.size() as u64;
                for waiting in &mut self.queue {
                    waiting.stuck = false;
                }
            }
            Write::Prices { rows, looked } => {
                contents.journal = Arc::new(contents.journal.with(rows));
                if !rows.is_empty() {
                    contents.price_index.reprice(&contents.journal);
                }
                contents.catalogue = looked.clone();
                self.prices = None;
            }
            Write::Teams(filling) => {
                for ((session, slot), team) in &filling.teams {
                    let Some(spent) = session_mut(&mut contents.sessions, session) else { continue };
                    if let Some(bucket) = spent.buckets.get_mut(slot) {
                        contents.recent.record(session, slot);
                        bucket.place.team.get_or_insert_with(|| team.clone());
                    }
                }
                contents.teams_filled |= filling.done;
                self.known = None;
                self.filling = None;
            }
            Write::Correct(correcting) => {
                contents.correct(correcting);
                self.repair_landed();
            }
            Write::Forget { before } => {
                contents.forget(*before);
                self.repairs.forgot(*before);
            }
            Write::Ends(changed) => {
                for (session, end) in changed {
                    match end {
                        Some(end) => contents.ends.insert_mut(session.clone(), Arc::clone(end)),
                        None => {
                            contents.ends.remove_mut(session);
                        }
                    };
                }
            }
        }
    }

    /// Calls of a pane join its batch that is still gathering, or begin one.
    fn gather(&mut self, batch: Batch) {
        let session = Session::of(&batch);
        self.see(&session, batch.captured_at);
        let of_the_pane = |held: &Batch| Session::of(held) == session && held.place.pane_id == batch.place.pane_id;
        let gathering = self.queue.iter_mut().find(|waiting| matches!(waiting.turn, Turn::Gathering(_)) && of_the_pane(&waiting.batch));
        if let Some(waiting) = gathering {
            Arc::make_mut(&mut waiting.batch).calls.extend(batch.calls);
            return;
        }
        let (number, ticket) = (self.ticket(), self.ticket());
        self.queue.push_back(Waiting { number, batch: Arc::new(batch), turn: Turn::Gathering(ticket), stuck: false, late: false, end: None });
    }

    /// The step was tried and did not succeed, as far as is known: it counts
    /// against it, and the store is loaded again.
    fn failed(&mut self, step: Step) {
        let ticket = self.ticket();
        self.load();
        let wrote = matches!(step, Step::Write { .. });
        let number = match step {
            Step::Write { of: Origin::Chore(chore), .. } => {
                let turn = self.turns.entry(chore).or_insert(Turn::Try(0));
                *turn = turn.after_failure(wrote, false, ticket);
                return;
            }
            Step::Write { of: Origin::Batch(number), .. } | Step::Facts { number, .. } => number,
            Step::Write { of: Origin::Repair, .. } | Step::Calls { what_for: CallsFor::Job, .. } => return self.repair_failed(TroubleCode::Refused),
            Step::Calls { what_for: CallsFor::Naming { .. } | CallsFor::Look, .. } => {
                self.repairs.turn = self.repairs.turn.after_failure(wrote, false, ticket);
                return;
            }
            // It says itself how it ended.
            Step::Copy(_) => return,
        };
        for waiting in self.queue.iter_mut().filter(|waiting| waiting.number == number) {
            waiting.turn = waiting.turn.after_failure(wrote, true, ticket);
        }
    }
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    match event {
        Event::Prepared { ticket } if state.store == (Store::Preparing { ticket }) => {
            next.prepared = true;
            next.load();
        }
        Event::Loaded { ticket, mark, contents } if state.store == (Store::Loading { ticket }) => {
            next.store = Store::Ready { mark };
            next.unkept = Map::default();
            for (session, at) in &state.sights {
                match contents.sessions.get(session) {
                    Some(spent) => next.sights.insert_mut(session.clone(), spent.first_seen),
                    None => next.unkept.insert_mut(session.clone(), *at),
                }
            }
            for waiting in &mut next.queue {
                waiting.stuck = false;
            }
            next.fill(&contents);
            next.ends_loaded(&contents.ends);
            // A write that landed unheard is owed no more.
            let owed: Vec<Chore> = CHORES.into_iter().filter(|chore| next.chore(*chore, &contents).is_some()).collect();
            next.turns.retain(|chore, _| owed.contains(chore));
            next.contents = Some(contents.checked());
            next.repairs_loaded(state.contents.as_ref());
            if state.contents.is_none() {
                return next.go_on().run(Effect::LeaveOneCopy);
            }
        }
        Event::NotLoaded { ticket, trouble } if matches!(state.store, Store::Preparing { ticket: at } | Store::Loading { ticket: at } if at == ticket) => {
            next.unusable(trouble);
        }
        Event::RetryDue(ticket) if matches!(state.store, Store::Unusable { ticket: at } if at == ticket) => match next.prepared {
            true => next.load(),
            false => next.store = Store::Preparing { ticket: next.ticket() },
        },
        Event::Bound { session, at } => next.see(&session, at),
        Event::Arrived(batch) => {
            next.readings.now = batch.captured_at;
            next.gather(*batch);
        }
        Event::Gathered(ticket) => {
            for waiting in next.queue.iter_mut().filter(|waiting| waiting.turn == Turn::Gathering(ticket)) {
                waiting.turn = Turn::Try(0);
            }
        }
        Event::Facts { ticket, facts } => {
            if let Some(Step::Facts { number, .. }) = next.ended(ticket) {
                next.decided(number, &facts);
            }
        }
        Event::Landed { ticket, mark } => {
            if let Some(Step::Write { of, write }) = next.ended(ticket) {
                next.store = Store::Ready { mark };
                next.trouble = None;
                next.troubles = 0;
                next.refusals = 0;
                next.landed(of, &write);
            }
        }
        Event::Refused { ticket } => {
            if let Some(step) = next.ended(ticket) {
                if matches!(step, Step::Write { of: Origin::Repair, .. }) {
                    next.repair_failed(TroubleCode::Busy);
                }
                next.refusals += 1;
                match next.refusals < TRIES {
                    true => next.load(),
                    false => next.unusable(Trouble { code: TroubleCode::Busy, why: String::new() }),
                }
            }
        }
        Event::NoAnswer(ticket) => {
            if let Some(step) = next.ended(ticket) {
                next.unheard_of(&step);
                next.failed(step);
            }
        }
        Event::RestOver(ticket) => {
            let turns = next.queue.iter_mut().map(|waiting| &mut waiting.turn).chain(next.turns.values_mut()).chain([&mut next.repairs.turn]);
            for turn in turns.filter(|turn| **turn == Turn::Rest(ticket)) {
                *turn = Turn::OnceMore;
            }
        }
        Event::Failed { ticket, store } => {
            if let Some(step) = next.ended(ticket) {
                next.unheard_of(&step);
                match store {
                    Some(trouble) => next.unusable(trouble),
                    None => next.failed(step),
                }
            }
        }
        Event::PricesLooked { entries, etag, at } => {
            // Before the first load there is nothing to compare them with:
            // whoever looks at them looks again.
            if let Some(contents) = &next.contents {
                let rows = entries.map(|entries| catalogue::changes(&contents.journal, &entries, at)).unwrap_or_default();
                let etag = etag.or_else(|| contents.catalogue.etag.clone());
                next.prices = Some((rows, Looked { etag, at: Some(at) }));
            }
        }
        Event::ReadAgain { ask, session, seen, now, end } => {
            next.see(&session, seen);
            next.readings.now = now;
            let number = next.ticket();
            next.ends.follow(session.clone(), end, number);
            next.asked.push(Asked { ask, session, now });
        }
        Event::TeamsKnown(known) => {
            next.known = Some(Arc::from(known));
            if let Some(contents) = &state.contents {
                next.fill(contents);
            }
        }
        Event::Copied { ticket, kept } => {
            if let Some(Step::Copy(before)) = next.ended(ticket) {
                match (before, kept) {
                    (CopyFor::Teams, Ok(_)) => next.copied = true,
                    // The next start tries again.
                    (CopyFor::Teams, Err(_)) => (next.known, next.filling) = (None, None),
                    (CopyFor::Repair, kept) => next.copied_for_a_repair(kept),
                }
            }
        }
        Event::Repair { ask, job, now } => next.ask_repair(ask, job, now),
        Event::Calls { ticket, calls } => {
            if let Some(Step::Calls { what_for, .. }) = next.ended(ticket) {
                next.heard_calls(what_for, &calls);
            }
        }
        Event::PaneOver { pane, seen, now } => {
            next.readings.now = now;
            next.ends.pane_over(&pane, seen);
        }
        Event::PeaceOver(ticket) => next.ends.peace_over(ticket),
        Event::EndRead { attempt, answer, now } => {
            next.readings.now = now;
            next.end_read(attempt, answer, now);
        }
        Event::PageReads { now } => {
            let (attempt, wait) = (next.ticket(), next.ticket());
            next.readings.now = now;
            next.readings.page_reads(now, attempt);
            next.ends.peace_begins(wait);
        }
        Event::FilesRead { attempt, files, now } => next.files_read(attempt, files, now),
        // Answers and timers of a ticket that is over.
        Event::Prepared { .. } | Event::Loaded { .. } | Event::NotLoaded { .. } | Event::RetryDue(_) => {}
    }
    next.go_on()
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    let turns = state.queue.iter().map(|waiting| &waiting.turn).chain(state.turns.values()).chain([&state.repairs.turn]);
    let read = state.readings.out().map(|(attempt, want)| match want {
        Want::Files(session) => Effect::ReadFiles { attempt: *attempt, session: session.clone() },
        Want::End(unread) => Effect::ReadEnd { attempt: *attempt, session: unread.session.clone(), file: unread.end.file.clone(), from: unread.from },
    });
    let owed = read.into_iter().fold(at_the_store(state), Owed::run);
    let owed = state.ends.waits().into_iter().fold(owed, |owed, ticket| owed.after(PEACE, Event::PeaceOver(ticket)));
    // Whatever else goes on, or a reload would begin the wait, or the reading,
    // anew.
    turns.fold(owed, |owed, turn| match turn {
        Turn::Gathering(ticket) => owed.after(GATHERING, Event::Gathered(*ticket)),
        Turn::Rest(ticket) => owed.after(REST, Event::RestOver(*ticket)),
        Turn::Try(_) | Turn::OnceMore | Turn::LastLook | Turn::Aside => owed,
    })
}

fn at_the_store(state: &State) -> Owed<Effect, Event> {
    match &state.store {
        Store::Preparing { ticket } => Owed::nothing().run(Effect::Prepare { ticket: *ticket }),
        Store::Loading { ticket } => Owed::nothing().run(Effect::Load { ticket: *ticket }),
        Store::Unusable { ticket } => Owed::nothing().after(pause(state.troubles), Event::RetryDue(*ticket)),
        Store::Ready { mark } => {
            let Some(Flight { ticket, step }) = &state.flight else { return Owed::nothing() };
            let effect = match step {
                Step::Copy(before) => return Owed::nothing().run(Effect::KeepCopy { ticket: *ticket, before: *before }),
                Step::Calls { of, .. } => Effect::ReadCalls { ticket: *ticket, of: of.clone() },
                Step::Facts { session, needs, .. } => Effect::ReadFacts { ticket: *ticket, session: session.clone(), needs: needs.clone() },
                Step::Write { write, .. } => Effect::Write { ticket: *ticket, mark: *mark, write: write.clone() },
            };
            Owed::nothing().run(effect).after(DEADLINE, Event::NoAnswer(*ticket))
        }
    }
}

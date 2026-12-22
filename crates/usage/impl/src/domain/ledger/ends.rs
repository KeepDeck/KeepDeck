//! The ends of the sessions' files. An agent writes its last amount as it
//! goes, when nobody follows its file any more.
//!
//! - THE END OF A FILE IS OWED from the moment it is followed until it was
//!   read whole after its process ended. In doubt it stays owed: what is read
//!   twice is booked once.
//! - IT FALLS DUE once every pane that followed it is over, each end seen. A
//!   conversation the pane has left is still its process', so it falls due
//!   with it. An end that was not seen may still be to come, and so may that of
//!   a pane whose shared server goes on: such a file is not read in this run.
//! - WHAT THE STORE HOLDS AT THE START is due as well, a minute after a page
//!   can read: the panes that come back follow theirs again until then. What
//!   falls due in the run goes ahead of it.
//! - FIRST BOOKED, THEN GONE. The calls of an end are a batch of their own,
//!   and once that has left the queue, whichever way, the end is owed no
//!   more, unless it was followed anew since. An end that could not be read
//!   whole is asked for again at the next start.
//! - MEMORY IS THE TRUTH and the store its copy: one chore writes what
//!   differs. Only the first load of a run adds what memory lacks.

use super::readings::Want;
use super::*;
use crate::domain::model::UsageCall;

/// How long the ends from before the start wait for the panes that come back.
pub(super) const PEACE: Duration = Duration::from_secs(60);

/// The end of a session's file nobody has read.
#[derive(Clone, Debug, PartialEq)]
pub struct UnreadEnd {
    /// Of the pane that followed it last.
    pub place: Place,
    /// As its pane's tail had it; none where nobody knows it any more.
    pub file: Option<String>,
}

/// What the page says of the end it was asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum EndAnswer {
    /// What was found, and whether that is all of it.
    Read { calls: Vec<UsageCall>, whole: bool },
    /// The session has no file any more, or none that could be found by it.
    NoFile,
}

/// An end as the page is asked for it.
#[derive(Clone, Debug)]
pub(super) struct Unread {
    pub(super) session: Session,
    pub(super) end: Arc<UnreadEnd>,
    /// Worked out once: a page asked again is asked for the same.
    pub(super) from: f64,
    number: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read {
    NotYet,
    /// All of it; what it held is booked, or about to be.
    Whole,
    /// Not all of it.
    InVain,
}

#[derive(Clone, Debug)]
struct Owed {
    end: Arc<UnreadEnd>,
    /// A new one each time it is followed.
    number: u64,
    /// Those that followed it and are not over.
    panes: BTreeSet<String>,
    /// One of them was over, and its process' end not seen.
    in_doubt: bool,
    /// The store held it at the start, and nobody has followed it since.
    is_old: bool,
    read: Read,
}

impl Owed {
    /// It is, or will be, read in this run without anything else happening.
    fn is_left(&self) -> bool {
        self.panes.is_empty() && !self.in_doubt && self.read != Read::InVain
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Peace {
    /// No page could read yet.
    Ahead,
    Lasts(u64),
    Over,
}

#[derive(Clone, Debug)]
pub(super) struct Ends {
    owed: BTreeMap<Session, Owed>,
    /// Those of the store were added.
    loaded: bool,
    peace: Peace,
}

impl Default for Ends {
    fn default() -> Ends {
        Ends { owed: BTreeMap::new(), loaded: false, peace: Peace::Ahead }
    }
}

impl Ends {
    /// The ticket of the wait before the old ones are read.
    pub(super) fn waits(&self) -> Option<u64> {
        match self.peace {
            Peace::Lasts(ticket) => Some(ticket),
            Peace::Ahead | Peace::Over => None,
        }
    }

    pub(super) fn peace_begins(&mut self, ticket: u64) {
        if self.peace == Peace::Ahead {
            self.peace = Peace::Lasts(ticket);
        }
    }

    pub(super) fn peace_over(&mut self, ticket: u64) {
        if self.peace == Peace::Lasts(ticket) {
            self.peace = Peace::Over;
        }
    }

    pub(super) fn follow(&mut self, session: Session, end: Arc<UnreadEnd>, number: u64) {
        let pane = end.place.pane_id.clone();
        let new = Owed { end: Arc::clone(&end), number, panes: BTreeSet::new(), in_doubt: false, is_old: false, read: Read::NotYet };
        let owed = self.owed.entry(session).or_insert(new);
        owed.panes.insert(pane);
        (owed.end, owed.number, owed.is_old, owed.read) = (end, number, false, Read::NotYet);
    }

    pub(super) fn pane_over(&mut self, pane: &str, seen: bool) {
        for owed in self.owed.values_mut() {
            if owed.panes.remove(pane) {
                owed.in_doubt |= !seen;
            }
        }
    }

    /// Whether one is still to be read in this run, as far as is known.
    pub(super) fn any_left(&self) -> bool {
        self.owed.values().any(Owed::is_left)
    }

    /// What was read whole and waits for no booking any more is owed no more.
    pub(super) fn settle(&mut self, waiting: impl Fn(u64) -> bool) {
        self.owed.retain(|_, owed| owed.read != Read::Whole || waiting(owed.number));
    }

    /// What the store holds otherwise than memory, as it is to be there; none
    /// for one that goes.
    pub(super) fn unlike(&self, held: &BTreeMap<Session, Arc<UnreadEnd>>) -> BTreeMap<Session, Option<Arc<UnreadEnd>>> {
        if !self.loaded {
            return BTreeMap::new();
        }
        let is_held = |session: &Session, end: &Arc<UnreadEnd>| held.get(session).is_some_and(|held| Arc::ptr_eq(held, end) || held == end);
        let new = self.owed.iter().filter(|(session, owed)| !is_held(session, &owed.end)).map(|(session, owed)| (session.clone(), Some(Arc::clone(&owed.end))));
        let gone = held.keys().filter(|session| !self.owed.contains_key(session)).map(|session| (session.clone(), None));
        new.chain(gone).collect()
    }
}

impl State {
    /// The store was loaded: the first time, memory gets what it lacks.
    pub(super) fn ends_loaded(&mut self, held: &BTreeMap<Session, Arc<UnreadEnd>>) {
        if std::mem::replace(&mut self.ends.loaded, true) {
            return;
        }
        for (session, end) in held {
            if !self.ends.owed.contains_key(session) {
                let number = self.ticket();
                let old = Owed { end: Arc::clone(end), number, panes: BTreeSet::new(), in_doubt: false, is_old: true, read: Read::NotYet };
                self.ends.owed.insert(session.clone(), old);
            }
        }
    }

    /// What the store is to hold of them; nothing in one that lacks their
    /// table, and none of a session it does not hold yet.
    pub(super) fn ends_to_keep(&self, contents: &Contents) -> Option<Write> {
        if self.limited.is_some() {
            return None;
        }
        let mut unlike = self.ends.unlike(&contents.ends);
        unlike.retain(|session, end| end.is_none() || contents.sessions.contains_key(session));
        (!unlike.is_empty()).then_some(Write::Ends(unlike))
    }

    /// Whether the store holds them as memory does, or will not in this run.
    pub(super) fn ends_are_kept(&self) -> bool {
        self.limited.is_some()
            || match &self.contents {
                Some(contents) => self.ends.unlike(&contents.ends).is_empty(),
                None => self.ends.owed.is_empty(),
            }
    }

    /// The end to read next: of those from before the start the one unused
    /// for longest, for its file is the first to be deleted.
    pub(super) fn next_end(&self) -> Option<Want> {
        let contents = self.contents.as_ref().filter(|_| self.readings.reader.is_some())?;
        let to_read = |is_old: bool| self.ends.owed.iter().filter(move |(_, owed)| owed.is_left() && owed.read == Read::NotYet && owed.is_old == is_old);
        let used = |session: &Session| {
            let spent = contents.sessions.get(session);
            spent.map_or(f64::NEG_INFINITY, |spent| spent.buckets.values().map(|bucket| bucket.last_at).fold(spent.first_seen, f64::max))
        };
        let of_the_run = to_read(false).min_by_key(|(_, owed)| owed.number);
        let old = || to_read(true).filter(|_| self.ends.peace == Peace::Over).min_by(|(a, _), (b, _)| used(a).total_cmp(&used(b)));
        let (session, owed) = of_the_run.or_else(old)?;
        let from = self.read_from(session, self.readings.now);
        Some(Want::End(Unread { session: session.clone(), end: Arc::clone(&owed.end), from, number: owed.number }))
    }

    pub(super) fn end_read(&mut self, attempt: u64, answer: EndAnswer, now: f64) {
        let Some(Unread { session, end, number, .. }) = self.readings.end_read(attempt) else { return };
        let (calls, read) = match answer {
            EndAnswer::Read { calls, whole: true } => (calls, Read::Whole),
            EndAnswer::Read { calls, whole: false } => (calls, Read::InVain),
            EndAnswer::NoFile => (Vec::new(), Read::Whole),
        };
        if let Some(owed) = self.ends.owed.get_mut(&session).filter(|owed| owed.number == number) {
            owed.read = read;
        }
        if calls.is_empty() {
            return;
        }
        self.see(&session, now);
        let batch = Arc::new(Batch { agent: session.agent, session: session.id, place: end.place.clone(), captured_at: now, calls });
        let waiting = Waiting { number: self.ticket(), batch, turn: Turn::Try(0), stuck: false, late: false, end: Some(number) };
        self.queue.push_back(waiting);
    }
}

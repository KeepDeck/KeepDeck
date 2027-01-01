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

use std::cmp::Ordering;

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
    panes: Set<String>,
    /// One of them was over, and its process' end not seen.
    in_doubt: bool,
    /// The store held it at the start, and nobody has followed it since.
    last_used: Option<LastUsed>,
    read: Read,
}

/// The oldest file is the first at risk of deletion. Ties are settled by
/// the session, as in the store's ordered map.
#[derive(Clone, Copy, Debug)]
struct LastUsed {
    at: f64,
}

impl Ord for LastUsed {
    fn cmp(&self, other: &Self) -> Ordering {
        self.at.total_cmp(&other.at)
    }
}

impl PartialOrd for LastUsed {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for LastUsed {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for LastUsed {}

/// Reads from this run come first. A whole end still being booked holds up
/// the naming of repairs, but never a read.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Due {
    Current(u64),
    Old(LastUsed),
    Booking,
}

impl Owed {
    fn due(&self) -> Option<Due> {
        if !self.panes.is_empty() || self.in_doubt {
            return None;
        }
        match self.read {
            Read::InVain => None,
            Read::Whole => Some(Due::Booking),
            Read::NotYet => Some(self.last_used.map_or(Due::Current(self.number), Due::Old)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Peace {
    /// No page could read yet.
    #[default]
    Ahead,
    Lasts(u64),
    Over,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Ends {
    owed: Map<Session, Owed>,
    following: Map<String, Set<Session>>,
    due: Set<(Due, Session)>,
    /// Differences from the store, split by whether they can be written yet.
    changed: Map<Session, Option<Arc<UnreadEnd>>>,
    unseen: Set<Session>,
    peace: Peace,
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

    /// Keep the order of reads up to date at the point an end changes.
    fn replace(&mut self, session: &Session, new: Option<Owed>) {
        if let Some(due) = self.owed.get(session).and_then(Owed::due) {
            self.due.remove_mut(&(due, session.clone()));
        }
        if let Some(owed) = new {
            if let Some(due) = owed.due() {
                self.due.insert_mut((due, session.clone()));
            }
            self.owed.insert_mut(session.clone(), owed);
        } else {
            self.owed.remove_mut(session);
        }
    }

    /// The end itself, independent of when it is due. An older write can
    /// land after a new follow, so compare again when the write lands.
    pub(super) fn compare(&mut self, session: &Session, contents: &Contents) {
        let held = contents.ends.get(session);
        let wanted = self.owed.get(session).map(|owed| &owed.end);
        self.changed.remove_mut(session);
        self.unseen.remove_mut(session);
        if held != wanted {
            if wanted.is_some() && !contents.sessions.contains_key(session) {
                self.unseen.insert_mut(session.clone());
            } else {
                self.changed.insert_mut(session.clone(), wanted.cloned());
            }
        }
    }

    pub(super) fn follow(&mut self, session: &Session, end: Arc<UnreadEnd>, number: u64, contents: Option<&Contents>) {
        let pane = &end.place.pane_id;
        let mut sessions = self.following.get(pane).cloned().unwrap_or_default();
        sessions.insert_mut(session.clone());
        self.following.insert_mut(pane.clone(), sessions);
        let before = self.owed.get(session);
        let mut panes = before.map(|owed| owed.panes.clone()).unwrap_or_default();
        panes.insert_mut(pane.clone());
        let in_doubt = before.is_some_and(|owed| owed.in_doubt);
        self.replace(session, Some(Owed { end, number, panes, in_doubt, last_used: None, read: Read::NotYet }));
        if let Some(contents) = contents {
            self.compare(session, contents);
        }
    }

    pub(super) fn pane_over(&mut self, pane: &str, seen: bool) {
        let Some(sessions) = self.following.get(pane).cloned() else { return };
        self.following.remove_mut(pane);
        for session in &sessions {
            let mut owed = self.owed[session].clone();
            owed.panes.remove_mut(pane);
            owed.in_doubt |= !seen;
            self.replace(session, Some(owed));
        }
    }

    /// The last usage in the store can only advance between loads.
    pub(super) fn used(&mut self, session: &Session, at: f64) {
        let Some(owed) = self.owed.get(session) else { return };
        let Some(last) = owed.last_used else { return };
        let now = LastUsed { at: last.at.max(at) };
        if now != last {
            self.replace(session, Some(Owed { last_used: Some(now), ..owed.clone() }));
        }
    }

    pub(super) fn any_left(&self) -> bool {
        !self.due.is_empty()
    }

    pub(super) fn to_keep(&self) -> Option<Write> {
        (!self.changed.is_empty()).then(|| Write::Ends(self.changed.clone()))
    }
}

impl State {
    /// The first load adds missing ends. Every load can change both the
    /// order of the old ones and what is left to write.
    pub(super) fn ends_loaded(&mut self, contents: &Contents) {
        let last_used = |session: &Session| {
            let at = contents.sessions.get(session).map_or(f64::NEG_INFINITY, |spent| {
                spent.buckets.values().map(|bucket| bucket.last_at).fold(spent.first_seen, f64::max)
            });
            Some(LastUsed { at })
        };
        self.ends.changed = Map::default();
        self.ends.unseen = Set::default();
        for (session, owed) in &self.ends.owed.clone() {
            if owed.last_used.is_some() {
                self.ends.replace(session, Some(Owed { last_used: last_used(session), ..owed.clone() }));
            }
            self.ends.compare(session, contents);
        }
        if self.contents.is_none() {
            for (session, end) in &contents.ends {
                if !self.ends.owed.contains_key(session) {
                    let old = Owed {
                        end: Arc::clone(end),
                        number: self.ticket(),
                        panes: Set::default(),
                        in_doubt: false,
                        last_used: last_used(session),
                        read: Read::NotYet,
                    };
                    self.ends.replace(session, Some(old));
                }
            }
            return;
        }
        for session in contents.ends.keys().filter(|session| !self.ends.owed.contains_key(*session)) {
            self.ends.changed.insert_mut(session.clone(), None);
        }
    }

    pub(super) fn ends_are_kept(&self) -> bool {
        match &self.contents {
            Some(_) => self.ends.changed.is_empty() && self.ends.unseen.is_empty(),
            None => self.ends.owed.is_empty(),
        }
    }

    pub(super) fn next_end(&self) -> Option<Want> {
        self.contents.as_ref()?;
        self.readings.reader?;
        let (due, session) = self.ends.due.first()?;
        match due {
            Due::Current(_) => {}
            Due::Old(_) if self.ends.peace == Peace::Over => {}
            Due::Old(_) | Due::Booking => return None,
        }
        let owed = &self.ends.owed[session];
        let from = self.read_from(session, self.readings.now);
        Some(Want::End(Unread { session: session.clone(), end: Arc::clone(&owed.end), from, number: owed.number }))
    }

    /// An end read whole waits for its own batch to leave the queue. A
    /// later follow of the same session always has a different number.
    pub(super) fn finish_batch(&mut self, number: u64) {
        if let Some((session, end)) = self.queue.remove(number) {
            self.finish_end(&session, end);
        }
    }

    fn finish_end(&mut self, session: &Session, number: u64) {
        if self.ends.owed.get(session).is_some_and(|owed| owed.number == number && owed.read == Read::Whole) {
            self.ends.replace(session, None);
            if let Some(contents) = &self.contents {
                self.ends.compare(session, contents);
            }
        }
    }

    pub(super) fn end_read(&mut self, attempt: u64, answer: EndAnswer, now: f64) {
        let Some(Unread { session, end, number, .. }) = self.readings.end_read(attempt) else { return };
        let (calls, read) = match answer {
            EndAnswer::Read { calls, whole: true } => (calls, Read::Whole),
            EndAnswer::Read { calls, whole: false } => (calls, Read::InVain),
            EndAnswer::NoFile => (Vec::new(), Read::Whole),
        };
        if let Some(owed) = self.ends.owed.get(&session).filter(|owed| owed.number == number) {
            self.ends.replace(&session, Some(Owed { read, ..owed.clone() }));
        }
        if calls.is_empty() {
            return self.finish_end(&session, number);
        }
        self.see(&session, now);
        let known = !self.unkept.contains_key(&session);
        let batch = Batch { agent: session.agent, session: session.id, place: end.place.clone(), captured_at: now, calls };
        let next = self.ticket();
        self.queue.push(next, batch, Turn::Try(0), Some(number), known);
    }
}

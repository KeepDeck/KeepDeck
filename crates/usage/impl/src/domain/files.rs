//! What the machines of the small files have in common: what a file can turn
//! out to be, one thing at a time with it, and the pauses after which a thing
//! that failed is tried again.

use std::time::Duration;

/// A file as it was read.
#[derive(Clone, Debug, PartialEq)]
pub enum Read<T> {
    Missing,
    Held(T),
    /// It could be read, and is not of its form.
    NotUnderstood,
    /// It is there, and could not be read. It is never taken for a missing
    /// one.
    Refused,
}

/// What is known to lie in the place of a file.
#[derive(Clone, Debug, PartialEq)]
pub enum OnDisk<T> {
    Unread,
    /// Nothing, or nothing worth keeping.
    Nothing,
    /// What was not understood, and has no copy yet.
    Damaged,
    Holds(T),
}

impl<T> From<Read<T>> for OnDisk<T> {
    fn from(read: Read<T>) -> OnDisk<T> {
        match read {
            Read::Refused => OnDisk::Unread,
            Read::Missing => OnDisk::Nothing,
            Read::NotUnderstood => OnDisk::Damaged,
            Read::Held(held) => OnDisk::Holds(held),
        }
    }
}

/// Why a file is not as it should be, for the reader to know.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// It is there and cannot be read, or a copy that is needed: so nothing is
    /// written either.
    Unreadable,
    /// It is not written, for whatever reason: also where the copy that has
    /// to be there before could not be made.
    NotWritten,
    /// It is written, and the copy beside it is not.
    NoCopy,
    /// It was not understood, and lies under this name.
    Damaged { kept_as: String },
}

/// One thing at a time, and a pause after each that failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Turns<Op> {
    now: Now<Op>,
    /// In a row.
    failures: u32,
    /// The next ticket; never used twice.
    next: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum Now<Op> {
    Nothing,
    Doing { ticket: u64, op: Op },
    Resting { ticket: u64 },
}

impl<Op> Default for Turns<Op> {
    fn default() -> Turns<Op> {
        Turns { now: Now::Nothing, failures: 0, next: 0 }
    }
}

impl<Op> Turns<Op> {
    pub fn is_free(&self) -> bool {
        matches!(self.now, Now::Nothing)
    }

    pub fn start(&mut self, op: Op) {
        self.now = Now::Doing { ticket: self.ticket(), op };
    }

    pub fn doing(&self) -> Option<(u64, &Op)> {
        match &self.now {
            Now::Doing { ticket, op } => Some((*ticket, op)),
            Now::Nothing | Now::Resting { .. } => None,
        }
    }

    /// The pause that is on.
    pub fn resting(&self) -> Option<(u64, Duration)> {
        match self.now {
            Now::Resting { ticket } => Some((ticket, pause(self.failures))),
            Now::Nothing | Now::Doing { .. } => None,
        }
    }

    /// What was done under this ticket is over. None for a ticket that is not
    /// the one under way.
    pub fn over(&mut self, ticket: u64, went_well: bool) -> Option<Op> {
        if !matches!(self.now, Now::Doing { ticket: ours, .. } if ours == ticket) {
            return None;
        }
        let next = if went_well {
            self.failures = 0;
            Now::Nothing
        } else {
            self.failures += 1;
            Now::Resting { ticket: self.ticket() }
        };
        match std::mem::replace(&mut self.now, next) {
            Now::Doing { op, .. } => Some(op),
            Now::Nothing | Now::Resting { .. } => None,
        }
    }

    /// The last thing done failed, and none went well since.
    pub fn is_failing(&self) -> bool {
        self.failures > 0
    }

    pub fn rested(&mut self, ticket: u64) {
        if matches!(self.now, Now::Resting { ticket: ours } if ours == ticket) {
            self.now = Now::Nothing;
        }
    }

    fn ticket(&mut self) -> u64 {
        let ticket = self.next;
        self.next += 1;
        ticket
    }
}

/// After so many failures in a row.
pub fn pause(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 5,
        2 => 15,
        3 => 30,
        _ => 60,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_that_fails_is_tried_again_after_ever_longer_pauses_up_to_a_minute() {
        let mut turns = Turns::default();
        let mut fail = || {
            turns.start("read");
            let (ticket, _) = turns.doing().unwrap();
            assert_eq!(turns.over(ticket, false), Some("read"));
            let (rest, pause) = turns.resting().unwrap();
            assert!(!turns.is_free());
            turns.rested(rest);
            assert!(turns.is_free());
            pause.as_secs()
        };
        assert_eq!([fail(), fail(), fail(), fail(), fail()], [5, 15, 30, 60, 60]);
        turns.start("read");
        let (ticket, _) = turns.doing().unwrap();
        assert!(turns.is_failing(), "until one goes well");
        turns.over(ticket, true);
        assert!(!turns.is_failing());
        turns.start("write");
        let (ticket, _) = turns.doing().unwrap();
        turns.over(ticket, false);
        assert_eq!(turns.resting().map(|(_, pause)| pause.as_secs()), Some(5), "one that went well begins the pauses anew");
    }

    #[test]
    fn a_ticket_that_is_over_ends_nothing() {
        let mut turns = Turns::default();
        turns.start(1);
        let (first, _) = turns.doing().unwrap();
        turns.over(first, true);
        turns.start(2);
        assert_eq!(turns.over(first, true), None);
        assert_eq!(turns.doing().map(|(_, op)| *op), Some(2));
        let (second, _) = turns.doing().unwrap();
        turns.over(second, false);
        turns.rested(second);
        assert!(turns.resting().is_some(), "only its own timer ends a pause");
    }
}

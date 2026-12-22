//! The accounts as they stood last, kept in a file of their own, so that the
//! bar has something to show before the first reading of a new start.
//!
//! - Written 2 seconds after the last change, whole; one write at a time.
//! - A write that failed is tried again.
//! - Not written before it was read: it would replace what could not be read.

use std::collections::BTreeMap;
use std::time::Duration;

use keepdeck_fsm::pause::pause;

use crate::domain::account::Known;

/// Every agent's account.
pub type Accounts = BTreeMap<String, Known>;

/// Changes come in bursts, one for each agent.
const SETTLES: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq)]
enum File {
    Asked { attempt: u64, tries: u32 },
    Failed { attempt: u64, tries: u32 },
    Read,
}

#[derive(Clone, Debug, PartialEq)]
enum Write {
    /// The file has all there is.
    Idle,
    /// To be written once the time is over.
    Waits { attempt: u64, lasts: Duration, tries: u32 },
    /// To be written as soon as the file was read.
    Due { tries: u32 },
    Out { attempt: u64, tries: u32, accounts: Accounts, changed: bool },
}

/// What the file is asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum LastAsk {
    Load,
    Save(Accounts),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Last {
    file: File,
    write: Write,
    /// The first read has ended, one way or the other.
    begun: bool,
    /// The next attempt; never used twice.
    next: u64,
}

impl Default for Last {
    fn default() -> Last {
        Last { file: File::Asked { attempt: 0, tries: 0 }, write: Write::Idle, begun: false, next: 1 }
    }
}

impl Last {
    pub fn begun(&self) -> bool {
        self.begun
    }

    /// Whether the read of the attempt named is the one waited for; `read`
    /// says if it was answered.
    pub fn loaded(&mut self, attempt: u64, read: bool) -> bool {
        let File::Asked { attempt: awaited, tries } = self.file else { return false };
        if awaited != attempt {
            return false;
        }
        self.begun = true;
        self.file = match read {
            true => File::Read,
            false => File::Failed { attempt: self.attempt(), tries: tries + 1 },
        };
        true
    }

    /// The accounts changed.
    pub fn changed(&mut self) {
        match &mut self.write {
            Write::Due { .. } => {}
            Write::Out { changed, .. } => *changed = true,
            // A failure's pause goes on: changes do not hurry a file that
            // refuses.
            Write::Waits { tries, .. } if *tries > 0 => {}
            Write::Idle | Write::Waits { .. } => {
                self.write = Write::Waits { attempt: self.attempt(), lasts: SETTLES, tries: 0 };
            }
        }
    }

    pub fn saved(&mut self, attempt: u64, landed: bool) {
        let Write::Out { attempt: awaited, tries, changed, .. } = self.write else { return };
        if awaited != attempt {
            return;
        }
        self.write = match (landed, changed) {
            (true, false) => Write::Idle,
            (true, true) => Write::Waits { attempt: self.attempt(), lasts: SETTLES, tries: 0 },
            (false, _) => Write::Waits { attempt: self.attempt(), lasts: pause(tries + 1), tries: tries + 1 },
        };
    }

    pub fn time_over(&mut self, attempt: u64) {
        if let File::Failed { attempt: of, tries } = self.file {
            if of == attempt {
                self.file = File::Asked { attempt: self.attempt(), tries };
            }
        }
        if let Write::Waits { attempt: of, tries, .. } = self.write {
            if of == attempt {
                self.write = Write::Due { tries };
            }
        }
    }

    /// Send the write that is due, with the accounts as they stand now.
    pub fn go_on(&mut self, accounts: &Accounts) {
        if let (Write::Due { tries }, File::Read) = (&self.write, &self.file) {
            let tries = *tries;
            self.write = Write::Out { attempt: self.attempt(), tries, accounts: accounts.clone(), changed: false };
        }
    }

    /// What is asked of the file now, each with its attempt.
    pub fn asks(&self) -> Vec<(u64, LastAsk)> {
        let load = match self.file {
            File::Asked { attempt, .. } => Some((attempt, LastAsk::Load)),
            File::Failed { .. } | File::Read => None,
        };
        let save = match &self.write {
            Write::Out { attempt, accounts, .. } => Some((*attempt, LastAsk::Save(accounts.clone()))),
            Write::Idle | Write::Waits { .. } | Write::Due { .. } => None,
        };
        [load, save].into_iter().flatten().collect()
    }

    /// The times running, each with the attempt [`Last::time_over`] is to
    /// hear of.
    pub fn times(&self) -> Vec<(u64, Duration)> {
        let load = match self.file {
            File::Failed { attempt, tries } => Some((attempt, pause(tries))),
            File::Asked { .. } | File::Read => None,
        };
        let save = match self.write {
            Write::Waits { attempt, lasts, .. } => Some((attempt, lasts)),
            Write::Idle | Write::Due { .. } | Write::Out { .. } => None,
        };
        [load, save].into_iter().flatten().collect()
    }

    fn attempt(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::account::Account;
    use super::*;

    fn accounts(at: i64) -> Accounts {
        Accounts::from([("codex".into(), Known { account: Account::Unavailable { at }, stated_at: Some(at) })])
    }

    fn read() -> Last {
        let mut last = Last::default();
        assert!(last.loaded(0, true));
        last
    }

    /// The one time that runs, over; its length in seconds.
    fn wait(last: &mut Last, now: &Accounts) -> u64 {
        let times = last.times();
        let [(attempt, lasts)] = times[..] else { panic!("one time: {times:?}") };
        last.time_over(attempt);
        last.go_on(now);
        lasts.as_secs()
    }

    fn save(last: &Last) -> Option<(u64, Accounts)> {
        last.asks().into_iter().find_map(|(attempt, ask)| match ask {
            LastAsk::Save(accounts) => Some((attempt, accounts)),
            LastAsk::Load => None,
        })
    }

    #[test]
    fn a_burst_of_changes_is_one_write_of_the_last() {
        let mut last = read();
        last.changed();
        last.changed();
        assert_eq!(wait(&mut last, &accounts(2)), 2);
        let (attempt, saved) = save(&last).unwrap();
        assert_eq!(saved, accounts(2));
        last.saved(attempt, true);
        assert_eq!((last.asks(), last.times()), (vec![], vec![]));
    }

    #[test]
    fn a_change_during_a_write_is_written_after_it() {
        let mut last = read();
        last.changed();
        wait(&mut last, &accounts(1));
        last.changed();
        last.go_on(&accounts(2));
        let (attempt, saved) = save(&last).unwrap();
        assert_eq!(saved, accounts(1), "one write at a time");
        last.saved(attempt, true);
        assert_eq!(wait(&mut last, &accounts(2)), 2);
        assert_eq!(save(&last).unwrap().1, accounts(2));
    }

    #[test]
    fn a_failed_write_is_tried_again_and_no_change_hurries_it() {
        let mut last = read();
        last.changed();
        assert_eq!(wait(&mut last, &accounts(1)), 2);
        for pause in [5, 15, 30, 60, 60] {
            last.saved(save(&last).unwrap().0, false);
            last.changed();
            assert_eq!(wait(&mut last, &accounts(2)), pause);
        }
        assert_eq!(save(&last).unwrap().1, accounts(2));
    }

    #[test]
    fn a_file_not_read_is_not_written() {
        let mut last = Last::default();
        assert!(!last.begun());
        last.changed();
        assert!(last.loaded(0, false));
        assert!(last.begun());
        let (settles, _) = last.times()[1];
        last.time_over(settles);
        last.go_on(&accounts(1));
        assert_eq!(save(&last), None);
        assert_eq!(wait(&mut last, &accounts(1)), 5);
        let (attempt, _) = last.asks()[0];
        assert!(last.loaded(attempt, true));
        last.go_on(&accounts(1));
        assert_eq!(save(&last).unwrap().1, accounts(1));
        assert!(!last.loaded(0, true), "read already");
    }
}

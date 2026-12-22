//! Asking the page to tell the user something, until it says that it did:
//! one ask at a time, and another only for a reason, never in a loop.
//!
//! What is asked, when it may be, and what an answer means is for the machine
//! that holds it. An answer counts there however late it comes, so nobody is
//! told here whether it was for the ask that is out.

use std::time::Duration;

/// How long the page may take to say what it showed.
pub const ANSWER: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
pub struct Asks<T> {
    listening: bool,
    /// Something happened since the last ask that is worth another one.
    worth_asking: bool,
    out: Option<Out<T>>,
    /// The next attempt; never used twice.
    next: u64,
    /// The last ask, if it had no answer.
    unanswered: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
struct Out<T> {
    attempt: u64,
    what: T,
}

impl<T> Default for Asks<T> {
    fn default() -> Asks<T> {
        Asks { listening: false, worth_asking: false, out: None, next: 0, unanswered: None }
    }
}

impl<T> Asks<T> {
    /// The page can show notices now, or by other settings than before.
    pub fn listens(&mut self) {
        self.listening = true;
        self.worth_asking = true;
    }

    /// Something happened that is worth another ask, or there is nothing left
    /// to ask for.
    pub fn is_worth(&mut self, worth: bool) {
        self.worth_asking = worth;
    }

    /// A moment to ask once more for what had no answer.
    pub fn again_if_unanswered(&mut self) {
        self.worth_asking |= self.unanswered.is_some();
    }

    pub fn is_due(&self) -> bool {
        self.listening && self.worth_asking && self.out.is_none()
    }

    pub fn ask(&mut self, what: T) {
        self.out = Some(Out { attempt: self.next, what });
        self.next += 1;
        self.worth_asking = false;
        self.unanswered = None;
    }

    pub fn answered(&mut self, attempt: u64) {
        self.out.take_if(|out| out.attempt == attempt);
        self.unanswered.take_if(|unanswered| *unanswered == attempt);
    }

    /// The time for an answer to it is over.
    pub fn overdue(&mut self, attempt: u64) {
        if self.out.take_if(|out| out.attempt == attempt).is_some() {
            self.unanswered = Some(attempt);
        }
    }

    /// What is asked at the moment, and under which attempt.
    pub fn out(&self) -> Option<(u64, &T)> {
        self.out.as_ref().map(|out| (out.attempt, &out.what))
    }

    /// The attempt of the next ask.
    pub fn next(&self) -> u64 {
        self.next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(asks: &Asks<&'static str>) -> Option<(u64, &'static str)> {
        asks.out().map(|(attempt, what)| (attempt, *what))
    }

    /// The page listens, and was asked once, under attempt 0.
    fn asked() -> Asks<&'static str> {
        let mut asks = Asks::default();
        asks.listens();
        asks.ask("first");
        asks
    }

    #[test]
    fn nothing_is_due_before_the_page_listens_and_then_once_until_it_is_worth_it_again() {
        let mut asks = Asks::default();
        asks.is_worth(true);
        assert!(!asks.is_due(), "nobody listens");
        asks.listens();
        assert!(asks.is_due());
        asks.ask("first");
        asks.answered(0);
        assert!(!asks.is_due(), "it was asked");
        asks.is_worth(true);
        assert!(asks.is_due());
        asks.is_worth(false);
        assert!(!asks.is_due(), "nothing is left to ask for");
    }

    #[test]
    fn while_one_is_out_nothing_is_due() {
        let mut asks = asked();
        asks.is_worth(true);
        assert_eq!(out(&asks), Some((0, "first")));
        assert!(!asks.is_due());
        asks.answered(0);
        assert_eq!(out(&asks), None);
        assert!(asks.is_due(), "what happened meanwhile still counts");
    }

    #[test]
    fn what_had_no_answer_is_asked_again_only_for_a_reason_and_under_a_new_attempt() {
        for reason in [Asks::listens, Asks::again_if_unanswered] {
            let mut asks = asked();
            asks.again_if_unanswered();
            asks.overdue(0);
            assert_eq!(out(&asks), None);
            assert!(!asks.is_due(), "the time alone is no reason, nor one from before it was over");
            reason(&mut asks);
            assert!(asks.is_due());
            assert_eq!(asks.next(), 1);
            asks.ask("again");
            assert_eq!(out(&asks), Some((1, "again")));
            asks.answered(1);
            asks.again_if_unanswered();
            assert!(!asks.is_due(), "it had its answer");
        }
    }

    #[test]
    fn a_late_answer_ends_no_later_ask_and_takes_away_the_reason_to_ask_again() {
        let mut asks = asked();
        asks.overdue(0);
        asks.answered(0);
        asks.again_if_unanswered();
        assert!(!asks.is_due(), "the answer came after all");
        asks.listens();
        asks.ask("again");
        asks.answered(0);
        asks.overdue(0);
        assert_eq!(out(&asks), Some((1, "again")), "neither was about this one");
        asks.overdue(1);
        asks.answered(0);
        asks.again_if_unanswered();
        assert!(asks.is_due(), "the later one still had no answer");
    }
}

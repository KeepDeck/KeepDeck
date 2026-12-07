//! A timer's attempt: what the event a machine's timer fires back names, so
//! that a late one — of a state the machine has left — changes nothing.
//! Every machine of the terminal counts its own with this one type: a
//! machine's attempts live in its own state and come back to it only in its
//! own events, so one machine's never reaches another's.

/// One attempt; a machine never gives the same one twice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attempt(u64);

impl Attempt {
    /// The attempt after this one.
    pub fn next(self) -> Attempt {
        Attempt(self.0 + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_attempt_differs_from_every_one_before() {
        let first = Attempt::default();
        let second = first.next();
        let third = second.next();
        assert_ne!(first, second);
        assert_ne!(second, third);
        assert_ne!(first, third);
        assert_eq!(second, first.next());
    }
}

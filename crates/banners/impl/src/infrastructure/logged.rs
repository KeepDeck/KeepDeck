//! What the log has been told of banners not shown. A notice nobody was told
//! of is offered again and again, every few seconds while agents work: the
//! log hears why once, not each time.

use std::sync::{Mutex, PoisonError};

use crate::domain::NotShown;

/// The reason logged last; none since a banner was shown.
pub(super) struct Logged(Mutex<Option<NotShown>>);

impl Logged {
    pub(super) const fn new() -> Logged {
        Logged(Mutex::new(None))
    }

    /// Why a banner was not shown, if the log has not just been told so.
    pub(super) fn news(&self, sent: &Result<(), NotShown>) -> Option<NotShown> {
        let why = sent.as_ref().err();
        // Nothing panics while it is held.
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_ref() == why {
            return None;
        }
        *last = why.cloned();
        last.clone()
    }
}

#[cfg(test)]
mod tests;

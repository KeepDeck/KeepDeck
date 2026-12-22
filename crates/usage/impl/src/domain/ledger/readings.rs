//! What the page reads for the ledger: one thing at a time, from when a page
//! says that it can read any. A page that is gone does not answer: the one
//! after it is asked for the same under a new attempt, and what the old one
//! says counts for nothing.

use super::ends::Unread;
use super::Session;

/// What the page is to read.
#[derive(Clone, Debug)]
pub(super) enum Want {
    /// The end of a session's file, to book what is in it.
    End(Unread),
    /// The files of a session, for what they prove.
    Files(Session),
}

#[derive(Clone, Debug, Default)]
pub(super) struct Readings {
    /// When a page last said that it can read.
    pub(super) reader: Option<f64>,
    /// By the attempt it is answered by.
    out: Option<(u64, Want)>,
    /// The clock as it was last heard of.
    pub(super) now: f64,
}

impl Readings {
    pub(super) fn page_reads(&mut self, now: f64, attempt: u64) {
        self.reader = Some(now);
        if let Some((asked, _)) = &mut self.out {
            *asked = attempt;
        }
    }

    pub(super) fn ask(&mut self, attempt: u64, want: Want) {
        self.out = Some((attempt, want));
    }

    pub(super) fn out(&self) -> Option<&(u64, Want)> {
        self.out.as_ref()
    }

    /// The end that was asked for by this attempt, answered now.
    pub(super) fn end_read(&mut self, attempt: u64) -> Option<Unread> {
        match self.out.take_if(|(asked, want)| *asked == attempt && matches!(want, Want::End(_)))? {
            (_, Want::End(unread)) => Some(unread),
            (_, Want::Files(_)) => None,
        }
    }

    /// Whether files were asked for by this attempt, answered now.
    pub(super) fn files_read(&mut self, attempt: u64) -> bool {
        self.out.take_if(|(asked, want)| *asked == attempt && matches!(want, Want::Files(_))).is_some()
    }
}

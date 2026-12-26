//! What the history files of every session generation of the instance take,
//! as the worker last counted them. The worker refreshes the one pair an
//! operation touched; a reader takes all of it under one short lock, never
//! waiting for the disk, the worker's queue or a feeder.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use keepdeck_lifecycle_api::SessionId;
use serde::Serialize;
use ts_rs::TS;

use crate::domain::packing::Sender;
use crate::domain::spilling::Stop;
use crate::infrastructure::lock;
use crate::infrastructure::spill_file::Usage;

/// What one session generation's history files take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct SessionUsage {
    pub session: SessionId,
    #[ts(type = "number")]
    pub generation: u64,
    /// Its terminal is gone and its files are to go: they are still on the
    /// disk, as a read held them or their removal failed.
    pub leaving: bool,
    /// Of a leaving one, its close was tried again and still left files: no
    /// close is tried for them any more, and they stay until the instance's
    /// cleanup. A leaving one not retained is still closing.
    pub retained: bool,
    pub usage: Usage,
}

/// Why writing a terminal's older history is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum WritePause {
    Quota,
    NoSpace,
    Refused,
    Failed,
}

impl From<Stop> for WritePause {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Quota { .. } => Self::Quota,
            Stop::NoSpace { .. } => Self::NoSpace,
            Stop::Refused => Self::Refused,
            Stop::Failed => Self::Failed,
        }
    }
}

/// Every session generation that has history files, and what they take in
/// all: the sum of the same rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct HistoryUsage {
    pub sessions: Vec<SessionUsage>,
    /// Includes terminals that could not write even their first file.
    pub pauses: Vec<(SessionId, WritePause)>,
    /// A cleanup has not yet reached the end of the disk queue.
    pub cleaning: bool,
    pub total: Usage,
}

/// One pair's row as published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) leaving: bool,
    pub(super) retained: bool,
    pub(super) usage: Usage,
}

/// The rows the worker publishes, by session and generation.
#[derive(Default)]
pub(super) struct Published {
    rows: Mutex<BTreeMap<Sender, Row>>,
    pauses: Mutex<BTreeMap<Sender, WritePause>>,
    cleaning: AtomicUsize,
}

impl HistoryUsage {
    /// No file at all.
    pub fn empty() -> Self {
        Self {
            sessions: Vec::new(),
            pauses: Vec::new(),
            cleaning: false,
            total: Usage::default(),
        }
    }
}

/// Also settles a refused or abandoned job.
pub(super) struct Cleaning(Arc<Published>);

impl Drop for Cleaning {
    fn drop(&mut self) {
        self.0.cleaning.fetch_sub(1, Ordering::Release);
    }
}

impl Published {
    pub(super) fn cleaning(self: &Arc<Self>) -> Cleaning {
        self.cleaning.fetch_add(1, Ordering::Relaxed);
        Cleaning(Arc::clone(self))
    }

    /// `sender`'s row is `row` now; none takes it away.
    pub(super) fn set(&self, sender: Sender, row: Option<Row>) {
        let mut rows = lock(&self.rows);
        match row {
            Some(row) => {
                rows.insert(sender, row);
            }
            None => {
                rows.remove(&sender);
            }
        }
    }

    /// Only transitions into, out of or between stops reach this lock.
    pub(super) fn pause(&self, sender: Sender, stop: Option<Stop>) {
        let mut pauses = lock(&self.pauses);
        if let Some(reason) = stop {
            pauses.insert(sender, reason.into());
        } else {
            pauses.remove(&sender);
        }
    }

    /// Read the cleanup flag before the rows. A completed cleanup's
    /// publications must already be reflected when the flag is clear.
    pub(super) fn snapshot(&self) -> HistoryUsage {
        let cleaning = self.cleaning.load(Ordering::Acquire) != 0;
        let rows = lock(&self.rows);
        let mut total = Usage::default();
        let sessions = rows
            .iter()
            .map(|(sender, row)| {
                total = total.combined(row.usage);
                SessionUsage {
                    session: sender.session,
                    generation: sender.generation,
                    leaving: row.leaving,
                    retained: row.retained,
                    usage: row.usage,
                }
            })
            .collect();
        drop(rows);
        let pauses = lock(&self.pauses)
            .iter()
            .map(|(sender, reason)| (sender.session, *reason))
            .collect();
        HistoryUsage {
            cleaning,
            sessions,
            total,
            pauses,
        }
    }
}

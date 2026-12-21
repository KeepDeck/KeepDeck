//! What the history files of every session generation of the instance take,
//! as the worker last counted them. The worker refreshes the one pair an
//! operation touched; a reader takes all of it under one short lock, never
//! waiting for the disk, the worker's queue or a feeder.

use std::collections::BTreeMap;
use std::sync::Mutex;

use keepdeck_lifecycle_api::SessionId;
use serde::Serialize;
use ts_rs::TS;

use crate::domain::packing::Sender;
use crate::infrastructure::render_loop::lock;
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

/// Every session generation that has history files, and what they take in
/// all: the sum of the same rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct HistoryUsage {
    pub sessions: Vec<SessionUsage>,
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
}

impl HistoryUsage {
    /// No file at all.
    pub fn empty() -> Self {
        Self {
            sessions: Vec::new(),
            total: Usage::default(),
        }
    }
}

impl Published {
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

    /// The rows and their sum, as they stand at one moment.
    pub(super) fn snapshot(&self) -> HistoryUsage {
        let rows = lock(&self.rows);
        let mut total = Usage::default();
        let sessions = rows
            .iter()
            .map(|(sender, row)| {
                total = total.add(row.usage);
                SessionUsage {
                    session: sender.session,
                    generation: sender.generation,
                    leaving: row.leaving,
                    retained: row.retained,
                    usage: row.usage,
                }
            })
            .collect();
        HistoryUsage { sessions, total }
    }
}

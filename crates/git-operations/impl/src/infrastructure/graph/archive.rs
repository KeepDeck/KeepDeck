use super::{Cancel, GitFailure, GitGraphRow, GitSearch, GitTagRange};
use crate::domain::wire::{GitGraphRecord, GitLaneFrontier};
use keepdeck_git::head::is_commit_sha;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

const MAX_ROWS: u32 = 1_048_576;
const INDEX_ENTRY: u64 = 4;
const DATA_START: u64 = INDEX_ENTRY * MAX_ROWS as u64;
const PAGE_HEADER: u64 = 8;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ENTRY_BYTES: usize = 1024 * 1024;
const MAX_COLUMNS: usize = 4096;

pub(in crate::infrastructure) struct Archive {
    pub(super) query: Option<GitSearch>,
    pub(super) range: OnceLock<GitTagRange>,
    file: Mutex<Slot>,
    pub(super) cancelled: AtomicBool,
    replay: Mutex<Option<Cancel>>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct StoredPage {
    pub(super) lanes: Option<GitLaneFrontier>,
    pub(super) rows: Vec<Commit>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Commit {
    pub(super) oid: String,
    pub(super) parents: Vec<String>,
}

enum Slot {
    Unopened,
    Open(Pages),
    Closed,
}

struct Pages {
    file: File,
    start: Option<u32>,
    /// End of the last recorded page in the forward stream.
    end: Option<u32>,
    bytes: u64,
    full: bool,
}

impl Archive {
    pub(in crate::infrastructure) fn new(query: Option<GitSearch>) -> Self {
        Self {
            query,
            range: OnceLock::new(),
            file: Mutex::new(Slot::Unopened),
            cancelled: AtomicBool::new(false),
            replay: Mutex::new(None),
        }
    }

    pub(in crate::infrastructure) fn close(&self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(cursor) = self.replay.lock().unwrap().take() {
            cursor.cancel();
        }
        *self.file.lock().unwrap() = Slot::Closed;
    }

    pub(super) fn start_replay(&self, cursor: Cancel) -> Result<(), GitFailure> {
        let mut replay = self.replay.lock().unwrap();
        if self.cancelled.load(Ordering::Acquire) {
            cursor.cancel();
            return Err(GitFailure::Stale);
        }
        *replay = Some(cursor);
        Ok(())
    }

    pub(super) fn finish_replay(&self) {
        self.replay.lock().unwrap().take();
    }

    pub(super) fn record(&self, record: GitGraphRecord, rows: &[GitGraphRow]) {
        if rows.is_empty() {
            return;
        }
        let mut slot = self.file.lock().unwrap();
        if matches!(*slot, Slot::Unopened) {
            *slot = Pages::open().map_or(Slot::Closed, Slot::Open);
        }
        let Slot::Open(pages) = &mut *slot else {
            return;
        };
        if pages.append(record, rows).is_err() {
            // Previously written entries remain addressable. Do not retry
            // an append after a failed or partial write.
            pages.full = true;
        }
    }

    pub(super) fn read(&self, index: u32) -> Option<(u32, StoredPage)> {
        let mut slot = self.file.lock().unwrap();
        let Slot::Open(pages) = &mut *slot else {
            return None;
        };
        // A missing archive is a cache miss. The normal cursor is still valid.
        pages.read(index).ok().flatten()
    }
}

impl Pages {
    fn open() -> io::Result<Self> {
        Ok(Self {
            file: tempfile::tempfile()?,
            start: None,
            end: None,
            bytes: DATA_START,
            full: false,
        })
    }

    fn append(&mut self, record: GitGraphRecord, rows: &[GitGraphRow]) -> io::Result<()> {
        if self.full {
            return Ok(());
        }
        let first = self.start.unwrap_or(record.start);
        let Some(end) = record.start.checked_add(rows.len() as u32) else {
            self.full = true;
            return Ok(());
        };
        if end.saturating_sub(first) > MAX_ROWS
            || self.end.is_some_and(|end| record.start != end)
            || record.lanes.as_ref().is_some_and(|lanes| !valid(lanes))
        {
            self.full = true;
            return Ok(());
        }
        let page = StoredPage {
            lanes: record.lanes,
            rows: rows
                .iter()
                .map(|row| Commit {
                    oid: row.oid.clone(),
                    parents: row.parents.clone(),
                })
                .collect(),
        };
        let bytes = serde_json::to_vec(&page)?;
        let page_end = self.bytes + PAGE_HEADER + bytes.len() as u64;
        if bytes.len() > MAX_ENTRY_BYTES || page_end > MAX_FILE_BYTES {
            self.full = true;
            return Ok(());
        }
        self.file.seek(io::SeekFrom::Start(self.bytes))?;
        self.file.write_all(&record.start.to_le_bytes())?;
        self.file.write_all(&(bytes.len() as u32).to_le_bytes())?;
        self.file.write_all(&bytes)?;
        // Each row points directly to its page. Variable page sizes therefore
        // cost a constant number of file lookups, including on a reverse scan.
        self.file.seek(io::SeekFrom::Start(
            u64::from(record.start - first) * INDEX_ENTRY,
        ))?;
        let offsets = (self.bytes as u32).to_le_bytes().repeat(rows.len());
        self.file.write_all(&offsets)?;
        self.start = Some(first);
        self.end = Some(end);
        self.bytes = page_end;
        Ok(())
    }

    fn read(&mut self, index: u32) -> io::Result<Option<(u32, StoredPage)>> {
        let Some(first) = self.start else {
            return Ok(None);
        };
        if index < first || self.end.is_none_or(|end| index >= end) {
            return Ok(None);
        }
        self.file
            .seek(io::SeekFrom::Start(u64::from(index - first) * INDEX_ENTRY))?;
        let offset = self.word()?;
        self.file.seek(io::SeekFrom::Start(u64::from(offset)))?;
        let start = self.word()?;
        let size = self.word()? as usize;
        if size > MAX_ENTRY_BYTES {
            return Ok(None);
        }
        let mut bytes = vec![0; size];
        self.file.read_exact(&mut bytes)?;
        Ok(Some((start, serde_json::from_slice(&bytes)?)))
    }

    fn word(&mut self) -> io::Result<u32> {
        let mut bytes = [0; 4];
        self.file.read_exact(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }
}

fn valid(frontier: &GitLaneFrontier) -> bool {
    let columns = usize::from(frontier.columns);
    columns <= MAX_COLUMNS
        && frontier.waiting.len() <= columns
        && frontier.holes.len() <= columns
        && frontier.occupied.len() <= columns.div_ceil(32)
        && frontier
            .waiting
            .iter()
            .all(|(oid, column)| *column < frontier.columns && is_commit_sha(oid))
        && frontier
            .holes
            .iter()
            .all(|column| *column < frontier.columns)
}

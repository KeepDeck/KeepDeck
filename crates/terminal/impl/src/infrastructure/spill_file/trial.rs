//! A trial of segments against a file for each record, in a bench build and
//! only in a directory created for it: its records are appended to shared
//! files, and registered, held, read and removed as any others. The two are
//! compared in a process that began a [`Trial`], and nowhere else.
//!
//! A segment's file is kept while anything registered lies in it, and goes
//! with the last of them, whole: until then every byte of it counts against
//! the quota, those of the records gone from it too.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use super::read::Address;
use super::segment::{AppendError, Segment};
use super::write::{write_sections, Attempt, Measured};
use super::{cost, Error, Quota, SpillDir, SpillFile, WriteError};

/// How the whole process keeps its history's files, for a bench to compare
/// one way with the other: begun by the bench itself, in so many words, as
/// nothing in this crate begins one.
pub struct Trial {
    /// The most bytes of a segment; none for a file for each record.
    pub segments: Option<u64>,
    /// Ends the process, told what went wrong: a run whose writes paused or
    /// whose files stayed compares nothing. It is called on the worker's
    /// thread, which outlives a panic.
    pub fail: fn(&str) -> !,
}

static TRIAL: OnceLock<Trial> = OnceLock::new();

impl Trial {
    /// Begins it, once in a process and before any terminal is opened.
    pub fn begin(self) {
        assert!(TRIAL.set(self).is_ok(), "a trial is under way already");
    }
}

/// Creates a session's directory the way the trial under way has it, or as
/// ever.
pub(crate) fn create(
    root: &Path,
    session: u64,
    generation: u64,
    quota: Arc<Quota>,
) -> Result<SpillDir, Error> {
    match TRIAL.get().and_then(|trial| trial.segments) {
        Some(capacity) => {
            SpillDir::create_in_segments(root, session, generation, quota, capacity)
        }
        None => SpillDir::create_with_quota(root, session, generation, quota),
    }
}

/// A record was not written: the end of a trial, but for a write that came
/// after its terminal closed.
pub(crate) fn not_written(error: &WriteError) {
    if !matches!(error, WriteError::Closed) {
        fail("a record was not written", error);
    }
}

/// A file or a session's directory was not removed: the end of a trial.
pub(super) fn not_removed(error: &io::Error) {
    fail("a file was not removed", error);
}

fn fail(what: &str, error: &dyn std::fmt::Debug) {
    if let Some(trial) = TRIAL.get() {
        (trial.fail)(&format!("{what}: {error:?}"));
    }
}

/// A segment's file.
struct Shared {
    /// Its bytes, whoever's they were.
    len: u64,
    /// How many registered records lie in it, a leftover among them.
    live: usize,
}

/// The segments of one directory.
pub(super) struct Segments {
    capacity: u64,
    files: BTreeMap<PathBuf, Shared>,
    /// The one appended to, which is among `files`.
    active: Option<(PathBuf, Segment)>,
    /// How many were created: the next one's name.
    created: u64,
}

impl Segments {
    fn new(capacity: u64) -> Self {
        Self {
            capacity,
            files: BTreeMap::new(),
            active: None,
            created: 0,
        }
    }

    /// Appends `record` to the active segment of the directory at `dir`, or
    /// to a new one where there is none or it has no room, its bytes put in
    /// the file by `write`. What a failure leaves is told as of a record's
    /// own file.
    pub(super) fn append_by(
        &mut self,
        dir: &Path,
        record: &Measured<'_>,
        mut write: impl FnMut(&mut File, &Measured<'_>) -> (io::Result<()>, u64),
    ) -> Attempt {
        if record.record_len() > self.capacity {
            return Attempt::Refused(Error::Io(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "the record is longer than a whole segment",
            )));
        }
        let mut told = self.append_active(dir, record, &mut write);
        if let Ok((_, Err(AppendError::Full { .. }))) = told {
            self.close_active();
            told = self.append_active(dir, record, &mut write);
        }
        let (path, told) = match told {
            Ok(told) => told,
            Err(error) => return Attempt::Refused(Error::Io(error)),
        };
        match told {
            Ok(at) => {
                self.take_in(&path, at.len);
                Attempt::Written(SpillFile {
                    at: Some(at),
                    ..record.file_at(path)
                })
            }
            Err(AppendError::Cut(write)) => self.failed(path, write, None),
            Err(AppendError::Torn {
                write,
                cleanup,
                bytes,
            }) => self.failed(path, write, Some((cleanup, bytes))),
            // Neither comes: the record fits an empty segment, and one that
            // tore is active no longer.
            Err(AppendError::Full { .. } | AppendError::Closed) => {
                self.failed(path, io::Error::other("the segment takes no record"), None)
            }
        }
    }

    /// Appends `record` to the active segment, created first where there is
    /// none, and tells which file it is.
    fn append_active(
        &mut self,
        dir: &Path,
        record: &Measured<'_>,
        write: &mut impl FnMut(&mut File, &Measured<'_>) -> (io::Result<()>, u64),
    ) -> io::Result<(PathBuf, Result<Address, AppendError>)> {
        let (path, segment) = match &mut self.active {
            Some(active) => active,
            none => {
                let path = dir.join(format!("segment-{}", self.created));
                let segment = {
                    let _creating = cost::begin(cost::FileOp::Create);
                    Segment::with_capacity(&path, self.capacity)?
                };
                self.created += 1;
                self.files.insert(path.clone(), Shared { len: 0, live: 0 });
                none.insert((path, segment))
            }
        };
        let told = segment.append_by(record, |file, record| {
            let _writing = cost::begin(cost::FileOp::Data);
            write(file, record)
        });
        Ok((path.clone(), told))
    }

    /// Settles a record whose `write` failed, `torn` telling what of it could
    /// not be cut off the segment at `path`. A segment with nothing else in
    /// it goes at once, as a record's own file would. What stays is left
    /// over, and lies in the file as a record does.
    fn failed(
        &mut self,
        path: PathBuf,
        write: io::Error,
        torn: Option<(io::Error, u64)>,
    ) -> Attempt {
        let empty = self.files.get(&path).is_none_or(|file| file.live == 0);
        if empty || torn.is_some() {
            self.close_active();
        }
        let left = if empty {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    Some((error, torn.map_or(0, |(_, bytes)| bytes)))
                }
                _ => {
                    self.files.remove(&path);
                    None
                }
            }
        } else {
            torn
        };
        let Some((cleanup, bytes)) = left else {
            return Attempt::Cleaned(write);
        };
        self.take_in(&path, bytes);
        Attempt::Leftover {
            write,
            cleanup,
            path,
            bytes,
        }
    }

    /// One more record in the file at `path`, `bytes` long.
    fn take_in(&mut self, path: &Path, bytes: u64) {
        if let Some(file) = self.files.get_mut(path) {
            file.len += bytes;
            file.live += 1;
        }
    }

    /// The bytes that go off the disk with a record in the file at `path`:
    /// all the file's with the last one, for which it is closed; none, the
    /// file kept, while others lie in it.
    pub(super) fn freed_with(&mut self, path: &Path) -> Option<u64> {
        let file = self.files.get(path)?;
        if file.live > 1 {
            return None;
        }
        let len = file.len;
        if self.active.as_ref().is_some_and(|(active, _)| active == path) {
            self.close_active();
        }
        Some(len)
    }

    /// One record fewer in the file at `path`, forgotten with the last one.
    pub(super) fn let_go(&mut self, path: &Path) {
        if let Some(file) = self.files.get_mut(path) {
            file.live -= 1;
            if file.live == 0 {
                self.files.remove(path);
            }
        }
    }

    /// Closes the active segment's file: nothing more is appended to it.
    pub(super) fn close_active(&mut self) {
        if let Some((_, segment)) = self.active.take() {
            let _closing = cost::begin(cost::FileOp::Close);
            drop(segment);
        }
    }
}

impl SpillDir {
    /// Creates the directory as [`SpillDir::create_with_quota`] does, its
    /// records to go into segments of `capacity` bytes at most.
    pub(crate) fn create_in_segments(
        root: &Path,
        session: u64,
        generation: u64,
        quota: Arc<Quota>,
        capacity: u64,
    ) -> Result<Self, Error> {
        let dir = Self::create_with_quota(root, session, generation, quota)?;
        dir.lock().segments = Some(Segments::new(capacity));
        Ok(dir)
    }

    /// The attempt to append `record` to a segment; none in a directory not
    /// created for it. The registry is held meanwhile, for no read that ends
    /// to remove the file appended to.
    pub(super) fn append(&self, record: &Measured<'_>) -> Option<Attempt> {
        let mut registry = self.lock();
        let segments = registry.segments.as_mut()?;
        Some(segments.append_by(&self.path, record, write_sections))
    }
}

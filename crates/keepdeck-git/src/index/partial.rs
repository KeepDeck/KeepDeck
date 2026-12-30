use super::{Action, Base, Changed, Error, Inputs, Invalid, Stage, TooLarge, Unsupported};
use crate::{blob::BLOB_MAX_BYTES, head::is_commit_sha, tree};
use std::fmt;
use std::sync::atomic::AtomicBool;

/// Exact sides of a single accepted comparison and the byte result
/// assembled by the caller. Unstage operates on stored blobs alone.
pub struct Partial {
    pub index: Stage,
    pub head: Stage,
    pub working: Option<Vec<u8>>,
    pub result: Vec<u8>,
}

// Candidate diagnostics must not print the user's file contents.
impl fmt::Debug for Partial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Partial")
            .field("index", &self.index)
            .field("head", &self.head)
            .finish_non_exhaustive()
    }
}

impl Partial {
    pub(super) fn validate(&self, action: Action) -> Result<(), Error> {
        if self.working.is_some() != (action == Action::Stage) {
            return Err(Invalid);
        }
        if !matches!(self.index.mode, 0o100644 | 0o100755)
            || self.index.mode != self.head.mode
            || !is_commit_sha(&self.index.oid)
            || !is_commit_sha(&self.head.oid)
            || (action == Action::Unstage && self.index == self.head)
        {
            return Err(Unsupported);
        }
        for bytes in self.working.iter().chain([&self.result]) {
            if bytes.len() > BLOB_MAX_BYTES {
                return Err(TooLarge);
            }
            if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
                return Err(Unsupported);
            }
        }
        Ok(())
    }

    pub(super) fn verify(
        &self,
        base: &Base,
        inputs: &mut Inputs,
        path: &[u8],
    ) -> Result<(), Error> {
        let commit = base.oid.as_deref().ok_or(Changed)?;
        let head = tree::file(&base.layout.root, commit, path, &AtomicBool::new(false))
            .map_err(|_| Changed)?;
        if head.mode != self.head.mode || head.oid != self.head.oid.as_ref() {
            return Err(Changed);
        }
        if let Some(working) = &self.working {
            inputs.check_working(working, self.index.mode)?;
        }
        Ok(())
    }
}

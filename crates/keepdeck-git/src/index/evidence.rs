//! Stable observations for comparing the index after a restart. Matching
//! bytes alone cannot identify the writer.
use super::inputs::{index_stat, verify_directory};
use super::{Base, Candidate, Changed, Checkout, Error, TooLarge, Unsupported, INDEX_BYTES};
use crate::operation::{Operation, Progress, RebaseBackend};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_of, Stat};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Evidence {
    /// Symbolic HEAD target, resolved commit and operation state.
    pub context: [u8; 32],
    /// SHA-256 of the entire index file. None means the file was absent.
    pub index: Option<[u8; 32]>,
}

impl Base {
    pub(crate) fn evidence(&self, index: Option<[u8; 32]>) -> Evidence {
        Evidence {
            context: context(self, self.oid.as_deref()),
            index,
        }
    }

    /// Publishing an ordinary staged commit changes only the resolved OID.
    pub(crate) fn committed(&self, oid: &str, index: Option<[u8; 32]>) -> Evidence {
        Evidence {
            context: context(self, Some(oid)),
            index,
        }
    }
}

impl Candidate {
    /// The preview's original inputs, even if the checkout has since changed.
    pub fn evidence(&mut self) -> Result<Evidence, Error> {
        Ok(self.base.evidence(self.inputs.index_digest()?))
    }
}

/// Read the published index without taking or removing any writer's lock.
pub fn evidence(checkout: &Checkout) -> Result<Evidence, Error> {
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    observe(checkout, Base::read(checkout)?)
}

/// A recovery observation must belong to the same HEAD as its enclosing scope.
pub fn evidence_at(
    checkout: &Checkout,
    branch: Option<&[u8]>,
    oid: Option<&str>,
) -> Result<Evidence, Error> {
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    let base = Base::read(checkout)?;
    if base.branch.as_deref() != branch || base.oid.as_deref() != oid {
        return Err(Changed);
    }
    observe(checkout, base)
}

fn observe(checkout: &Checkout, base: Base) -> Result<Evidence, Error> {
    let private = open_dir(&base.layout.private)?;
    let before = index_stat(&private)?;
    let index = match before {
        Some(stat) => {
            let mut file = open_beneath(&private, Path::new("index"))?;
            Some(stable_digest(&mut file, stat)?)
        }
        None => None,
    };
    base.verify(checkout)?;
    checkout.verify().map_err(|_| Changed)?;
    verify_directory(&private, &base.layout.private)?;
    if index_stat(&private)? != before {
        return Err(Changed);
    }
    Ok(base.evidence(index))
}

pub(super) fn stable_digest(file: &mut File, stamp: Stat) -> Result<[u8; 32], Error> {
    if stat_of(file)? != stamp {
        return Err(Changed);
    }
    let bytes = digest(file, stamp.len)?;
    if stat_of(file)? != stamp {
        return Err(Changed);
    }
    Ok(bytes)
}

// The saved preview can include working files after this exact prefix.
pub(super) fn digest(file: &mut File, len: u64) -> Result<[u8; 32], Error> {
    if len > INDEX_BYTES as u64 {
        return Err(TooLarge);
    }
    file.rewind()?;
    let mut hash = Sha256::new();
    if io::copy(&mut file.take(len), &mut hash)? != len {
        return Err(Changed);
    }
    Ok(hash.finalize().into())
}

// Fixed tags and big-endian lengths keep the format independent of Rust's
// enum layout, word size and string formatting. Branch names are raw bytes.
fn field(hash: &mut Sha256, value: Option<&[u8]>) {
    hash.update(value.map_or(u64::MAX, |v| v.len() as u64).to_be_bytes());
    if let Some(value) = value {
        hash.update(value);
    }
}

fn progress(hash: &mut Sha256, progress: &Progress) {
    hash.update(progress.step.to_be_bytes());
    hash.update(progress.total.to_be_bytes());
}

fn context(base: &Base, oid: Option<&str>) -> [u8; 32] {
    state_digest(base.branch.as_deref(), oid, &base.operation)
}

pub(crate) fn state_digest(
    branch: Option<&[u8]>,
    oid: Option<&str>,
    operation: &Operation,
) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"keepdeck-index-context-v1\0");
    field(&mut hash, branch);
    field(&mut hash, oid.map(str::as_bytes));
    match operation {
        Operation::None => hash.update([0]),
        Operation::Merge { heads } => {
            hash.update([1]);
            for head in heads {
                field(&mut hash, Some(head.as_bytes()));
            }
        }
        Operation::Rebase {
            backend,
            progress: step,
            head,
            onto,
        } => {
            hash.update([
                2,
                match backend {
                    RebaseBackend::Merge => 0,
                    RebaseBackend::Apply => 1,
                },
            ]);
            progress(&mut hash, step);
            field(&mut hash, head.as_deref().map(str::as_bytes));
            // Preserve the previous context when no destination is known.
            if let Some(onto) = onto {
                field(&mut hash, Some(onto.as_bytes()));
            }
        }
        Operation::Am { progress: step } => {
            hash.update([3]);
            progress(&mut hash, step);
        }
        Operation::CherryPick { head, sequenced } | Operation::Revert { head, sequenced } => {
            let tag = if matches!(operation, Operation::CherryPick { .. }) {
                4
            } else {
                5
            };
            hash.update([tag, u8::from(*sequenced)]);
            field(&mut hash, head.as_deref().map(str::as_bytes));
        }
        Operation::Incomplete => hash.update([6]),
        Operation::Ambiguous => hash.update([7]),
    }
    hash.finalize().into()
}

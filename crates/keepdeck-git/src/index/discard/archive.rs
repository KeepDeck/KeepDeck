//! Single immutable, bounded file. The journal stores its SHA-256 separately.
//! No names from disk are interpreted until that digest has been checked.
use super::*;
use crate::index::archive::{self as storage, bytes, field, image, read_bytes};

const V1: &[u8] = b"keepdeck-worktree\0\x01";
const V2: &[u8] = b"keepdeck-worktree\0\x02";
const MAX: usize = WORK_BYTES + crate::index::NAME_BYTES + 8192;

impl Archive {
    fn encode(&self) -> Vec<u8> {
        let mut out = match self.logical {
            Some(logical) => [V2, &logical].concat(),
            None => V1.to_vec(),
        };
        out.extend(self.checkout);
        out.extend(self.evidence.context);
        out.push(self.evidence.index.is_some() as u8);
        if let Some(index) = self.evidence.index {
            out.extend(index);
        }
        out.extend((self.entries.len() as u32).to_be_bytes());
        for entry in &self.entries {
            bytes(&mut out, &entry.path);
            out.extend(entry.parent.0.to_be_bytes());
            out.extend(entry.parent.1.to_be_bytes());
            for side in [&entry.original, &entry.discarded] {
                if let Some(f) = side {
                    out.extend(f.mode.to_be_bytes());
                    bytes(&mut out, &f.data);
                } else {
                    out.extend(u32::MAX.to_be_bytes());
                }
            }
        }
        out
    }

    fn decode(data: &[u8]) -> Result<Self, Error> {
        let (mut body, logical) = if let Some(mut body) = data.strip_prefix(V2) {
            let logical = field(&mut body)?;
            (body, Some(logical))
        } else {
            (data.strip_prefix(V1).ok_or(Unsupported)?, None)
        };
        let input = &mut body;
        let checkout = field(input)?;
        let context = field(input)?;
        let index = match field(input)? {
            [0] => None,
            [1] => Some(field(input)?),
            _ => return Err(Invalid),
        };
        let count = u32::from_be_bytes(field(input)?) as usize;
        if !(1..=MAX_FILES).contains(&count) {
            return Err(Invalid);
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let path = read_bytes(input)?;
            let parent = (
                u64::from_be_bytes(field(input)?),
                u64::from_be_bytes(field(input)?),
            );
            let original = image(input)?;
            let discarded = image(input)?;
            if original == discarded {
                return Err(Invalid);
            }
            entries.push(Entry {
                path,
                parent,
                original,
                discarded,
            });
        }
        if !input.is_empty() {
            return Err(Invalid);
        }
        validate_paths(&entries.iter().map(|e| e.path.clone()).collect::<Vec<_>>())?;
        Ok(Self {
            checkout,
            evidence: Evidence { context, index },
            logical,
            entries,
        })
    }

    pub(super) fn load(c: &Checkout, path: &Path, digest: [u8; 32]) -> Result<Self, Error> {
        let data = storage::load(c, path, MAX)?;
        if <[u8; 32]>::from(Sha256::digest(&data)) != digest {
            return Err(Changed);
        }
        let archive = Self::decode(&data)?;
        if identity(c)? != archive.checkout {
            return Err(Changed);
        }
        Ok(archive)
    }
}

impl Candidate {
    /// Pin the exact archive and reserve its encoded size before writing it.
    pub fn archive_info(&self) -> ([u8; 32], u64) {
        let data = self.archive.encode();
        (Sha256::digest(&data).into(), data.len() as u64)
    }

    /// A fresh path in a private directory outside the checkout. The
    /// caller must retain this file independently of journal compaction.
    pub fn backup(&self, c: &Checkout, path: &Path) -> Result<[u8; 32], Error> {
        if identity(c)? != self.archive.checkout || self.restore.is_some() {
            return Err(Changed);
        }
        let data = self.archive.encode();
        let digest = Sha256::digest(&data).into();
        storage::write(c, path, &data)?;
        if Archive::load(c, path, digest)? != self.archive {
            return Err(Changed);
        }
        Ok(digest)
    }
}

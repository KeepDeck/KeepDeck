//! Single immutable, bounded file. The journal stores its SHA-256 separately.
//! No names from disk are interpreted until that digest has been checked.
use super::*;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use tempfile::NamedTempFile;

const MAGIC: &[u8] = b"keepdeck-worktree\0\x01";
const MAX: usize = WORK_BYTES + crate::index::NAME_BYTES + 8192;

fn bytes(out: &mut Vec<u8>, value: &[u8]) {
    out.extend((value.len() as u32).to_be_bytes());
    out.extend(value);
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8], Error> {
    let (value, rest) = input.split_at_checked(n).ok_or(Invalid)?;
    *input = rest;
    Ok(value)
}

fn field<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], Error> {
    take(input, N)?.try_into().map_err(|_| Invalid)
}

fn read_bytes(input: &mut &[u8]) -> Result<Vec<u8>, Error> {
    let len = u32::from_be_bytes(field(input)?) as usize;
    Ok(take(input, len)?.to_vec())
}

fn image(input: &mut &[u8]) -> Result<Option<Image>, Error> {
    match u32::from_be_bytes(field(input)?) {
        u32::MAX => Ok(None),
        mode @ 0..=0o777 => Ok(Some(Image {
            mode,
            data: read_bytes(input)?,
        })),
        _ => Err(Invalid),
    }
}

impl Archive {
    fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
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
        let input = &mut data.strip_prefix(MAGIC).ok_or(Unsupported)?;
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
            entries,
        })
    }

    pub(super) fn load(c: &Checkout, path: &Path, digest: [u8; 32]) -> Result<Self, Error> {
        let (dir, name) = location(c, path)?;
        let stamp = stat_at(&dir, name)?;
        if stamp.kind != Kind::File || stamp.len > MAX as u64 {
            return Err(Unsupported);
        }
        let file = open_beneath(&dir, Path::new(name))?;
        let meta = file.metadata()?;
        if meta.mode() & 0o077 != 0 || meta.nlink() != 1 || stat_of(&file)? != stamp {
            return Err(Unsupported);
        }
        let mut data = Vec::new();
        (&file).take(stamp.len + 1).read_to_end(&mut data)?;
        if data.len() as u64 != stamp.len
            || <[u8; 32]>::from(Sha256::digest(&data)) != digest
            || stat_of(&file)? != stamp
            || stat_at(&dir, name)? != stamp
        {
            return Err(Changed);
        }
        let archive = Self::decode(&data)?;
        if identity(c)? != archive.checkout {
            return Err(Changed);
        }
        Ok(archive)
    }
}

fn location<'a>(c: &Checkout, path: &'a Path) -> Result<(File, &'a OsStr), Error> {
    c.verify().map_err(|_| Changed)?;
    let parent = path.parent().filter(|p| p.is_absolute()).ok_or(Invalid)?;
    let name = path.file_name().ok_or(Invalid)?;
    let dir = open_dir(parent)?;
    let canonical = parent.canonicalize()?;
    let layout = c.layout();
    if [&layout.root, &layout.private, &layout.common]
        .iter()
        .any(|root| canonical.starts_with(root))
        || dir.metadata()?.mode() & 0o077 != 0
        || id(&dir)? != id(&open_dir(&canonical)?)?
    {
        return Err(Unsupported);
    }
    Ok((dir, name))
}

impl Candidate {
    /// A fresh path in a private directory outside the checkout. The
    /// caller must retain this file independently of journal compaction.
    pub fn backup(&self, c: &Checkout, path: &Path) -> Result<[u8; 32], Error> {
        let (dir, _) = location(c, path)?;
        if identity(c)? != self.archive.checkout || self.restore.is_some() {
            return Err(Changed);
        }
        let data = self.archive.encode();
        let digest = Sha256::digest(&data).into();
        let mut file = NamedTempFile::new_in(path.parent().ok_or(Invalid)?)?;
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        let published = file.persist_noclobber(path).map_err(|_| Error::Recording)?;
        published.sync_all()?;
        dir.sync_all()?;
        if Archive::load(c, path, digest)? != self.archive {
            return Err(Changed);
        }
        Ok(digest)
    }
}

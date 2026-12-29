//! Build the unsigned tag bytes once for each observation. Preview hashes
//! without writing, and apply asks mktag to validate and store those bytes.
use super::{Error, Error::*, Tag};
use crate::{
    checkout::Checkout,
    cmd, commit,
    guard::{self, Frozen},
    operation::oid,
    refs::Reference,
};
use std::path::Path;

pub(super) fn read(dir: &Path, name: &str, row: &Reference) -> Result<Tag, Error> {
    if row.symbolic.is_some() {
        return Err(Unsupported);
    }
    let commit = row.commit.clone().ok_or(Unsupported)?;
    let message = if commit == row.oid {
        None
    } else {
        // Keep the outer annotation for nested tags. The ref reader has
        // already peeled its target all the way to a commit.
        let raw = guard::read(
            dir,
            &["cat-file", "tag", &row.oid],
            commit::MAX_MESSAGE_BYTES + 32 * 1024,
        )?;
        if raw.truncated {
            return Err(Unsupported);
        }
        let split = raw
            .bytes
            .windows(2)
            .position(|w| w == b"\n\n")
            .ok_or(Unsupported)?;
        let bytes = &raw.bytes[split + 2..];
        if bytes.len() > commit::MAX_MESSAGE_BYTES || bytes.contains(&0) {
            return Err(Unsupported);
        }
        Some(
            std::str::from_utf8(bytes)
                .map_err(|_| Unsupported)?
                .to_owned(),
        )
    };
    Ok(Tag {
        name: name.into(),
        oid: row.oid.clone(),
        commit,
        message,
    })
}

pub(super) struct Annotation {
    bytes: Vec<u8>,
    pub seconds: u64,
}

impl Annotation {
    pub fn new(
        dir: &Path,
        name: &str,
        commit: &str,
        message: &str,
        seconds: Option<u64>,
    ) -> Result<Self, Error> {
        if message.len() > commit::MAX_MESSAGE_BYTES
            || message.contains('\0')
            || message.trim().is_empty()
        {
            return Err(InvalidMessage);
        }
        let tagger = commit::Person::read(dir, "GIT_COMMITTER_IDENT").map_err(|err| match err {
            commit::Error::Identity => Identity,
            _ => Unavailable,
        })?;
        let (now, zone) = tagger.date.split_once(' ').ok_or(Identity)?;
        let seconds = seconds.unwrap_or(now.parse().map_err(|_| Identity)?);
        let mut bytes = format!("object {commit}\ntype commit\ntag {name}\ntagger ").into_bytes();
        bytes.extend(tagger.name);
        bytes.extend(b" <");
        bytes.extend(tagger.email);
        bytes.extend(format!("> {seconds} {zone}\n\n{message}").as_bytes());
        Ok(Self { bytes, seconds })
    }

    pub fn hash(&self, checkout: &Checkout, width: usize, write: bool) -> Result<String, Error> {
        let args: &[&str] = if write {
            &["mktag"]
        } else {
            &["hash-object", "-t", "tag", "--stdin"]
        };
        let config = Frozen::for_update(checkout.layout()).map_err(|_| Unsupported)?;
        let (mut git, _) = guard::command(checkout.selected(), args);
        config.configure(&mut git, checkout.layout());
        let out = cmd::run_interruptible(
            git,
            commit::input(&self.bytes).map_err(|_| Unavailable)?,
            Vec::new(),
            Some(width + 1),
            Some(cmd::GIT_TIMEOUT),
            None,
        )?;
        config.verify().map_err(|_| Changed)?;
        if out.truncated {
            return Err(Unavailable);
        }
        oid(out.bytes.strip_suffix(b"\n").ok_or(Unavailable)?, width).ok_or(Unavailable)
    }
}

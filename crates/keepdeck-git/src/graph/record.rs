use super::{Error, Row};
use crate::{head::is_commit_sha, Commit, GitError};
use std::io::BufRead;

const AUTHOR: usize = 1024;
const SUBJECT: usize = 4096;
const PARENTS: usize = 64 * 1024;

impl Row {
    pub(super) fn bytes(&self) -> usize {
        self.commit.sha.len()
            + self.commit.author.len()
            + self.commit.subject.len()
            + self.parents.iter().map(String::len).sum::<usize>()
    }
}

// Only display fields may be shortened. Consume their tails without
// allocating space for them, and insist on the terminating NUL.
fn field(input: &mut impl BufRead, limit: usize, shorten: bool) -> Result<(String, bool), Error> {
    let mut bytes = Vec::new();
    let mut cut = false;
    loop {
        let chunk = input.fill_buf().map_err(GitError::Spawn)?;
        if chunk.is_empty() {
            return Err(Error::Incomplete);
        }
        let end = chunk.iter().position(|&b| b == 0);
        let len = end.unwrap_or(chunk.len());
        let keep = len.min(limit - bytes.len());
        if keep < len {
            if !shorten {
                return Err(Error::Limit);
            }
            cut = true;
        }
        bytes.extend_from_slice(&chunk[..keep]);
        input.consume(len + usize::from(end.is_some()));
        if end.is_some() {
            break;
        }
    }
    if cut {
        if let Err(e) = std::str::from_utf8(&bytes) {
            if e.error_len().is_none() {
                bytes.truncate(e.valid_up_to());
            }
        }
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), cut))
}

pub(super) fn read(input: &mut impl BufRead, width: usize) -> Result<Option<Row>, Error> {
    if input.fill_buf().map_err(GitError::Spawn)?.is_empty() {
        return Ok(None);
    }
    let (sha, _) = field(input, 64, false)?;
    let (raw, _) = field(input, PARENTS, false)?;
    let valid = |oid: &str| oid.len() == width && is_commit_sha(oid);
    if !valid(&sha) {
        return Err(Error::InvalidRecord);
    }
    let mut parents = Vec::new();
    if !raw.is_empty() {
        for parent in raw.split(' ') {
            if !valid(parent) {
                return Err(Error::InvalidRecord);
            }
            parents.push(parent.to_owned());
        }
    }
    let (author, author_truncated) = field(input, AUTHOR, true)?;
    let timestamp = field(input, 20, false)?
        .0
        .parse()
        .map_err(|_| Error::InvalidRecord)?;
    let (subject, subject_truncated) = field(input, SUBJECT, true)?;
    Ok(Some(Row {
        commit: Commit {
            sha,
            author,
            timestamp,
            subject,
        },
        parents,
        author_truncated,
        subject_truncated,
    }))
}

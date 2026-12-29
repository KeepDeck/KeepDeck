//! Paged history and line attribution for a literal path at one immutable commit.
use super::{is_commit_sha, record, Error, Row, ARGS, PAGE_BYTES};
use crate::{blob, cmd::run_git_cancellable, layout::Layout, tree};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::AtomicBool;

const PAGE: usize = 128;

#[derive(Debug)]
pub struct Page {
    pub rows: Vec<Row>,
    /// Blame only. One index into rows per line, in file order.
    pub lines: Vec<u32>,
    pub has_more: bool,
}

// Blame can implicitly read .mailmap even without --use-mailmap. Run
// outside the worktree and suppress the bare repository's HEAD:.mailmap.
fn run(repo: &Layout, args: &[&OsStr], stop: &AtomicBool) -> Result<Vec<u8>, Error> {
    let base = [
        OsStr::new("--git-dir"),
        repo.private.as_os_str(),
        OsStr::new("--bare"),
    ];
    let options = [
        "-c",
        "core.bare=true",
        "-c",
        "mailmap.blob=",
        "-c",
        "mailmap.file=/dev/null",
        "-c",
        "blame.ignoreRevsFile=",
        "-c",
        "log.showSignature=false",
    ];
    let args = base
        .into_iter()
        .chain(options.iter().map(OsStr::new))
        .chain(args.iter().copied());
    let out = run_git_cancellable("/".as_ref(), args, 8 * 1024 * 1024, Some(stop))?;
    if out.truncated {
        return Err(Error::Limit);
    }
    Ok(out.bytes)
}

fn log<'a>() -> Vec<&'a OsStr> {
    ARGS.iter()
        .copied()
        .chain(["--no-mailmap"])
        .map(OsStr::new)
        .collect()
}

pub fn history(
    repo: &Layout,
    oid: &str,
    path: &[u8],
    offset: u32,
    stop: &AtomicBool,
) -> Result<Page, Error> {
    let commit = tree::file_commit(&repo.root, oid, path, stop)?;
    // --skip skips rename detection too. Replay the bounded prefix so a
    // rename on an earlier page still selects the correct older path.
    let count = offset.checked_add(PAGE as u32 + 1).ok_or(Error::Limit)?;
    let limit = format!("--max-count={count}");
    let mut args = log();
    args.extend([
        OsStr::new("--follow"),
        OsStr::new("--find-renames"),
        limit.as_ref(),
        commit.as_ref(),
        "--".as_ref(),
        OsStr::from_bytes(path),
    ]);
    let bytes = run(repo, &args, stop)?;
    let mut input = bytes.as_slice();
    let mut rows = Vec::new();
    let mut size = 0;
    for i in 0..count {
        let Some(row) = record::read(&mut input, commit.len())? else {
            break;
        };
        if i < offset {
            continue;
        }
        size += row.bytes();
        if rows.len() == PAGE || size > PAGE_BYTES {
            return Ok(Page {
                rows,
                lines: vec![],
                has_more: true,
            });
        }
        rows.push(row);
    }
    Ok(Page {
        rows,
        lines: vec![],
        has_more: false,
    })
}

// Incremental output has one range header per group, in traversal order.
// Ignore all display metadata and resolve the unique IDs with the same
// parser as the graph, including the actual merge parents.
fn origins(bytes: &[u8], width: usize, offset: usize, count: usize) -> Result<Vec<&str>, Error> {
    let mut lines = vec![""; count];
    let mut records = bytes.split(|&b| b == b'\n');
    while let Some(header) = records.next() {
        if header.is_empty() {
            break;
        }
        let mut fields = std::str::from_utf8(header)
            .map_err(|_| Error::InvalidRecord)?
            .split(' ');
        let oid = fields.next().ok_or(Error::InvalidRecord)?;
        let mut number = || {
            fields
                .next()
                .and_then(|v| v.parse::<usize>().ok())
                .ok_or(Error::InvalidRecord)
        };
        let _original = number()?;
        let start = number()?
            .checked_sub(offset + 1)
            .ok_or(Error::InvalidRecord)?;
        let end = start.checked_add(number()?).ok_or(Error::InvalidRecord)?;
        let range = lines.get_mut(start..end).ok_or(Error::InvalidRecord)?;
        if oid.len() != width
            || !is_commit_sha(oid)
            || fields.next().is_some()
            || range.is_empty()
            || range.iter().any(|id| !id.is_empty())
            || !records.any(|field| field.starts_with(b"filename "))
        {
            return Err(Error::InvalidRecord);
        }
        range.fill(oid);
    }
    if lines.contains(&"") {
        return Err(Error::Incomplete);
    }
    Ok(lines)
}

pub fn blame(
    repo: &Layout,
    oid: &str,
    path: &[u8],
    offset: u32,
    stop: &AtomicBool,
) -> Result<Page, Error> {
    let entry = tree::file(&repo.root, oid, path, stop)?;
    let text = match blob::read_oid(&repo.root, &entry.oid, entry.mode, stop)? {
        blob::Body::Bytes(text) => text,
        blob::Body::TooLarge { .. } => return Err(Error::Limit),
        blob::Body::Gitlink | blob::Body::Symlink => return Err(Error::InvalidRecord),
    };
    if text.contains(&0) || std::str::from_utf8(&text).is_err() {
        return Err(Error::InvalidRecord);
    }
    let total = text.split_inclusive(|&b| b == b'\n').count();
    let offset = offset as usize;
    let count = total
        .checked_sub(offset)
        .ok_or(Error::InvalidRecord)?
        .min(PAGE);
    let mut page = Page {
        rows: vec![],
        lines: vec![],
        has_more: false,
    };
    if count == 0 {
        return Ok(page);
    }
    let range = format!("{},+{count}", offset + 1);
    let bytes = run(
        repo,
        &[
            "--literal-pathspecs".as_ref(),
            "blame".as_ref(),
            "--ignore-revs-file=".as_ref(),
            "--no-textconv".as_ref(),
            "--incremental".as_ref(),
            "-L".as_ref(),
            range.as_ref(),
            oid.as_ref(),
            "--".as_ref(),
            OsStr::from_bytes(path),
        ],
        stop,
    )?;
    let ids = origins(&bytes, oid.len(), offset, count)?;
    let mut args = log();
    args.push("--no-walk=unsorted".as_ref());
    let mut seen = std::collections::HashSet::new();
    args.extend(
        ids.iter()
            .copied()
            .filter(|id| seen.insert(*id))
            .map(OsStr::new),
    );
    args.push("--".as_ref());
    let metadata = run(repo, &args, stop)?;
    let mut input = metadata.as_slice();
    let mut size = 0;
    for id in ids {
        let index = match page.rows.iter().position(|row| row.commit.sha == id) {
            Some(index) => index,
            None => {
                let row = record::read(&mut input, oid.len())?.ok_or(Error::Incomplete)?;
                if row.commit.sha != id {
                    return Err(Error::InvalidRecord);
                }
                size += row.bytes();
                if size > PAGE_BYTES {
                    break;
                }
                page.rows.push(row);
                page.rows.len() - 1
            }
        };
        page.lines.push(index as u32);
    }
    page.has_more = offset + page.lines.len() < total;
    Ok(page)
}

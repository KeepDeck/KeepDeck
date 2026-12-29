//! Git owns the three-way merge. Map equal lines to equal numbers including
//! their terminators. Marker-like file text can never be control data, and
//! the newline Git inserts before a marker never changes a selected line.
use super::{Block, Error, TooLarge, Unavailable, Unsupported};
use crate::{cmd, guard, GitError};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

const MAX_LINES: usize = 65_536;
const MAX_CONFLICTS: usize = 1024;
const START: &str = "<<<<<<< ours";
const BASE: &str = "||||||| base";
const MIDDLE: &str = "=======";
const END: &str = ">>>>>>> theirs";

pub(super) fn merge(
    ours: &str,
    base: &str,
    theirs: &str,
    cancelled: &AtomicBool,
) -> Result<Vec<Block>, Error> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut ids = HashMap::new();
    let mut lines = Vec::new();
    for (name, body) in [("ours", ours), ("base", base), ("theirs", theirs)] {
        let mut writer = BufWriter::new(File::create(root.join(name))?);
        for (i, line) in body.split_inclusive('\n').enumerate() {
            if i >= MAX_LINES {
                return Err(TooLarge);
            }
            let id = ids.entry(line).or_insert_with(|| {
                lines.push(line);
                lines.len() - 1
            });
            writeln!(writer, "{id}")?;
        }
        writer.flush()?;
    }

    // Only the private "ours" file is overwritten. This keeps the ordinary
    // command runner's strict exit handling for every other Git command.
    let (mut git, shown) = guard::command(
        root,
        &[
            "merge-file",
            "--diff3",
            "-L",
            "ours",
            "-L",
            "base",
            "-L",
            "theirs",
            "ours",
            "base",
            "theirs",
        ],
    );
    git.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env(
            "GIT_CEILING_DIRECTORIES",
            root.parent().ok_or(Unavailable)?.canonicalize()?,
        );
    let count = match cmd::run_interruptible(
        git,
        Stdio::null(),
        shown,
        Some(0),
        Some(cmd::GIT_TIMEOUT),
        Some(cancelled),
    ) {
        Ok(out) if !out.truncated => 0,
        Err(GitError::Command {
            status: Some(n @ 1..=127),
            stderr,
            ..
        }) if stderr.is_empty() => n as usize,
        _ => return Err(Unavailable),
    };
    // Each encoded line takes at most seven bytes. Bound the additional
    // four marker lines per conflict separately.
    let limit = 3 * MAX_LINES * 7 + MAX_CONFLICTS * 64;
    let mut merged = String::new();
    fs::File::open(root.join("ours"))?
        .take(limit as u64 + 1)
        .read_to_string(&mut merged)?;
    if merged.len() > limit {
        return Err(TooLarge);
    }
    decode(&merged, &lines, count)
}

fn decode(merged: &str, lines: &[&str], expected: usize) -> Result<Vec<Block>, Error> {
    let mut rows = merged.lines().peekable();
    let mut blocks = Vec::new();
    let mut conflicts = 0;
    while let Some(row) = rows.peek() {
        let conflict = *row == START;
        if conflict {
            rows.next();
        }
        let mut take = |end: &str| -> Result<String, Error> {
            let mut section = String::new();
            while let Some(&next) = rows.peek() {
                if next == end {
                    if end != START {
                        rows.next();
                    }
                    return Ok(section);
                }
                let id = next.parse::<usize>().map_err(|_| Unsupported)?;
                section.push_str(lines.get(id).ok_or(Unsupported)?);
                rows.next();
            }
            if end != START {
                return Err(Unsupported);
            }
            Ok(section)
        };
        blocks.push(if conflict {
            conflicts += 1;
            if conflicts > MAX_CONFLICTS {
                return Err(TooLarge);
            }
            Block::Conflict {
                ours: take(BASE)?,
                base: take(MIDDLE)?,
                theirs: take(END)?,
            }
        } else {
            Block::Common(take(START)?)
        });
    }
    if conflicts.min(127) != expected {
        return Err(Unsupported);
    }
    Ok(blocks)
}

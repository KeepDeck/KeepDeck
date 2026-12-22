//! Copies kept until a person removes them: never written over, and never
//! pruned — no lane of `backup` counts them, by their names. A copy gets its
//! name only once it is whole, checked and on the disk, so whatever stands
//! under such a name can be relied on.

use std::fs::{self, File};
use std::io::{self, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};

/// The names a kept copy of `path` may take, in order:
/// `<file>.<label>.bak`, then `<file>.<label>.2.bak`, `.3.bak` and on.
/// `label` says what it is a copy from before — a version, a step.
pub fn kept_names(path: &Path, label: &str) -> impl Iterator<Item = PathBuf> {
    let path = path.to_path_buf();
    let stem = format!("{}.{label}", path.file_name().unwrap_or_default().to_string_lossy());
    (1u32..).map(move |number| {
        path.with_file_name(if number == 1 { format!("{stem}.bak") } else { format!("{stem}.{number}.bak") })
    })
}

/// Where a kept copy is built before it has its name.
pub fn building(name: &Path) -> PathBuf {
    let mut file = name.file_name().unwrap_or_default().to_os_string();
    file.push(".tmp");
    name.with_file_name(file)
}

/// End what a [`place_new`] killed between its two steps left beside `name`,
/// and answer whether anything stands under that name. What is left there is
/// the copy itself under a second name, and would hold its room on the disk
/// after the copy is deleted. That it cannot be removed is no failure. Whoever
/// finds a kept copy by its name calls this, also where it needs no other.
pub fn finish_placing(name: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(name) {
        Ok(_) => {
            let _ = fs::remove_file(building(name));
            Ok(true)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Give the finished file at `built` its `name`: flushed first, and refused
/// (`AlreadyExists`) when anything stands under that name. A file refused is
/// left at `built`.
pub fn place_new(built: &Path, name: &Path) -> io::Result<()> {
    File::open(built)?.sync_all()?;
    // A link, not a rename: a rename would replace what stands there.
    match fs::hard_link(built, name) {
        Ok(()) => {
            let _ = fs::remove_file(built);
        }
        // A disk without links (exFAT). It has no rename that refuses a
        // taken name either, so the name is looked at first: what is put
        // there between the two is the one thing still written over. No test
        // on an ordinary disk comes here; with the temporary folder on an
        // exFAT volume, the tests of this crate do.
        Err(error) if error.kind() == ErrorKind::Unsupported => match fs::symlink_metadata(name) {
            Ok(_) => return Err(ErrorKind::AlreadyExists.into()),
            Err(error) if error.kind() == ErrorKind::NotFound => fs::rename(built, name)?,
            Err(error) => return Err(error),
        },
        Err(error) => return Err(error),
    }
    if let Some(dir) = name.parent() {
        // The name itself is on the disk, not only the bytes.
        let _ = File::open(dir).and_then(|dir| dir.sync_all());
    }
    Ok(())
}

/// Keep a checked copy of the plain file at `path` beside it, and answer
/// its name. A copy already there with the same bytes — of an attempt cut
/// short after it — is that copy, and no second is made; one with other
/// bytes stays, and the new copy takes the next name.
pub fn keep_copy(path: &Path, label: &str) -> io::Result<PathBuf> {
    for name in kept_names(path, label) {
        if finish_placing(&name)? {
            if name.is_file() && same_bytes(path, &name)? {
                return Ok(name);
            }
            continue;
        }
        let built = building(&name);
        // Never written into: it may be a copy, moved away from its name.
        let _ = fs::remove_file(&built);
        let placed = fs::copy(path, &built).and_then(|_| {
            if same_bytes(path, &built)? {
                place_new(&built, &name)
            } else {
                Err(io::Error::other(format!("the copy of {} is not the file: it changed meanwhile, or was not written whole", path.display())))
            }
        });
        if placed.is_err() {
            let _ = fs::remove_file(&built);
        }
        return placed.map(|()| name);
    }
    Err(io::Error::new(ErrorKind::AlreadyExists, "no name left for the copy"))
}

/// Whether two files hold the same bytes.
fn same_bytes(left: &Path, right: &Path) -> io::Result<bool> {
    let (left, right) = (File::open(left)?, File::open(right)?);
    if left.metadata()?.len() != right.metadata()?.len() {
        return Ok(false);
    }
    let mut right = BufReader::new(right).bytes();
    for byte in BufReader::new(left).bytes() {
        if right.next().transpose()? != Some(byte?) {
            return Ok(false);
        }
    }
    Ok(right.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{quarantine, snapshot};

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn the_same_content_is_kept_once_and_other_content_takes_the_next_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("digest.json");
        fs::write(&path, "one").unwrap();
        let first = keep_copy(&path, "v2").unwrap();
        assert_eq!(keep_copy(&path, "v2").unwrap(), first, "the copy of an attempt cut short is used");
        // As long as the first: told by its bytes, not its length.
        fs::write(&path, "two").unwrap();
        assert_eq!(keep_copy(&path, "v2").unwrap(), dir.path().join("digest.json.v2.2.bak"));
        fs::write(&path, "three").unwrap();
        assert_eq!(keep_copy(&path, "v2").unwrap(), dir.path().join("digest.json.v2.3.bak"));
        assert_eq!(fs::read_to_string(&first).unwrap(), "one", "never written over");
        // The second again: found among the ones kept.
        fs::write(&path, "two").unwrap();
        assert_eq!(keep_copy(&path, "v2").unwrap(), dir.path().join("digest.json.v2.2.bak"));
        assert_eq!(names_in(dir.path()).len(), 4);
    }

    #[test]
    fn a_name_that_is_taken_is_refused_and_what_stands_there_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (built, name) = (dir.path().join("a.tmp"), dir.path().join("a.bak"));
        fs::write(&built, "new").unwrap();
        fs::write(&name, "old").unwrap();
        assert_eq!(place_new(&built, &name).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&name).unwrap(), "old");
        assert_eq!(fs::read_to_string(&built).unwrap(), "new");
    }

    #[test]
    fn a_half_made_copy_is_no_copy_and_is_made_anew() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("digest.json");
        fs::write(&path, "whole").unwrap();
        fs::write(building(&dir.path().join("digest.json.v2.bak")), "who").unwrap();
        let kept = keep_copy(&path, "v2").unwrap();
        assert_eq!(fs::read_to_string(kept).unwrap(), "whole");
        assert_eq!(names_in(dir.path()).len(), 2);
    }

    #[test]
    fn what_a_killed_attempt_left_beside_a_named_copy_goes_with_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("digest.json");
        fs::write(&path, "one").unwrap();
        let kept = keep_copy(&path, "v2").unwrap();
        let left = building(&kept);
        // Whether the next attempt goes on with that copy or makes another.
        for (content, copies) in [("one", 1), ("two", 2)] {
            fs::write(&path, content).unwrap();
            fs::copy(&kept, &left).unwrap();
            keep_copy(&path, "v2").unwrap();
            assert!(!left.exists(), "{content}");
            assert_eq!(fs::read_to_string(&kept).unwrap(), "one");
            assert_eq!(names_in(dir.path()).len(), 1 + copies);
        }
        // Nor is it written into where the copy was given another name since.
        // A disk without links has no second name of it.
        if fs::hard_link(&kept, &left).is_ok() {
            fs::write(&path, "three").unwrap();
            let moved = dir.path().join("moved");
            fs::rename(&kept, &moved).unwrap();
            assert_eq!(keep_copy(&path, "v2").unwrap(), kept);
            assert_eq!((fs::read_to_string(&moved).unwrap(), fs::read_to_string(&kept).unwrap()), ("one".into(), "three".into()));
        }
        // What cannot be removed holds nothing up.
        fs::write(&path, "two").unwrap();
        fs::create_dir(&left).unwrap();
        assert_eq!(keep_copy(&path, "v2").unwrap(), dir.path().join("digest.json.v2.2.bak"));
        assert!(left.is_dir());
    }

    #[test]
    fn a_file_that_is_not_there_has_no_copy() {
        let dir = tempfile::tempdir().unwrap();
        assert!(keep_copy(&dir.path().join("none.json"), "v1").is_err());
        assert!(names_in(dir.path()).is_empty());
    }

    #[test]
    fn neither_the_quarantine_nor_the_pre_update_copies_ever_prune_a_kept_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage-cache.json");
        let mut kept = Vec::new();
        // More kept than either lane keeps, and the oldest files there are:
        // the first to go, were they counted.
        for generation in 0..8 {
            fs::write(&path, format!("kept {generation}")).unwrap();
            kept.push(keep_copy(&path, "before-limits").unwrap());
        }
        for generation in 0..12 {
            fs::write(&path, format!("update {generation}")).unwrap();
            snapshot(&path).unwrap();
            fs::write(&path, format!("rejected {generation}")).unwrap();
            quarantine(&path).unwrap();
        }
        for (generation, copy) in kept.iter().enumerate() {
            assert_eq!(fs::read_to_string(copy).unwrap(), format!("kept {generation}"));
        }
    }
}

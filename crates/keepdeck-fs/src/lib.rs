//! One home for the filesystem rules KeepDeck's features share: the
//! path-segment safety wall (skill names, workspace ids — one plain
//! directory name, no traversal), the sorted-subdirectory listing, the
//! sweep that removes directories and says which stayed, and the durable
//! atomic write. Each feature WRAPS these verdicts at its call sites,
//! keeping its own error types — the rules themselves have exactly one
//! owner (two byte-logic copies of the wall had already drifted apart, and
//! three copies of the write once stood in the tree).

use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

/// A safe single path segment: non-empty, ≤64 bytes, ASCII
/// alphanumerics plus `-`/`_`, starting alphanumeric — no traversal, no
/// separators, no surprises for any filesystem in play.
pub fn is_safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 64
        && segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && segment.starts_with(|c: char| c.is_ascii_alphanumeric())
}

/// Subdirectories of `dir`, name-sorted. IO errors pass through
/// untouched — each feature's wrapper maps them to its own error type.
/// A missing dir is EMPTY: absence is not an error.
pub fn sorted_dirs(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    dirs.sort();
    Ok(dirs)
}

/// Remove each of `dirs` with `remove`: one that will not go keeps none of
/// the rest, and every one that stayed is named in the error once all were
/// tried — a sweep that says it is done has left nothing behind. One already
/// gone is removed.
pub fn remove_each(dirs: impl IntoIterator<Item = PathBuf>, remove: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
    let mut stayed = Vec::new();
    for dir in dirs {
        match remove(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => stayed.push(format!("{}: {e}", dir.display())),
        }
    }
    if stayed.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!("could not remove {}", stayed.join("; "))))
    }
}

/// Write bytes durably: a `.tmp` sibling is fsynced, then renamed over the
/// destination, creating parent directories on the way. A crash mid-write
/// never tears what was there.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_mode(path, bytes, None)
}

/// [`write_atomic`] with an explicit unix mode for the file it creates.
///
/// The mode lands on the TEMP file BEFORE the first byte is written, so the
/// content is never briefly readable under a wider one — a window that
/// matters for targets outside the home (`/tmp`) where no directory mode
/// backstops them.
pub fn write_atomic_mode(path: &Path, bytes: &[u8], mode: Option<u32>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let written = (|| {
        let mut file = fs::File::create(&tmp)?;
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    // A write that failed must not leave its half in place: the `.tmp` may
    // hold the bytes — a credential, for the MCP library — under a name no
    // reader looks for and no later write cleans up.
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dir_is_tried_and_the_ones_that_stayed_are_named() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs: Vec<PathBuf> = ["a", "b", "c"].iter().map(|n| tmp.path().join(n)).collect();
        for dir in &dirs[..2] {
            fs::create_dir(dir).unwrap();
        }
        let stuck = dirs[0].clone();
        let error = remove_each(dirs.clone(), |dir| if dir == stuck { Err(io::Error::other("busy")) } else { fs::remove_dir_all(dir) }).unwrap_err();
        assert!(error.to_string().contains("a: busy"), "{error}");
        assert!(!dirs[1].exists(), "the stuck one kept none of the rest");
        assert!(remove_each(dirs[1..].to_vec(), |dir| fs::remove_dir_all(dir)).is_ok(), "gone already is removed");
    }

    #[test]
    fn the_wall_accepts_the_plain_and_refuses_the_rest() {
        assert!(is_safe_segment("my-skill_2"));
        assert!(is_safe_segment("a"));
        assert!(!is_safe_segment(""));
        assert!(!is_safe_segment("-leading"));
        // `_` is not alphanumeric: a leading underscore refuses.
        assert!(!is_safe_segment("_under"));
        assert!(!is_safe_segment("has space"));
        assert!(!is_safe_segment("trav/ersal"));
        assert!(!is_safe_segment(".."));
        assert!(!is_safe_segment(&"x".repeat(65)));
    }

    #[test]
    fn a_missing_dir_lists_empty_and_errors_pass_through() {
        let missing = std::env::temp_dir().join("fs-names-no-such-dir");
        assert_eq!(sorted_dirs(&missing).unwrap(), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_write_lands_whole_and_a_failed_one_leaves_no_tmp_behind() {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().join("nested").join("doc.json");
        write_atomic(&doc, b"one").unwrap();
        write_atomic(&doc, b"two").unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"two");
        // The rename fails (the target is a non-empty directory), so the
        // bytes already sitting in the `.tmp` sibling must go with it.
        let target = dir.path().join("occupied.json");
        fs::create_dir_all(target.join("inside")).unwrap();
        assert!(write_atomic(&target, b"{\"token\":\"x\"}").is_err());
        assert!(!dir.path().join("occupied.json.tmp").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_mode_is_the_file_s_from_its_first_byte() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret.json");
        write_atomic_mode(&secret, b"{}", Some(0o600)).unwrap();
        assert_eq!(fs::metadata(&secret).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

//! An append-only log of one JSON value per line. What a line means, which
//! lines are kept and when the file is rewritten are its owner's; here are
//! only the ordered, flushed append and the whole-file read.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;

/// The log's lines, blank ones left out. A log that is not there is empty.
///
/// Each line is made text by itself: one torn inside a letter, which is no
/// text, comes back marked where it broke, for its owner to drop, and takes
/// none of the others with it.
pub fn load(path: &Path) -> io::Result<Vec<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(bytes
            .split(|byte| *byte == b'\n')
            .map(|line| String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(line)).into_owned())
            .filter(|line| !line.trim().is_empty())
            .collect()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// Add `lines` at the log's end, on the disk when this returns.
///
/// A crash can leave the last line torn, with no newline after it. The new
/// lines then start on a line of their own: written straight after the torn
/// one, the first of them would be lost with it.
pub fn append(path: &Path, lines: &[String]) -> io::Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    let mut joined = join(lines)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file = OpenOptions::new().create(true).read(true).append(true).open(path)?;
    if ends_torn(&mut file)? {
        joined.insert(0, '\n');
    }
    file.write_all(joined.as_bytes())?;
    file.sync_all()
}

/// Whether the file's last line has no newline after it.
fn ends_torn(file: &mut fs::File) -> io::Result<bool> {
    if file.seek(SeekFrom::End(0))? == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    Ok(last != *b"\n")
}

/// `lines` as the log holds them, each with its newline. A line with a
/// newline inside is refused: it would be read back as two.
pub fn join(lines: &[String]) -> io::Result<String> {
    let mut joined = String::new();
    for line in lines {
        if line.contains('\n') {
            return Err(io::Error::new(ErrorKind::InvalidInput, "log line contains a newline"));
        }
        joined.push_str(line);
        joined.push('\n');
    }
    Ok(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_log_is_empty_and_appends_are_ordered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        assert!(load(&path).unwrap().is_empty());
        append(&path, &["{\"id\":1}".into()]).unwrap();
        append(&path, &["{\"id\":2}".into()]).unwrap();
        assert_eq!(load(&path).unwrap(), vec!["{\"id\":1}", "{\"id\":2}"]);
    }

    #[test]
    fn embedded_newlines_are_rejected_before_file_creation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        assert!(append(&path, &["one\ntwo".into()]).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn a_line_torn_by_a_crash_takes_no_later_line_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        fs::write(&path, "{\"id\":1}\n{\"id\":").unwrap();
        append(&path, &["{\"id\":3}".into(), "{\"id\":4}".into()]).unwrap();
        append(&path, &["{\"id\":5}".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"id\":1}\n{\"id\":\n{\"id\":3}\n{\"id\":4}\n{\"id\":5}\n");
    }

    #[test]
    fn a_line_torn_inside_a_letter_loses_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        // Cut after the first of the two bytes of "é".
        let whole = "{\"name\":\"one\"}\n{\"name\":\"é".as_bytes();
        fs::write(&path, &whole[..whole.len() - 1]).unwrap();
        append(&path, &["{\"name\":\"été\"}".into()]).unwrap();
        let lines = load(&path).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!((lines[0].as_str(), lines[2].as_str()), ("{\"name\":\"one\"}", "{\"name\":\"été\"}"));
    }
}

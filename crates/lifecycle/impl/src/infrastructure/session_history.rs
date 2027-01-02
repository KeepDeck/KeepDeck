use crate::domain::{
    ids::ProjectId,
    session_history::{upgrade_line, JournalCleanupLine, ProjectHistory},
};
use keepdeck_fs::jsonl;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead as _},
    path::Path,
    sync::{Mutex, MutexGuard},
};

// Appends and both rewrites share the file. A replacement page may already
// be writing when an old page's request reaches this lock.
static WRITER: Mutex<()> = Mutex::new(());

fn lock() -> io::Result<MutexGuard<'static, ()>> {
    WRITER
        .lock()
        .map_err(|error| io::Error::other(error.to_string()))
}

// Keep UTF-8 strict so a rewrite cannot write replacement characters back.
fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|line| !line.trim().is_empty())
}

/// The file's rows as they stand, each with its line ending, one at a time.
fn rows(file: fs::File) -> impl Iterator<Item = io::Result<Vec<u8>>> {
    let mut reader = io::BufReader::new(file);
    std::iter::from_fn(move || {
        let mut row = Vec::new();
        let read = reader.read_until(b'\n', &mut row);
        read.map(|length| (length > 0).then_some(row)).transpose()
    })
}

fn upgraded(row: &[u8]) -> Option<(String, &[u8])> {
    let body = row.strip_suffix(b"\n").unwrap_or(row);
    let body = body.strip_suffix(b"\r").unwrap_or(body);
    upgrade_line(body).map(|line| (line, &row[body.len()..]))
}

/// Bring the file's version 1 lines to this version, in one atomic rewrite
/// that keeps every other byte. A file with none is not touched, so running
/// this again does nothing.
pub fn upgrade(path: &Path) -> io::Result<()> {
    let _guard = lock()?;
    let file = match fs::File::open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        file => file?,
    };
    let mut old = false;
    for row in rows(file) {
        if upgraded(&row?).is_some() {
            old = true;
            break;
        }
    }
    if !old {
        return Ok(());
    }
    keepdeck_fs::write_atomic_with(path, |out| {
        for row in rows(fs::File::open(path)?) {
            let row = row?;
            match upgraded(&row) {
                Some((line, ending)) => {
                    out.write_all(line.as_bytes())?;
                    out.write_all(ending)?;
                }
                None => out.write_all(&row)?,
            }
        }
        Ok(())
    })
}

pub fn load(path: &Path) -> io::Result<Vec<String>> {
    let _guard = lock()?;
    Ok(lines(&read(path)?).map(str::to_owned).collect())
}

pub fn append(path: &Path, rows: &[String]) -> io::Result<()> {
    let _guard = lock()?;
    jsonl::append(path, rows)
}

fn check(text: &str, expected: &[String]) -> io::Result<()> {
    if lines(text).eq(expected.iter().map(String::as_str)) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "journal changed before rewrite",
        ))
    }
}

pub fn compact(path: &Path, expected: &[String], snapshot: &[String]) -> io::Result<()> {
    let _guard = lock()?;
    check(&read(path)?, expected)?;
    keepdeck_fs::write_atomic(path, jsonl::join(snapshot)?.as_bytes())
}

pub fn prune(
    path: &Path,
    expected: &[String],
    decoded: &[JournalCleanupLine],
    eligible: &HashSet<ProjectId>,
) -> io::Result<usize> {
    let _guard = lock()?;
    let text = read(path)?;
    check(&text, expected)?;
    if decoded.len() != expected.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "journal cleanup needs one verdict per line",
        ));
    }
    let mut histories = HashMap::<_, ProjectHistory>::new();
    for line in decoded {
        if let Some(project) = line
            .project()
            .filter(|project| eligible.contains(*project))
        {
            histories.entry(project).or_default().observe(line);
        }
    }
    if !histories.values().any(ProjectHistory::expired) {
        return Ok(expected.len());
    }

    // Keep the text and line endings of every surviving row, including blank
    // space and any row the decoder could not interpret.
    let mut rows = decoded.iter();
    let mut removed = 0;
    let next: String = text
        .split_inclusive('\n')
        .filter(|line| {
            if line.trim().is_empty() {
                return true;
            }
            let drop = rows
                .next()
                .and_then(JournalCleanupLine::project)
                .and_then(|project| histories.get(project))
                .is_some_and(ProjectHistory::expired);
            removed += usize::from(drop);
            !drop
        })
        .collect();
    keepdeck_fs::write_atomic(path, next.as_bytes())?;
    Ok(expected.len() - removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(&dir.path().join("journal.jsonl")).unwrap().is_empty());
    }

    #[test]
    fn load_skips_blank_lines_and_keeps_the_first_binding_after_a_torn_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.jsonl");
        let old = r#"{"e":"wsDeleted","v":1,"wsId":"old","at":"1"}"#;
        let torn = r#"{"e":"bound","v":1,"#;
        let binding = concat!(
            r#"{"e":"bound","v":1,"wsId":"ws","record":{"agent":"codex","sessionId":"new","#,
            r#""cwd":"/b","transcriptPath":"/b/trace","boundAt":"2","paneId":"p"}}"#,
        );
        fs::write(&path, format!("{old}\n\n{torn}")).unwrap();
        append(&path, &[binding.into()]).unwrap();
        assert_eq!(load(&path).unwrap(), [old, torn, binding]);
    }

    #[test]
    fn an_upgrade_moves_every_old_owner_and_keeps_the_other_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.jsonl");
        upgrade(&path).unwrap();
        assert!(!path.exists());
        let kept: [&[u8]; 5] = [
            b"{\"e\":\"bound\",\"v\":1,\n",
            b"  \r\n",
            b"{\"e\":\"moved\",\"v\":1,\"wsId\":\"ws-1\"}\r\n",
            b"{\"e\":\"sealed\",\"v\":3,\"wsId\":\"ws-1\"}\n",
            b"torn \xff\n",
        ];
        let old = concat!(
            // Release 2027.01.01.1 named no agent on a seal.
            r#"{"e":"sealed","v":1,"wsId":"ws-1","sessionId":"s","at":"1","extra":{"wsId":1.50}}"#,
            "\r\n",
            r#"{"v":1,"e":"wsClosing","wsId":"ws-1","at":"2"}"#,
            "\n",
            r#"{"e":"record","wsId":"ws-1","record":null}"#,
            "\n",
            r#"{"e":"wsDeleted","v":1,"wsId":"ws-1","at":"3"}"#,
        );
        let new = concat!(
            r#"{"e":"sealed","v":2,"projectId":"ws-1","sessionId":"s","at":"1","extra":{"wsId":1.50}}"#,
            "\r\n",
            r#"{"v":2,"e":"projectClosing","projectId":"ws-1","at":"2"}"#,
            "\n",
            r#"{"e":"record","projectId":"ws-1","record":null}"#,
            "\n",
            r#"{"e":"projectDeleted","v":2,"projectId":"ws-1","at":"3"}"#,
        );
        fs::write(&path, [kept.concat(), old.into()].concat()).unwrap();
        let tmp = dir.path().join("journal.jsonl.tmp");
        fs::create_dir(&tmp).unwrap();
        assert!(upgrade(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), [kept.concat(), old.into()].concat());
        fs::remove_dir(&tmp).unwrap();

        upgrade(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), [kept.concat(), new.into()].concat());
        // Nothing old is left, so a second launch writes nothing.
        fs::create_dir(&tmp).unwrap();
        upgrade(&path).unwrap();
    }

    #[test]
    fn pruning_preserves_new_writes_and_every_stream_without_a_trusted_close() {
        use JournalCleanupLine::{Close, History, Protected};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.jsonl");
        let gone = ProjectId("gone".into());
        let archived = ProjectId("archived".into());
        let disputed = ProjectId("disputed".into());
        let reopened = ProjectId("reopened".into());
        let history = |project: &ProjectId| History {
            project: project.clone(),
        };
        let close = |project: &ProjectId| Close {
            project: project.clone(),
        };
        let before = concat!(
            "history of gone\n archived history \r\nclose archived\r\n",
            "\nundecodable line\r\nclose gone\n",
            "disputed history\nlegacy ambiguous event\nclose disputed\n",
            "old lifetime\nclose reopened\nnew lifetime",
        );
        fs::write(&path, before).unwrap();
        let mut decoded = vec![
            history(&gone),
            history(&archived),
            close(&archived),
            Protected { project: None },
            close(&gone),
            history(&disputed),
            Protected {
                project: Some(disputed.clone()),
            },
            close(&disputed),
            history(&reopened),
            close(&reopened),
            history(&reopened),
        ];
        let eligible = HashSet::from([gone, disputed, reopened]);
        let stale = load(&path).unwrap();
        append(&path, &["latest binding".into()]).unwrap();
        assert!(prune(&path, &stale, &decoded, &eligible).is_err());
        assert!(compact(&path, &stale, &[]).is_err());
        let with_binding = format!("{before}\nlatest binding\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), with_binding);

        let current = load(&path).unwrap();
        decoded.push(History {
            project: ProjectId("active".into()),
        });
        let tmp = dir.path().join("journal.jsonl.tmp");
        fs::create_dir(&tmp).unwrap();
        assert!(prune(&path, &current, &decoded, &eligible).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), with_binding);
        fs::remove_dir(&tmp).unwrap();

        assert_eq!(
            prune(&path, &current, &decoded, &eligible).unwrap(),
            current.len() - 2
        );
        let after = with_binding
            .replace("history of gone\n", "")
            .replace("close gone\n", "");
        assert_eq!(fs::read_to_string(&path).unwrap(), after);
        let current = load(&path).unwrap();
        decoded.remove(4);
        decoded.remove(0);
        assert_eq!(
            prune(&path, &current, &decoded, &eligible).unwrap(),
            current.len()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), after);
    }
}

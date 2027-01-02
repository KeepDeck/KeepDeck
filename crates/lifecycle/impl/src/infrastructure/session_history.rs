use crate::domain::{
    ids::WorkspaceId,
    session_history::{JournalCleanupLine, WorkspaceHistory},
};
use keepdeck_fs::jsonl;
use std::{
    collections::{HashMap, HashSet},
    fs, io,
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
    eligible: &HashSet<WorkspaceId>,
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
    let mut histories = HashMap::<_, WorkspaceHistory>::new();
    for line in decoded {
        if let Some(workspace) = line
            .workspace()
            .filter(|workspace| eligible.contains(*workspace))
        {
            histories.entry(workspace).or_default().observe(line);
        }
    }
    if !histories.values().any(WorkspaceHistory::expired) {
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
                .and_then(JournalCleanupLine::workspace)
                .and_then(|workspace| histories.get(workspace))
                .is_some_and(WorkspaceHistory::expired);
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
    fn pruning_preserves_new_writes_and_every_stream_without_a_trusted_close() {
        use JournalCleanupLine::{Close, History, Protected};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.jsonl");
        let gone = WorkspaceId("gone".into());
        let archived = WorkspaceId("archived".into());
        let disputed = WorkspaceId("disputed".into());
        let reopened = WorkspaceId("reopened".into());
        let history = |workspace: &WorkspaceId| History {
            workspace: workspace.clone(),
        };
        let close = |workspace: &WorkspaceId| Close {
            workspace: workspace.clone(),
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
            Protected { workspace: None },
            close(&gone),
            history(&disputed),
            Protected {
                workspace: Some(disputed.clone()),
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
            workspace: WorkspaceId("active".into()),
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

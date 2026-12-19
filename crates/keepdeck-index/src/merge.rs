//! Consolidate an earlier per-client index under the shared store key.
//! Only the plugin can resolve different copies, including text differences
//! with identical stamps. Never hold the index lock while it reads the store.
use super::{IndexRow, SessionIndex};
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior, MAIN_DB};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum StoreMerge {
    Unchanged,
    Conflicts(Vec<String>),
    Merged(PathBuf),
}

fn verify(conn: &Connection) -> rusqlite::Result<()> {
    let check: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(rusqlite::Error::InvalidQuery);
    }
    conn.execute("INSERT INTO fts(fts) VALUES('integrity-check')", [])?;
    Ok(())
}

// The caller holds BEGIN IMMEDIATE. No other writer can slip between
// the snapshot and the merge. SQLite backup reads committed WAL pages too.
fn backup(path: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let file = tempfile::Builder::new()
        .prefix("index-before-merge-")
        .suffix(".sqlite")
        .tempfile_in(path.parent().ok_or("missing index directory")?)?;
    let src = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    src.backup(MAIN_DB, file.path(), None)?;
    verify(&Connection::open(file.path())?)?;
    Ok(file.keep()?.1)
}

impl SessionIndex {
    pub fn merge_store(
        &mut self,
        store: &str,
        alias: &str,
        fresh: &[IndexRow],
    ) -> Result<StoreMerge, String> {
        self.try_merge(store, alias, fresh)
            .map_err(|e| format!("merging history for {alias}: {e}"))
    }

    fn try_merge(
        &mut self,
        store: &str,
        alias: &str,
        fresh: &[IndexRow],
    ) -> Result<StoreMerge, Box<dyn std::error::Error>> {
        if store == alias || store.is_empty() || alias.is_empty() {
            return Err("invalid history store pair".into());
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE agent=?1)",
            [alias],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(StoreMerge::Unchanged);
        }

        // FTS agent/session_id are UNINDEXED. Materialize rowids once instead
        // of rescanning all searchable text for every pair we compare.
        tx.execute_batch(
            "CREATE TEMP TABLE copies (
            agent TEXT, sid TEXT, rid INTEGER, PRIMARY KEY(agent, sid)
        ) WITHOUT ROWID",
        )?;
        let texts = tx.execute(
            "INSERT INTO copies SELECT agent,session_id,rowid FROM fts WHERE agent IN (?1,?2)",
            [store, alias],
        )?;
        let (cards, paired, expected): (i64, i64, i64) = tx.query_row(
            "SELECT count(*),count(c.rid),count(DISTINCT s.session_id)
             FROM sessions s LEFT JOIN copies c ON c.agent=s.agent AND c.sid=s.session_id
             WHERE s.agent IN (?1,?2)",
            [store, alias],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if cards != i64::try_from(texts)? || paired != cards {
            return Err("unpaired session or search text".into());
        }
        let conflicts = tx
            .prepare(
                "SELECT a.session_id FROM sessions a
             JOIN sessions b ON b.agent=?2 AND b.session_id=a.session_id
             JOIN copies x ON x.agent=a.agent AND x.sid=a.session_id
             JOIN copies y ON y.agent=b.agent AND y.sid=b.session_id
             WHERE a.agent=?1 AND (
                (a.ref,a.cwd,a.title,a.transcript_path,a.mtime,a.size) IS NOT
                (b.ref,b.cwd,b.title,b.transcript_path,b.mtime,b.size)
                OR (SELECT content FROM fts WHERE rowid=x.rid) IS NOT
                   (SELECT content FROM fts WHERE rowid=y.rid))
             ORDER BY a.session_id",
            )?
            .query_map([store, alias], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        if conflicts.len() != fresh.len()
            || conflicts
                .iter()
                .zip(fresh)
                .any(|(id, row)| row.agent != store || &row.session_id != id)
        {
            return Ok(StoreMerge::Conflicts(conflicts));
        }
        let copy = backup(Path::new(tx.path().ok_or("missing index path")?))?;
        tx.execute(
            "DELETE FROM fts WHERE rowid IN (SELECT a.rid FROM copies a
             JOIN copies b ON b.sid=a.sid AND b.agent=?1 WHERE a.agent=?2)",
            [store, alias],
        )?;
        tx.execute("UPDATE fts SET agent=?1 WHERE agent=?2", [store, alias])?;
        tx.execute(
            "DELETE FROM sessions WHERE agent=?2 AND session_id IN
                    (SELECT sid FROM copies WHERE agent=?1)",
            [store, alias],
        )?;
        tx.execute(
            "UPDATE sessions SET agent=?1 WHERE agent=?2",
            [store, alias],
        )?;
        Self::write_rows(&tx, fresh)?;
        // Compare both final key sets with the original union, including
        // keys known only to the client that is no longer installed.
        for table in ["sessions", "fts"] {
            let ok: bool = tx.query_row(&format!(
                "SELECT count(*)=?1 AND count(DISTINCT session_id)=?1
                    AND count(*) FILTER (WHERE agent=?2 AND session_id IN (SELECT sid FROM copies))=?1
                 FROM {table} WHERE agent IN (?2,?3)"),
                params![expected, store,alias], |r| r.get(0))?;
            if !ok {
                return Err("history key mismatch".into());
            }
        }
        tx.execute_batch("DROP TABLE temp.copies")?;
        verify(&tx)?;
        tx.commit()?;
        Ok(StoreMerge::Merged(copy))
    }
}

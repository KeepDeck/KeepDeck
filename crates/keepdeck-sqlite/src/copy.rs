//! A copy: taken, checked, compared, named.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::{refused, Error, Result, Step};

/// How long a call waits for another opener to let go before `Busy`.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// How deep a check goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// Every page is read and holds together (`quick_check`).
    Quick,
    /// Also that every index says what its table says (`integrity_check`).
    Full,
}

/// Where two databases first differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Difference {
    /// The number a database gives its schema (`user_version`).
    SchemaNumber { left: i64, right: i64 },
    /// What the schema declares: a table, an index, a trigger, a view.
    Schema { name: String },
    /// How many rows a table has.
    Rows { table: String, left: i64, right: i64 },
    /// What is in a table's rows, or how often a row repeats.
    Content { table: String },
}

/// Open a database only to read it.
fn open_to_read(path: &Path) -> Result<Connection> {
    // A file that is not there is the disk's word, in the system's own
    // terms, told before SQLite is asked.
    std::fs::metadata(path).map_err(|e| refused(Step::OpenToRead, path, e))?;
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    Ok(conn)
}

/// Write a consistent copy of the database at `path` to `to`, replacing a
/// half-made one an earlier attempt left there. What is still only in the
/// write-ahead log is in the copy, and the database's writers never wait.
/// Neither checked nor flushed yet: see [`check`] and [`place_copy`].
pub fn copy(path: &Path, to: &Path) -> Result<()> {
    let _ = std::fs::remove_file(to);
    open_to_read(path)?.execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
    Ok(())
}

/// Whether the database at `path` holds together.
pub fn check(path: &Path, depth: Depth) -> Result<()> {
    let pragma = match depth {
        Depth::Quick => "PRAGMA quick_check(1)",
        Depth::Full => "PRAGMA integrity_check(1)",
    };
    let conn = open_to_read(path)?;
    let mut said = conn.prepare(pragma)?;
    let mut rows = said.query([])?;
    let first = match rows.next()? {
        Some(row) => Some(row.get::<_, String>(0)?),
        None => None,
    };
    verdict(first.as_deref())
}

/// What the first line of SQLite's own check means, whoever ran it: "ok" is
/// sound, anything else is damage.
pub fn verdict(first: Option<&str>) -> Result<()> {
    match first {
        Some("ok") => Ok(()),
        Some(said) => Err(Error::Damaged { detail: said.to_string() }),
        None => Err(Error::Damaged { detail: "the check said nothing".into() }),
    }
}

/// Where the databases at `left` and `right` first differ, or none: the
/// schema's number, the schema, then every table whole — each value with its
/// type, byte for byte, and each row as often as it is there.
pub fn compare(left: &Path, right: &Path) -> Result<Option<Difference>> {
    std::fs::metadata(right).map_err(|e| refused(Step::OpenToRead, right, e))?;
    let conn = open_to_read(left)?;
    // Attached to a connection that only reads, it is only read too.
    conn.execute("ATTACH ?1 AS other", [right.to_string_lossy()])?;
    // One state of each, however long this takes.
    conn.execute_batch("BEGIN")?;

    let number = |of: &str| conn.query_row(&format!("PRAGMA {of}.user_version"), [], |row| row.get::<_, i64>(0));
    let (ours, theirs) = (number("main")?, number("other")?);
    if ours != theirs {
        return Ok(Some(Difference::SchemaNumber { left: ours, right: theirs }));
    }

    let (ours, theirs) = (declared(&conn, "main")?, declared(&conn, "other")?);
    if ours != theirs {
        let strange = ours.iter().find(|entry| !theirs.contains(entry)).or_else(|| theirs.iter().find(|entry| !ours.contains(entry)));
        return Ok(Some(Difference::Schema { name: strange.map(|entry| entry.name.clone()).unwrap_or_default() }));
    }

    for table in ours.iter().filter(|entry| entry.holds_rows) {
        let count = |of: &str| conn.query_row(&format!("SELECT count(*) FROM {of}.{}", quoted(&table.name)), [], |row| row.get::<_, i64>(0));
        let (left, right) = (count("main")?, count("other")?);
        if left != right {
            return Ok(Some(Difference::Rows { table: table.name.clone(), left, right }));
        }
        let ours = rows_of(&conn, "main", &table.name)?;
        let theirs = rows_of(&conn, "other", &table.name)?;
        for (these, those) in [(&ours, &theirs), (&theirs, &ours)] {
            if conn.prepare(&format!("{these} EXCEPT {those}"))?.exists([])? {
                return Ok(Some(Difference::Content { table: table.name.clone() }));
            }
        }
    }
    Ok(None)
}

/// One entry of a database's schema.
#[derive(PartialEq)]
struct Declared {
    kind: String,
    name: String,
    table: String,
    sql: Option<String>,
    /// A table with rows of its own. A virtual one has none: what it holds
    /// is in the tables it keeps beside it, compared as any other.
    holds_rows: bool,
}

fn declared(conn: &Connection, of: &str) -> Result<Vec<Declared>> {
    let mut entries = conn.prepare(&format!("SELECT type, name, tbl_name, sql, type = 'table' AND rootpage <> 0 FROM {of}.sqlite_schema ORDER BY type, name"))?;
    let entries = entries.query_map([], |row| Ok(Declared { kind: row.get(0)?, name: row.get(1)?, table: row.get(2)?, sql: row.get(3)?, holds_rows: row.get(4)? }))?;
    Ok(entries.collect::<rusqlite::Result<_>>()?)
}

/// The query of a table's rows as they are compared. Every value goes with
/// its type, since 1 and 1.0 compare equal; as bytes, whatever collation its
/// column has, since 'a' and 'A' can too; and every row with how often it is
/// there, since EXCEPT sees a repeated row once.
fn rows_of(conn: &Connection, of: &str, table: &str) -> Result<String> {
    let mut columns = conn.prepare("SELECT name FROM pragma_table_info(?1, ?2)")?;
    let columns = columns.query_map([table, of], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let values: Vec<String> = columns.iter().map(|name| quoted(name)).map(|name| format!("typeof({name}), {name} COLLATE BINARY")).collect();
    let places: Vec<String> = (1..=columns.len() * 2).map(|place| place.to_string()).collect();
    Ok(format!("SELECT {}, count(*) FROM {of}.{} GROUP BY {}", values.join(", "), quoted(table), places.join(", ")))
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Give a checked copy its name: on the disk first, and refused when
/// anything stands under that name. A copy refused is removed.
pub fn place_copy(built: &Path, name: &Path) -> Result<()> {
    keepdeck_fs::place_new(built, name).map_err(|e| {
        let _ = std::fs::remove_file(built);
        refused(Step::PlaceCopy, name, e)
    })
}

/// The bytes this process may still write on the disk `path` is on. What the
/// system would free up by itself when asked for more is not in it.
pub fn free_space(path: &Path) -> Result<u64> {
    // Not `statvfs`: macOS counts its blocks in 32 bits.
    let disk = rustix::fs::statfs(path).map_err(|e| refused(Step::FreeSpace, path, e))?;
    Ok(disk.f_bavail.saturating_mul(disk.f_bsize as u64))
}

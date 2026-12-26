//! What can go wrong, as CODES the boards and the page act on — never a
//! sentence they would have to parse. The split that matters: whether a
//! write may be tried again, and whether the database itself is in doubt.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "code")]
#[ts(export, export_to = "tasks/")]
pub enum StoreError {
    /// Tasks are off — turn them on first.
    Off,
    /// Another opener holds the database (a DB browser, a backup tool):
    /// try again.
    Busy,
    /// No room on the disk: try again once there is.
    DiskFull,
    /// The disk refused (permissions, a vanished folder) at `step`: try
    /// again. The detail is the world's words — the path, the system's
    /// error.
    Io { step: DiskStep, detail: String },
    /// The change does not fit what is stored — a repeated number, a
    /// counter that would go back. Not tried again as it is. The detail is
    /// the store's diagnostic, for a report.
    Constraint { detail: String },
    /// The change was computed against another state of a board.
    Conflict {
        board: String,
        #[ts(type = "number")]
        rev: i64,
    },
    /// One board's rows break the store's own invariants (a task with no
    /// current address): that board is not read. The database is sound —
    /// every other board reads and writes on.
    Inconsistent { board: String, detail: String },
    /// The database is damaged. Nothing is written until the person
    /// restores it.
    Corrupt { detail: String },
    /// The database file is gone though earlier data is still beside it,
    /// `left`: nothing is created over it in silence — the person restores
    /// a backup or starts empty.
    Missing { left: LeftBehind },
    /// A newer build wrote this database (a migration this build does not
    /// know); this one neither reads nor writes it.
    SchemaTooNew { migration: String },
    /// The request breaks the store's own rules (an unsafe name, a board
    /// that does not exist): a bug, never the disk. The detail is the
    /// store's diagnostic, for a report.
    Invalid { detail: String },
    /// Only a database that cannot be used is replaced: this one can be, or
    /// a newer build wrote it.
    NotReplaceable,
    /// No backup taken at `at` passes its check now: rotated out, or
    /// damaged since it was listed.
    NoSuchBackup {
        #[ts(type = "number")]
        at: i64,
    },
    /// A step of the schema this build carries failed on this database:
    /// the step's own fault, not the disk's — not tried again as it is.
    /// The copy taken before it is beside the database.
    MigrationFailed { migration: String, detail: String },
    /// The workspace is gone. It takes no more writes.
    Forgotten,
    /// A team writing or receiving work is gone. The board must check the
    /// pending intents against the current teams before writing again.
    StaleTeams,
    /// The call was made for a file since replaced (a restore, a start
    /// over): refused on entry, nothing done. The file now is of
    /// `generation`.
    Stale {
        #[ts(type = "number")]
        generation: u64,
    },
}

/// What the store was doing on the disk when the disk refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum DiskStep {
    /// Reading or writing the database file itself.
    Database,
    /// Making a folder: the store's root, its backups'.
    MakeFolder,
    /// Reading a folder's entries.
    ReadFolder,
    /// Opening a database file only to read it: the one a backup is taken
    /// of, a copy being checked.
    OpenToRead,
    /// Copying a database file: a backup taken, a restore staged.
    CopyFile,
    /// Moving the database aside before another takes its place.
    MoveAside,
    /// Putting a restored database in place.
    PlaceRestored,
    /// Putting a checked copy in place: a backup, or the copy taken before
    /// a schema step.
    PlaceCopy,
    /// Removing a backup past the count kept.
    RemoveBackup,
}

/// What a missing database left beside it — what says it was there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum LeftBehind {
    /// Its backups, `count` of them.
    Backups {
        #[ts(type = "number")]
        count: usize,
    },
    /// A copy taken before a schema step.
    CopyBeforeStep,
    /// A copy of it set aside.
    SetAside,
}

impl StoreError {
    /// Whether the database is in doubt: from here on the store is read-only
    /// and takes no backups.
    pub fn is_damage(&self) -> bool {
        matches!(self, StoreError::Corrupt { .. })
    }
}


impl From<diesel::result::Error> for StoreError {
    fn from(error: diesel::result::Error) -> Self {
        use diesel::result::{DatabaseErrorKind as K, Error as E};
        match error {
            E::DatabaseError(K::UniqueViolation | K::ForeignKeyViolation | K::NotNullViolation | K::CheckViolation, info) => {
                StoreError::Constraint { detail: info.message().to_string() }
            }
            E::DatabaseError(_, info) => classify(info.message()),
            E::NotFound => StoreError::Invalid { detail: "not found".into() },
            // A row or a value this build cannot map: a bug, never the disk.
            e @ (E::DeserializationError(_) | E::SerializationError(_) | E::QueryBuilderError(_)) => {
                StoreError::Invalid { detail: e.to_string() }
            }
            other => classify(&other.to_string()),
        }
    }
}

impl From<diesel::ConnectionError> for StoreError {
    fn from(error: diesel::ConnectionError) -> Self {
        classify(&error.to_string())
    }
}

/// What the shared copy and restore of a database answer, as the boards and
/// the page know it.
impl From<keepdeck_sqlite::Error> for StoreError {
    fn from(error: keepdeck_sqlite::Error) -> Self {
        use keepdeck_sqlite::{Error as E, Step};
        match error {
            E::Busy => StoreError::Busy,
            E::DiskFull => StoreError::DiskFull,
            E::Damaged { detail } | E::NotADatabase { detail } => StoreError::Corrupt { detail },
            E::Refused { step, path, detail } => StoreError::Io {
                step: match step {
                    Step::OpenToRead => DiskStep::OpenToRead,
                    Step::CopyFile => DiskStep::CopyFile,
                    Step::PlaceCopy => DiskStep::PlaceCopy,
                    Step::MoveAside => DiskStep::MoveAside,
                    Step::PlaceRestored => DiskStep::PlaceRestored,
                    // The boards never ask.
                    Step::FreeSpace => DiskStep::Database,
                },
                detail: placed(&path, detail),
            },
            E::Io { detail } => StoreError::Io { step: DiskStep::Database, detail },
            E::Other { detail } => StoreError::Invalid { detail },
        }
    }
}

/// SQLite says what went wrong in words that do not change between
/// releases (`sqlite3_errstr`); Diesel hands them over as text (not the
/// extended code), so the class is read from them — the one place that
/// does. Only what the disk or another opener caused is worth trying
/// again; anything else — a statement SQLite refuses as written, a
/// message nobody listed — is `Invalid`, never retried as if it might pass.
pub(crate) fn classify(message: &str) -> StoreError {
    let m = message.to_ascii_lowercase();
    let detail = message.to_string();
    let any = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if any(&["database disk image is malformed", "file is not a database", "not a database"]) {
        StoreError::Corrupt { detail }
    } else if any(&["database is locked", "database table is locked"]) {
        StoreError::Busy
    } else if any(&["database or disk is full", "disk is full"]) {
        StoreError::DiskFull
    } else if any(&["disk i/o error", "unable to open database file", "attempt to write a readonly database", "readonly database"]) {
        StoreError::Io { step: DiskStep::Database, detail }
    } else if any(&["constraint failed", "datatype mismatch"]) {
        StoreError::Constraint { detail }
    } else {
        StoreError::Invalid { detail }
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// The disk's refusal at `step` on `path`: its words, the path's and the
/// system's, as data.
pub(crate) fn refused(step: DiskStep, path: &std::path::Path, error: &std::io::Error) -> StoreError {
    StoreError::Io { step, detail: placed(path, error) }
}

/// The words of a refusal: the path's first, then the system's.
fn placed(path: &std::path::Path, words: impl std::fmt::Display) -> String {
    format!("{}: {words}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_shared_copy_and_restore_answer_keeps_the_boards_own_codes() {
        use keepdeck_sqlite::{Error as E, Step};
        let words = || "words".to_string();
        let refused = |step| E::Refused { step, path: "/boards/tasks.db".into(), detail: words() };
        let at = |step| StoreError::Io { step, detail: "/boards/tasks.db: words".into() };
        let table = [
            (E::Busy, StoreError::Busy),
            (E::DiskFull, StoreError::DiskFull),
            (E::Damaged { detail: words() }, StoreError::Corrupt { detail: words() }),
            (E::NotADatabase { detail: words() }, StoreError::Corrupt { detail: words() }),
            (E::Io { detail: words() }, StoreError::Io { step: DiskStep::Database, detail: words() }),
            (E::Other { detail: words() }, StoreError::Invalid { detail: words() }),
            (refused(Step::OpenToRead), at(DiskStep::OpenToRead)),
            (refused(Step::CopyFile), at(DiskStep::CopyFile)),
            (refused(Step::PlaceCopy), at(DiskStep::PlaceCopy)),
            (refused(Step::MoveAside), at(DiskStep::MoveAside)),
            (refused(Step::PlaceRestored), at(DiskStep::PlaceRestored)),
        ];
        for (theirs, ours) in table {
            assert_eq!(StoreError::from(theirs), ours);
        }
    }

    #[test]
    fn sqlite_words_map_to_what_the_owner_does_next() {
        let table: &[(&str, StoreError)] = &[
            ("database disk image is malformed", StoreError::Corrupt { detail: "database disk image is malformed".into() }),
            ("file is not a database", StoreError::Corrupt { detail: "file is not a database".into() }),
            ("database is locked", StoreError::Busy),
            ("database table is locked", StoreError::Busy),
            ("database or disk is full", StoreError::DiskFull),
            ("disk I/O error", StoreError::Io { step: DiskStep::Database, detail: "disk I/O error".into() }),
            ("unable to open database file", StoreError::Io { step: DiskStep::Database, detail: "unable to open database file".into() }),
            ("attempt to write a readonly database", StoreError::Io { step: DiskStep::Database, detail: "attempt to write a readonly database".into() }),
            ("datatype mismatch", StoreError::Constraint { detail: "datatype mismatch".into() }),
            ("ROWID constraint failed", StoreError::Constraint { detail: "ROWID constraint failed".into() }),
            // Permanent: tried again they fail the same way.
            ("too many SQL variables", StoreError::Invalid { detail: "too many SQL variables".into() }),
            ("string or blob too big", StoreError::Invalid { detail: "string or blob too big".into() }),
            ("no such table: tasks", StoreError::Invalid { detail: "no such table: tasks".into() }),
            ("no such column: busy_flag", StoreError::Invalid { detail: "no such column: busy_flag".into() }),
        ];
        for (message, expected) in table {
            assert_eq!(&classify(message), expected, "{message}");
        }
    }
}

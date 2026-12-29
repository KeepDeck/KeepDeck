use crate::domain::storage::{Growth, DEFAULT_LIMITS};
use keepdeck_discussions_api::{Operation, StorageLimits};
use rusqlite::{params, Result, Transaction};

// Use the same expression for the one-time backfill and all subsequent
// deltas. Count base rows, never the joins in anchored_drafts. octet_length
// counts UTF-8 bytes even after an embedded zero. Reserve the longest status
// at insertion so acknowledging a notice can never consume more quota.
const REVIEW: &str = "JOIN reviews r ON r.uid=t.review";
const BATCH: &str = "JOIN publications p ON p.id=t.publication JOIN reviews r ON r.uid=p.review";
const TABLES: &[(&str, &str, &str)] = &[
    ("reviews", "uid workspace source", ""),
    ("rounds", "review presentation git_source", REVIEW),
    ("messages", "id review thread author", REVIEW),
    (
        "revisions",
        "message body request_key",
        "JOIN messages m ON m.id=t.message JOIN reviews r ON r.uid=m.review",
    ),
    ("anchors", "review thread payload", REVIEW),
    ("review_counters", "workspace", ""),
    ("public_reviews", "review workspace", ""),
    ("publications", "id review author request_key", REVIEW),
    ("published_versions", "publication message", BATCH),
    ("notices", "id publication recipient status", BATCH),
];

fn charge(columns: &str, row: &str) -> String {
    let mut expression = String::from("128");
    for column in columns.split_whitespace() {
        if column == "status" {
            expression.push_str(" + octet_length('delivered')");
        } else {
            expression.push_str(&format!(" + coalesce(octet_length({row}.{column}),0)"));
        }
    }
    expression
}

pub(super) fn install(tx: &Transaction<'_>, migrate: bool) -> Result<()> {
    if migrate {
        tx.execute_batch(
            "CREATE TABLE storage_policy (
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                version INTEGER NOT NULL CHECK(version>0),
                workspace_mib INTEGER NOT NULL CHECK(workspace_mib>0),
                profile_mib INTEGER NOT NULL CHECK(profile_mib>0),
                used INTEGER NOT NULL CHECK(used>=0)
             ) STRICT;
             CREATE TABLE workspace_usage (
                workspace TEXT PRIMARY KEY,
                used INTEGER NOT NULL CHECK(used>=0)
             ) STRICT;
             PRAGMA user_version=5;",
        )?;
        tx.execute(
            "INSERT INTO storage_policy VALUES(1,1,?1,?2,0)",
            params![DEFAULT_LIMITS.workspace_mib, DEFAULT_LIMITS.profile_mib],
        )?;
    }

    // One operation owns exactly one workspace. Connection-local triggers
    // accumulate its delta even when cascading deletes already removed the
    // parent rows. The accumulator rolls back with the transaction.
    tx.execute_batch(
        "CREATE TEMP TABLE byte_delta(value INTEGER NOT NULL) STRICT;
                      INSERT INTO byte_delta VALUES(0);",
    )?;
    for &(table, columns, join) in TABLES {
        if migrate {
            let workspace = if join.is_empty() {
                "t.workspace"
            } else {
                "r.workspace"
            };
            let size = charge(columns, "t");
            tx.execute_batch(&format!(
                "INSERT INTO workspace_usage
                 SELECT {workspace},sum({size}) FROM {table} t {join} GROUP BY {workspace}
                 ON CONFLICT(workspace) DO UPDATE SET used=used+excluded.used;"
            ))?;
        }
        let new = charge(columns, "NEW");
        let old = charge(columns, "OLD");
        tx.execute_batch(&format!(
            "CREATE TEMP TRIGGER add_{table} AFTER INSERT ON main.{table} BEGIN
                UPDATE byte_delta SET value=value+({new}); END;
             CREATE TEMP TRIGGER remove_{table} AFTER DELETE ON main.{table} BEGIN
                UPDATE byte_delta SET value=value-({old}); END;
             CREATE TEMP TRIGGER change_{table} AFTER UPDATE ON main.{table} BEGIN
                UPDATE byte_delta SET value=value+({new})-({old}); END;"
        ))?;
    }
    if migrate {
        tx.execute(
            "UPDATE storage_policy SET used=(SELECT coalesce(sum(used),0) FROM workspace_usage)",
            [],
        )?;
    }
    Ok(())
}

fn count(row: &rusqlite::Row<'_>, index: usize) -> Result<u64> {
    let n: i64 = row.get(index)?;
    u64::try_from(n).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, n))
}

pub(super) fn measure(tx: &Transaction<'_>, op: &Operation) -> Result<Option<Growth>> {
    let delta: i64 = tx.query_row("SELECT value FROM byte_delta", [], |row| row.get(0))?;
    if delta == 0 {
        return Ok(None);
    }
    let workspace = match op {
        Operation::Draft { target, .. } => &target.resource.workspace,
        Operation::ForgetWorkspace { workspace } => workspace,
    };
    tx.execute("UPDATE byte_delta SET value=0", [])?;
    tx.execute(
        "INSERT OR IGNORE INTO workspace_usage VALUES(?1,0)",
        [workspace],
    )?;
    let used = tx.query_row(
        "UPDATE workspace_usage SET used=used+?2 WHERE workspace=?1 RETURNING used",
        params![workspace, delta],
        |row| count(row, 0),
    )?;
    if used == 0 {
        tx.execute(
            "DELETE FROM workspace_usage WHERE workspace=?1",
            [workspace],
        )?;
    }
    let growth = tx.query_row(
        "UPDATE storage_policy SET used=used+?1 WHERE singleton=1
         RETURNING used,workspace_mib,profile_mib",
        [delta],
        |row| {
            Ok(Growth {
                workspace: used,
                profile: count(row, 0)?,
                limits: StorageLimits {
                    workspace_mib: row.get(1)?,
                    profile_mib: row.get(2)?,
                },
            })
        },
    )?;
    Ok((delta > 0).then_some(growth))
}

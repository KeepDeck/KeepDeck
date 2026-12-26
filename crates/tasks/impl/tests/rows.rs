//! What a person's database keeps, row by row: opened and closed by this
//! build every row of every table is the one it was, and an act writes the
//! rows of the tasks it is about and no other's. Driven through the
//! registry's own doors, as the app does, on a small board in a real file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use keepdeck_tasks::domain::machine::Intent;
use keepdeck_tasks::domain::model::Actor;
use keepdeck_tasks::infrastructure::base::{Base, Claim, ClaimRefusal, Claimed, Fence};
use keepdeck_tasks::infrastructure::board::doors::Asked;
use keepdeck_tasks::infrastructure::board::hub::{Channel, Hub};
use keepdeck_tasks::infrastructure::board::publisher::Published;
use keepdeck_tasks::infrastructure::board::registry::{Registry, WorkspaceFacts, Workspaces};
use serde_json::{json, Value};
use tokio::sync::watch;

/// The one claim of a run, whose end its receiver hears: it goes once the
/// database has closed.
struct Run(Mutex<Option<watch::Sender<()>>>);

impl Claim for Run {
    fn claim(&self, _: &Path) -> Result<Claimed, ClaimRefusal> {
        Ok(Box::new(self.0.lock().unwrap().take().expect("claimed once")))
    }
}

struct Open;

impl Fence for Open {
    fn admits(&self, _: &str, _: Option<&str>) -> bool {
        true
    }
}

/// Every workspace with both teams of these boards.
struct Teams(watch::Sender<WorkspaceFacts>);

impl Workspaces for Teams {
    fn follow(&self, _: &str) -> watch::Receiver<WorkspaceFacts> {
        self.0.subscribe()
    }
}

struct Page;

impl Channel for Page {
    fn send(&self, _: Published) {}
}

/// One run of the app: the boards opened, each of `ops` asked of its
/// workspace by the person and saved, everything let go.
/// `name` is this run's own, as each start of the app has: the store knows a
/// request sent again by it. `at` is when it asks.
async fn run(root: &Path, name: &str, at: i64, ops: &[(&str, Value)]) {
    let (open, mut closed) = watch::channel(());
    let hub = Arc::new(Hub::default());
    hub.subscribe(Arc::new(Page));
    let teams = BTreeSet::from(["team-1".to_string(), "team-2".to_string()]);
    let teams = Teams(watch::Sender::new(WorkspaceFacts { teams: Some(teams), forgotten: false }));
    let registry = Registry::new(Base::new(root, Arc::new(Run(Mutex::new(Some(open))))), name, Arc::new(Open), hub, Arc::new(teams));
    registry.enable().await.unwrap();
    for ws in ["ws-1", "ws-2"] {
        registry.open(ws).await.unwrap();
    }
    for (ws, op) in ops {
        let asked = Intent { actor: Actor::User, closing: false, roster: vec![], op: serde_json::from_value(op.clone()).unwrap(), guard: None, at };
        let answer = registry.intend(ws, asked).await;
        assert!(matches!(answer, Asked::Applied { unsaved: None, .. }), "{op}: {answer:?}");
    }
    drop(registry);
    assert!(closed.changed().await.is_err(), "the database closed");
}

fn change(id: &str, change: Value) -> Value {
    json!({ "kind": "change", "id": id, "changes": [change] })
}

fn create(uid: &str, rest: Value) -> Value {
    let mut task = json!({ "teamId": "team-1", "title": format!("Title of {uid}"), "body": "Brief" });
    task.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
    json!({ "kind": "create", "uid": uid, "task": task })
}

/// The board of `ws-1`, each task's uid its name here:
///
/// - `goal` (task-1), `stage` (task-2) under it, `step` (task-3) under that,
///   and `beside` (task-4) under `goal`, which waits on `step`;
/// - `alone` (task-5), which `beside` waits on, with something in every
///   table; `later` (task-6), which waits on `step` and on `alone`.
///
/// The board of `ws-2`: `other`, and `under` it. What today's rules no longer
/// write is put in by hand: `goal` stored as an epic, `other` waiting on its
/// own subtask, a key `other` had on another board.
async fn seeded(root: &Path) {
    let one = [
        create("goal", json!({})),
        create("stage", json!({ "parent": "task-1" })),
        create("step", json!({ "parent": "task-2" })),
        create("beside", json!({ "parent": "task-1", "blockedBy": ["task-3"] })),
        create("alone", json!({ "labels": ["storage"], "artifacts": ["notes"] })),
        create("later", json!({ "blockedBy": ["task-3", "task-5"] })),
        change("task-4", json!({ "kind": "addBlocker", "id": "task-5" })),
        change("task-5", json!({ "kind": "body", "to": "Second brief" })),
        change("task-5", json!({ "kind": "comment", "body": "A comment" })),
    ];
    let two = [create("other", json!({})), create("under", json!({ "parent": "task-1" }))];
    let ops: Vec<_> = one.into_iter().map(|op| ("ws-1", op)).chain(two.into_iter().map(|op| ("ws-2", op))).collect();
    run(root, "seeding", 1_000, &ops).await;
    let mut conn = SqliteConnection::establish(&root.join("tasks.db").to_string_lossy()).unwrap();
    conn.batch_execute(
        "UPDATE tasks SET kind = 'epic' WHERE uid = 'goal';
         INSERT INTO relations VALUES ('blocks', 'under', 'other', 1000, NULL);
         INSERT INTO task_keys VALUES ('gone', 'task-9', 'other', 0);",
    )
    .unwrap();
}

/// Every row of every table: under its table and its key, its columns. The
/// search index's own pages are left out, written anew by any write; its
/// texts are there. SQLite's statistics for its planner are no board's.
/// Each table must have some: one added later is to be seeded too.
type Rows = BTreeMap<(String, String), BTreeMap<String, String>>;

fn rows(root: &Path) -> Rows {
    #[derive(QueryableByName)]
    struct Text {
        #[diesel(sql_type = diesel::sql_types::Text)]
        text: String,
    }
    let mut conn = SqliteConnection::establish(&root.join("tasks.db").to_string_lossy()).unwrap();
    let mut texts = |sql: String| -> Vec<String> { diesel::sql_query(sql).load::<Text>(&mut conn).unwrap().into_iter().map(|row| row.text).collect() };
    let tables = texts(
        "SELECT name AS text FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
         AND name NOT IN ('search', 'search_data', 'search_idx', 'search_config')"
            .into(),
    );
    let mut rows = Rows::new();
    for table in tables {
        let quoted = |names: &[String]| names.iter().map(|name| format!("'{name}', quote(\"{name}\")")).collect::<Vec<_>>().join(", ");
        let columns = quoted(&texts(format!("SELECT name AS text FROM pragma_table_info('{table}')")));
        let key = quoted(&texts(format!("SELECT name AS text FROM pragma_table_info('{table}') WHERE pk > 0 ORDER BY pk")));
        assert!(!key.is_empty(), "{table} has a key");
        let pairs = texts(format!("SELECT json_array(json_object({key}), json_object({columns})) AS text FROM \"{table}\""));
        assert!(!pairs.is_empty(), "{table} has rows to compare");
        for pair in pairs {
            let (key, columns): (Value, BTreeMap<String, String>) = serde_json::from_str(&pair).unwrap();
            assert!(rows.insert((table.clone(), key.to_string()), columns).is_none(), "{table} {key} is there once");
        }
    }
    rows
}

/// What differs between two readings, a line for each row: its table, whose
/// it is, and the columns that changed, or that the row is new or gone.
fn differing(before: &Rows, after: &Rows) -> Vec<String> {
    let texts_of: BTreeMap<&str, &str> = after.iter().filter(|((table, _), _)| table == "fts_docs").map(|(_, row)| (row["doc"].as_str(), row["uid"].as_str())).collect();
    let line = |table: &str, row: &BTreeMap<String, String>, what: String| {
        let whose: Vec<&str> = match table {
            "boards" => vec![&row["workspace"]],
            "requests" => vec![],
            "search_content" | "search_docsize" => vec![texts_of[row["id"].as_str()]],
            "relations" => vec![&row["kind"], &row["from_uid"], &row["to_uid"]],
            "task_log" => vec![&row["uid"], &row["field"]],
            _ => vec![&row["uid"]],
        };
        format!("{table} {}: {what}", whose.join(" ")).replace('\'', "").replace(" :", ":")
    };
    let mut lines = Vec::new();
    for ((table, key), row) in before {
        match after.get(&(table.clone(), key.clone())) {
            None => lines.push(line(table, row, "gone".into())),
            Some(now) if now != row => {
                let changed: Vec<&str> = row.keys().filter(|name| row[*name] != now[*name]).map(String::as_str).collect();
                lines.push(line(table, row, changed.join(" ")));
            }
            Some(_) => {}
        }
    }
    lines.extend(after.iter().filter(|(at, _)| !before.contains_key(*at)).map(|((table, _), row)| line(table, row, "new".into())));
    lines.sort();
    lines
}

/// The rows of tasks one act of the person writes, on the board as it was
/// seeded. Beside them it writes the board's own row and the request's.
async fn written_by(op: Value) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    seeded(dir.path()).await;
    let before = rows(dir.path());
    run(dir.path(), "acting", 2_000, &[("ws-1", op)]).await;
    let mut lines = differing(&before, &rows(dir.path()));
    for own in ["boards ws-1: receipt rev", "requests: new"] {
        assert_eq!(lines.iter().filter(|line| *line == own).count(), 1, "{own} in {lines:?}");
    }
    lines.retain(|line| !["boards ws-1: receipt rev", "requests: new"].contains(&line.as_str()));
    lines
}

#[tokio::test]
async fn opened_and_closed_every_row_of_every_table_is_the_one_it_was() {
    let dir = tempfile::tempdir().unwrap();
    seeded(dir.path()).await;
    let before = rows(dir.path());
    run(dir.path(), "opening", 2_000, &[]).await;
    assert_eq!(rows(dir.path()), before);
}

#[tokio::test]
async fn a_change_to_one_task_writes_only_its_rows() {
    let changes: [(Value, &[&str]); 6] = [
        (
            json!({ "kind": "comment", "body": "Another" }),
            &["fts_docs alone: new", "search_content alone: new", "search_docsize alone: new", "task_comments alone: new", "tasks alone: rev updated"],
        ),
        (
            json!({ "kind": "title", "to": "Renamed" }),
            &["search_content alone: c0", "search_docsize alone: sz", "task_log alone title: new", "tasks alone: rev title updated"],
        ),
        (
            json!({ "kind": "body", "to": "Third brief" }),
            &["search_content alone: c0", "task_briefs alone: new", "task_log alone body: new", "tasks alone: body body_v rev updated"],
        ),
        (json!({ "kind": "priority", "to": "high" }), &["task_log alone priority: new", "tasks alone: priority rev updated"]),
        (json!({ "kind": "addLabel", "label": "ui" }), &["task_labels alone: new", "task_log alone labels: new", "tasks alone: rev updated"]),
        (json!({ "kind": "status", "to": "backlog" }), &["task_log alone status: new", "tasks alone: rev status updated"]),
    ];
    for (one, rows) in changes {
        assert_eq!(written_by(change("task-5", one.clone())).await, rows, "{one}");
    }
}

#[tokio::test]
async fn a_start_under_parents_not_begun_writes_the_task_and_its_parents_and_their_logs() {
    assert_eq!(
        written_by(change("task-3", json!({ "kind": "status", "to": "in-progress" }))).await,
        [
            "task_log goal status: new",
            "task_log stage status: new",
            "task_log step status: new",
            "tasks goal: rev status updated",
            "tasks stage: rev status updated",
            "tasks step: rev status updated",
        ]
    );
}

#[tokio::test]
async fn a_linked_task_handed_over_writes_the_ones_that_move_and_the_one_that_loses_a_link() {
    let op = json!({
        "kind": "transfer",
        "id": "task-1",
        "teams": { "from": { "id": "team-1", "name": "one" }, "to": { "id": "team-2", "name": "two" } },
        "agreed": { "blockers": [{ "member": "task-4", "other": "task-5" }], "dependants": [{ "member": "task-3", "other": "task-6" }] },
    });
    // `alone`, which only held one of them, is written nothing; the link of
    // `beside` to `step`, which go together, stays. `later` was not worked
    // on: when it was last updated stays too.
    assert_eq!(
        written_by(op).await,
        [
            "relations blocks alone beside: gone",
            "relations blocks step later: gone",
            "task_log beside blockedBy: new",
            "task_log beside transferred: new",
            "task_log goal transferred: new",
            "task_log later blockedBy: new",
            "task_log stage transferred: new",
            "task_log step transferred: new",
            "tasks beside: rev team_id updated",
            "tasks goal: rev team_id updated",
            "tasks later: rev",
            "tasks stage: rev team_id updated",
            "tasks step: rev team_id updated",
        ]
    );
}

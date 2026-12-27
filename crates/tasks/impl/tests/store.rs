//! The store's guarantees, one test each: a change lands whole or not at
//! all, is never applied twice, never takes a number back, never rewrites
//! history; a damaged database writes nothing; a backup is verified before
//! it counts; a schema step is one step for every board.

use std::path::Path;

use keepdeck_tasks::infrastructure::store::*;

fn task(uid: &str, key: &str) -> StoredTask {
    StoredTask {
        uid: uid.into(),
        key: key.into(),
        old_keys: vec![],
        team_id: Some("team-1".into()),
        assignment_v: 0,
        title: format!("Task {key}"),
        body: format!("Brief of {key}"),
        body_v: 1,
        kind: "task".into(),
        status: "todo".into(),
        priority: "normal".into(),
        assignee: None,
        author: "lead".into(),
        author_team_id: None,
        created: 1_000,
        updated: 1_000,
        rev: 0,
        labels: vec![],
        artifacts: vec![],
        comments: vec![],
        log: vec![],
        briefs: vec![],
        created_rev: 0,
        comment_revs: vec![],
        log_revs: vec![],
    }
}

fn board(id: &str, ws: Option<&str>, tasks: Vec<StoredTask>) -> StoredBoard {
    StoredBoard { board: id.into(), workspace: ws.map(Into::into), next_id: tasks.len() as i64 + 1, rev: 0, receipt: None, tasks, relations: vec![] }
}

fn write_of(t: &StoredTask, pos: i64) -> TaskWrite {
    TaskWrite {
        uid: t.uid.clone(),
        board_pos: pos,
        team_id: t.team_id.clone(),
        assignment_v: t.assignment_v,
        title: t.title.clone(),
        body: t.body.clone(),
        body_v: t.body_v,
        kind: t.kind.clone(),
        status: t.status.clone(),
        priority: t.priority.clone(),
        assignee: t.assignee.clone(),
        author: t.author.clone(),
        author_team_id: t.author_team_id.clone(),
        created: t.created,
        updated: t.updated,
        key: None,
        labels: None,
        artifacts: None,
        comments: vec![],
        log: vec![],
        briefs: vec![],
    }
}

fn change(id: &str, board: BoardChange) -> ChangeSet {
    ChangeSet { request_id: id.into(), board }
}

/// The workspace board `bN` is in these tests: `ws-N`.
fn ws_of(board: &str) -> String {
    format!("ws-{}", board.trim_start_matches('b'))
}

/// Board `bN` read the way every reader reads a board: by its workspace.
fn read(store: &mut Store, board: &str) -> Result<Option<StoredBoard>> {
    let read = store.load_workspace(&ws_of(board))?;
    assert!(read.as_ref().is_none_or(|b| b.board == board), "{} holds {board}", ws_of(board));
    Ok(read)
}

/// Board `bN`, which is there.
fn held(store: &mut Store, board: &str) -> StoredBoard {
    read(store, board).unwrap().expect("the board is there")
}

/// A change to board `bN`.
fn board_change(board: &str, expected_rev: i64, next_id: i64, tasks: Vec<TaskWrite>) -> BoardChange {
    BoardChange {
        board: board.into(),
        workspace: ws_of(board),
        expected_rev,
        next_id,
        tasks,
        removed: vec![],
        relations_put: vec![],
        relations_removed: vec![],
    }
}

/// A store holding one board `b1` of workspace `ws-1` with task-1 and
/// task-2, written by the change that made them (request `seed`): the
/// board stands at rev 1.
fn active_store(root: &Path) -> Store {
    let mut store = Store::open(root).unwrap();
    seed(&mut store, &[board("b1", Some("ws-1"), vec![task("u1", "task-1"), task("u2", "task-2")])]);
    store
}

/// `boards` written into `store` the way any change is, each new board in
/// its own: its tasks in order under their keys, its links, its counter.
fn seed(store: &mut Store, boards: &[StoredBoard]) {
    for (n, b) in boards.iter().enumerate() {
        let tasks = b
            .tasks
            .iter()
            .enumerate()
            .map(|(pos, t)| TaskWrite {
                key: Some(t.key.clone()),
                labels: Some(t.labels.clone()),
                artifacts: Some(t.artifacts.clone()),
                comments: t.comments.clone(),
                log: t.log.clone(),
                briefs: t.briefs.clone(),
                ..write_of(t, pos as i64)
            })
            .collect();
        let mut made = board_change(&b.board, 0, b.next_id, tasks);
        made.workspace = b.workspace.clone().expect("a seeded board is a workspace's");
        made.relations_put = b.relations.clone();
        store.apply(&change(&format!("seed-{n}"), made)).unwrap();
    }
}

/// What the ticker does: decide under the lock, copy outside it, record.
fn backup_if_due(store: &mut Store, now_ms: i64) -> Result<Option<backup::Backup>> {
    let Some(job) = store.backup_due(now_ms)? else { return Ok(None) };
    let taken = job.take()?;
    store.backup_taken(&job);
    Ok(Some(taken))
}

fn rev_of(store: &mut Store, b: &str) -> i64 {
    held(store, b).rev
}

#[test]
fn opens_durable_wal_with_foreign_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.status().unwrap(), StoreStatus::Ready);
    drop(store);
    // The WAL is a property of the file: it is still on after a reopen.
    let conn = rusqlite_free_check(dir.path());
    assert_eq!(conn, "wal");
    // Reopening runs no migration twice.
    Store::open(dir.path()).unwrap();
    // A database just made, then reopened current, owes no backup on open.
    assert!(backup::list(&dir.path().join(backup::BACKUP_DIR)).unwrap().is_empty());
}

/// The journal mode, read the way any other program would read it.
fn rusqlite_free_check(root: &Path) -> String {
    use diesel::prelude::*;
    #[derive(diesel::QueryableByName)]
    struct Mode {
        #[diesel(sql_type = diesel::sql_types::Text)]
        journal_mode: String,
    }
    let mut conn = diesel::SqliteConnection::establish(&root.join("tasks.db").to_string_lossy()).unwrap();
    let mode: Vec<Mode> = diesel::sql_query("PRAGMA journal_mode").load(&mut conn).unwrap();
    mode[0].journal_mode.clone()
}

/// A database as the first schema left it — one board, one task — before
/// any later step: what a person's database is when this build arrives.
fn at_first_schema(root: &Path) {
    use diesel::connection::SimpleConnection;
    use diesel::prelude::*;
    use diesel_migrations::MigrationHarness;
    let mut conn = diesel::SqliteConnection::establish(&root.join("tasks.db").to_string_lossy()).unwrap();
    conn.run_next_migration(db::MIGRATIONS).unwrap();
    conn.batch_execute(
        "INSERT INTO boards VALUES ('b1', 'ws-1', 2, 3);
         INSERT INTO tasks VALUES ('u1', 'b1', 0, 'team-1', 'Old work', 'Brief', 1, 'todo', 'normal', NULL, 'lead', 1000, 1000, 3, 0);
         INSERT INTO task_keys VALUES ('b1', 'task-1', 'u1', 1);",
    )
    .unwrap();
}

/// Every table a board's rows live in, the search index's own included.
const BOARD_TABLES: [&str; 12] = [
    "boards", "tasks", "task_keys", "task_briefs", "task_labels", "task_artifacts", "task_comments", "task_log", "relations", "requests", "fts_docs", "search",
];

/// A database as the third schema left it, with a row in every table a
/// board's rows live in, and the move from the board files recorded as
/// `moved` says: never begun (None), cut short ("pending"), or done.
fn at_third_schema(root: &Path, moved: Option<&str>) {
    use diesel::connection::SimpleConnection;
    use diesel::prelude::*;
    use diesel_migrations::MigrationHarness;
    let mut conn = diesel::SqliteConnection::establish(&root.join("tasks.db").to_string_lossy()).unwrap();
    for _ in 0..3 {
        conn.run_next_migration(db::MIGRATIONS).unwrap();
    }
    conn.batch_execute(
        "INSERT INTO boards (board, workspace, next_id, rev) VALUES ('b1', 'ws-1', 3, 0);
         INSERT INTO tasks (uid, board, board_pos, team_id, title, body, body_v, status, priority, assignee, author, created, updated, rev, created_rev)
             VALUES ('u1', 'b1', 0, 'team-1', 'Staged quartz', 'Brief', 2, 'todo', 'normal', 'impl-1', 'lead', 1000, 1000, 0, 0),
                    ('u2', 'b1', 1, 'team-1', 'Another', 'Brief', 1, 'todo', 'normal', NULL, 'lead', 1000, 1000, 0, 0);
         INSERT INTO task_keys VALUES ('b1', 'task-1', 'u1', 1), ('b1', 'task-2', 'u2', 1);
         INSERT INTO task_briefs VALUES ('u1', 1, 'An older brief');
         INSERT INTO task_labels VALUES ('u1', 'docs');
         INSERT INTO task_artifacts VALUES ('u1', 0, 'notes');
         INSERT INTO task_comments VALUES ('u1', 1, 1000, 'lead', 'quartz notes', 0);
         INSERT INTO task_log VALUES ('u1', 0, 1000, 'lead', 'status', 'backlog', 'todo', 0);
         INSERT INTO relations VALUES ('blocks', 'u2', 'u1', 1000, 'lead');
         INSERT INTO requests VALUES ('r0', 'b1', 0, 1, 'digest');
         INSERT INTO fts_docs VALUES (1, 'u1', NULL);
         INSERT INTO search (rowid, text) VALUES (1, 'Staged quartz Brief');",
    )
    .unwrap();
    if let Some(moved) = moved {
        conn.batch_execute(&format!("INSERT INTO meta VALUES ('migration', '{moved}'); INSERT INTO meta VALUES ('migration_source:ws-1', 'abc');"))
            .unwrap();
    }
}

/// How many rows each table a board's rows live in holds, in
/// `BOARD_TABLES` order.
fn rows_in_board_tables(root: &Path) -> Vec<i64> {
    use diesel::prelude::*;
    #[derive(QueryableByName)]
    struct Count {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        n: i64,
    }
    let mut conn = diesel::SqliteConnection::establish(&root.join("tasks.db").to_string_lossy()).unwrap();
    BOARD_TABLES
        .iter()
        .map(|table| diesel::sql_query(format!("SELECT COUNT(*) AS n FROM {table}")).get_result::<Count>(&mut conn).unwrap().n)
        .collect()
}

/// Whether the database still has the move's own table.
fn has_the_move_s_table(root: &Path) -> bool {
    use diesel::prelude::*;
    #[derive(QueryableByName)]
    struct Count {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        n: i64,
    }
    let mut conn = diesel::SqliteConnection::establish(&root.join("tasks.db").to_string_lossy()).unwrap();
    diesel::sql_query("SELECT COUNT(*) AS n FROM sqlite_master WHERE name = 'meta'").get_result::<Count>(&mut conn).unwrap().n > 0
}

#[test]
fn a_move_cut_short_leaves_nothing_of_what_it_staged() {
    let dir = tempfile::tempdir().unwrap();
    at_third_schema(dir.path(), Some("pending"));
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.search("quartz", &[], 10).unwrap().is_empty());
    assert_eq!(store.load_workspace("ws-1").unwrap(), None);
    drop(store);
    assert_eq!(rows_in_board_tables(dir.path()), vec![0; 12], "every table, the search's own included");
    assert!(!has_the_move_s_table(dir.path()));
}

#[test]
fn a_database_whose_move_was_done_or_never_begun_keeps_every_board() {
    for moved in [Some("active"), None] {
        let dir = tempfile::tempdir().unwrap();
        at_third_schema(dir.path(), moved);
        let mut store = Store::open(dir.path()).unwrap();
        let stored = held(&mut store, "b1");
        assert_eq!(stored.tasks[0].log[0].author_kind, None);
        let board = keepdeck_tasks::infrastructure::board::wire::loaded(stored).unwrap().board;
        assert_eq!((board.tasks().len(), board.next_id()), (2, 3));
        let old = board.find("task-1").unwrap();
        assert_eq!((old.uid.as_str(), old.team_id.as_deref(), old.assignee.as_deref(), old.assignment_v), ("u1", Some("team-1"), Some("impl-1"), 0));
        assert_eq!(old.briefs[0].body, "An older brief");
        assert_eq!(old.artifacts, ["notes"]);
        assert_eq!((old.author.as_str(), old.author_team_id.as_deref()), ("lead", None));
        assert_eq!((old.comments[0].from.as_str(), old.comments[0].author_team_id.as_deref()), ("lead", None));
        assert_eq!((old.log[0].from.as_str(), old.log[0].author_team_id.as_deref(), old.log[0].system), ("lead", None, false));
        let link = &board.relations()[0];
        assert_eq!((link.from.as_str(), link.to.as_str(), link.by.as_deref(), link.by_team_id.as_deref()), ("u2", "u1", Some("lead"), None));
        assert_eq!(store.search("quartz", &[], 10).unwrap().len(), 1, "{moved:?}");
        drop(store);
        assert_eq!(rows_in_board_tables(dir.path()), vec![1, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1], "{moved:?}");
        assert!(!has_the_move_s_table(dir.path()), "{moved:?}");
    }
}

#[test]
fn a_backup_of_a_move_cut_short_restored_later_leaves_nothing_of_what_it_staged() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, at) = damaged_with_backup(dir.path());
    // The backup is one taken while a move was cut short.
    let staged = tempfile::tempdir().unwrap();
    at_third_schema(staged.path(), Some("pending"));
    let kept = backup::list(&store.backup_dir()).unwrap();
    let backup = kept.iter().find(|one| one.at == at).expect("the backup taken");
    std::fs::copy(staged.path().join("tasks.db"), &backup.path).unwrap();
    store.restore_backup(at, 99).unwrap();
    assert!(store.search("quartz", &[], 10).unwrap().is_empty());
    assert_eq!(store.load_workspace("ws-1").unwrap(), None);
}

/// The copy taken before the epics step, where the store keeps it.
fn copy_before_epics(root: &Path) -> std::path::PathBuf {
    root.join(backup::BACKUP_DIR).join("tasks-pre-20261007000002.db")
}

#[test]
fn a_database_with_data_is_copied_then_moved_forward_its_tasks_work() {
    let dir = tempfile::tempdir().unwrap();
    at_first_schema(dir.path());
    let mut store = Store::open(dir.path()).unwrap();
    // Every task the first schema held was work.
    let b1 = held(&mut store, "b1");
    assert_eq!(b1.tasks.iter().map(|t| (t.key.as_str(), t.kind.as_str())).collect::<Vec<_>>(), [("task-1", "task")]);
    // The copy is the first schema's, verified — and outside the hourly
    // set: no rotation takes it, no restore offers it as one of the three.
    drop(store);
    use diesel::prelude::*;
    use diesel_migrations::MigrationHarness;
    let mut copy = diesel::SqliteConnection::establish(&copy_before_epics(dir.path()).to_string_lossy()).unwrap();
    assert_eq!(copy.applied_migrations().unwrap().len(), 1);
    assert!(backup::list(&dir.path().join(backup::BACKUP_DIR)).unwrap().is_empty());
}

#[test]
fn a_database_gone_with_only_its_copy_before_a_step_left_is_missing_not_new() {
    let dir = tempfile::tempdir().unwrap();
    at_first_schema(dir.path());
    drop(Store::open(dir.path()).unwrap());
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.path().join(format!("tasks.db{suffix}")));
    }
    let mut store = Store::open(dir.path()).unwrap();
    assert!(matches!(store.status().unwrap(), StoreStatus::Missing { .. }), "nothing is created over it in silence");
}

#[test]
fn the_copy_before_a_step_is_taken_once_and_kept_as_it_was() {
    use diesel::connection::SimpleConnection;
    use diesel::prelude::*;
    let dir = tempfile::tempdir().unwrap();
    at_first_schema(dir.path());
    let db = dir.path().join("tasks.db");
    let backups = dir.path().join(backup::BACKUP_DIR);
    let copy = backup::take_before(&db, &backups, "20261007000002").unwrap();
    let first = std::fs::read(&copy).unwrap();
    // The database changes; the same step asks again: the copy is the one
    // taken first, byte for byte.
    let mut conn = diesel::SqliteConnection::establish(&db.to_string_lossy()).unwrap();
    conn.batch_execute("UPDATE tasks SET title = 'Changed since'").unwrap();
    drop(conn);
    assert_eq!(backup::take_before(&db, &backups, "20261007000002").unwrap(), copy);
    assert_eq!(std::fs::read(&copy).unwrap(), first);
}

#[test]
fn a_copy_before_a_step_that_fails_its_check_is_taken_again() {
    use diesel::prelude::*;
    use diesel_migrations::MigrationHarness;
    let dir = tempfile::tempdir().unwrap();
    at_first_schema(dir.path());
    std::fs::create_dir_all(dir.path().join(backup::BACKUP_DIR)).unwrap();
    std::fs::write(copy_before_epics(dir.path()), b"not a database").unwrap();
    drop(Store::open(dir.path()).unwrap());
    // The way back is a real one: the first schema, checked.
    let mut copy = diesel::SqliteConnection::establish(&copy_before_epics(dir.path()).to_string_lossy()).unwrap();
    assert_eq!(copy.applied_migrations().unwrap().len(), 1);
}

#[test]
fn a_copy_before_a_step_that_cannot_be_checked_now_is_kept_and_the_open_waits() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    at_first_schema(dir.path());
    let db = dir.path().join("tasks.db");
    let backups = dir.path().join(backup::BACKUP_DIR);
    let copy = backup::take_before(&db, &backups, "20261007000002").unwrap();
    let first = std::fs::read(&copy).unwrap();
    // The copy cannot be opened now, so its check cannot run. (Root opens
    // it all the same: this test is not for root.)
    mode(&copy, 0o000);
    let opened = Store::open(dir.path());
    mode(&copy, 0o600);
    assert!(opened.is_err(), "the open waits rather than moving on without a copy it can vouch for");
    assert_eq!(std::fs::read(&copy).unwrap(), first, "the first copy is kept as it was");
}

#[test]
fn a_step_that_fails_is_named_not_retried_as_the_disk_and_copied_once() {
    use diesel::connection::SimpleConnection;
    use diesel::prelude::*;
    let dir = tempfile::tempdir().unwrap();
    at_first_schema(dir.path());
    // A column in the step's way: the step fails, whatever the disk does.
    let mut conn = diesel::SqliteConnection::establish(&dir.path().join("tasks.db").to_string_lossy()).unwrap();
    conn.batch_execute("ALTER TABLE tasks ADD COLUMN kind TEXT").unwrap();
    drop(conn);
    for _ in 0..3 {
        match Store::open(dir.path()) {
            Err(StoreError::MigrationFailed { migration, .. }) => assert_eq!(migration, "20261007000002"),
            other => panic!("expected the step's failure, got {:?}", other.map(|_| ())),
        }
    }
    let copies: Vec<_> = std::fs::read_dir(dir.path().join(backup::BACKUP_DIR)).unwrap().filter_map(|e| e.ok()).collect();
    assert_eq!(copies.len(), 1, "one copy per step, however often it fails");
    assert!(copy_before_epics(dir.path()).exists());
}

#[test]
fn a_copy_that_cannot_be_taken_leaves_the_schema_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    at_first_schema(dir.path());
    // The backups' place is taken by a file: no copy can go there.
    std::fs::write(dir.path().join(backup::BACKUP_DIR), b"not a folder").unwrap();
    match Store::open(dir.path()) {
        // The disk's refusal, never damage to the database it copies: at
        // making the copies' folder, its words naming the place.
        Err(StoreError::Io { step, detail }) => assert_eq!((step, detail.contains(backup::BACKUP_DIR)), (DiskStep::MakeFolder, true), "{detail}"),
        other => panic!("expected Io, got {:?}", other.map(|_| ())),
    }
    use diesel::prelude::*;
    use diesel_migrations::MigrationHarness;
    let mut conn = diesel::SqliteConnection::establish(&dir.path().join("tasks.db").to_string_lossy()).unwrap();
    assert_eq!(conn.applied_migrations().unwrap().len(), 1);
}

#[test]
fn a_task_keeps_what_it_is_and_has_one_epic_at_most() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let mut epic = write_of(&task("u3", "task-3"), 2);
    epic.kind = "epic".into();
    epic.key = Some("task-3".into());
    store.apply(&change("r1", board_change("b1", 1, 4, vec![epic.clone()]))).unwrap();
    assert_eq!(held(&mut store, "b1").tasks[2].kind, "epic");
    // A second epic, and a link under it from the same task.
    let mut other = write_of(&task("u4", "task-4"), 3);
    other.kind = "epic".into();
    other.key = Some("task-4".into());
    let under = |to: &str| StoredRelation { kind: "child-of".into(), from: "u1".into(), to: to.into(), at: 5, by: None, by_team_id: None };
    let mut c = board_change("b1", 2, 5, vec![other]);
    c.relations_put = vec![under("u3")];
    store.apply(&change("r2", c)).unwrap();
    let mut c = board_change("b1", 3, 5, vec![]);
    c.relations_put = vec![under("u4")];
    let second = store.apply(&change("r3", c));
    assert!(matches!(second, Err(StoreError::Constraint { .. })), "{second:?}");
    assert_eq!(held(&mut store, "b1").relations, vec![under("u3")]);
    // Moved under the other epic in one change: the old link goes, the new lands.
    let mut c = board_change("b1", 3, 5, vec![]);
    c.relations_removed = vec![RelationKey { kind: "child-of".into(), from: "u1".into(), to: "u3".into() }];
    c.relations_put = vec![under("u4")];
    store.apply(&change("r4", c)).unwrap();
    assert_eq!(held(&mut store, "b1").relations, vec![under("u4")]);
}

#[test]
fn refuses_a_database_a_newer_build_migrated() {
    use diesel::prelude::*;
    let dir = tempfile::tempdir().unwrap();
    drop(Store::open(dir.path()).unwrap());
    let mut conn = diesel::SqliteConnection::establish(&dir.path().join("tasks.db").to_string_lossy()).unwrap();
    diesel::sql_query("INSERT INTO __diesel_schema_migrations(version) VALUES ('2099-01-01-000000')")
        .execute(&mut conn)
        .unwrap();
    drop(conn);
    let mut store = Store::open(dir.path()).unwrap();
    assert!(matches!(store.status().unwrap(), StoreStatus::TooNew { .. }));
    assert!(matches!(store.load_workspace("ws-1"), Err(StoreError::SchemaTooNew { .. })));
    // Not this build's to move forward: nothing is copied for it.
    assert!(backup::list(&dir.path().join(backup::BACKUP_DIR)).unwrap().is_empty());
}

/// A database just made takes a write at once: it is the source of every
/// board from the moment it is.
#[test]
fn a_new_database_takes_a_write_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut made = board_change("b1", 0, 2, vec![write_of(&task("u1", "task-1"), 0)]);
    made.tasks[0].key = Some("task-1".into());
    store.apply(&change("r1", made)).unwrap();
    assert_eq!(store.load_workspace("ws-1").unwrap().map(|b| b.rev), Some(1));
}

#[test]
fn round_trips_every_part_of_a_board() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut t = task("u1", "task-1");
    t.labels = vec!["storage".into(), "ui".into()];
    t.artifacts = vec!["zeta".into(), "alpha".into()];
    t.comments = vec![StoredComment { n: 1, at: 5, author: "impl-1".into(), author_team_id: None, body: "first".into() }];
    t.log = vec![StoredLogEntry { seq: 0, at: 6, author: "lead".into(), author_team_id: None, author_kind: None, field: "status".into(), was: Some("todo".into()), now: Some("review".into()) }];
    t.briefs = vec![StoredBrief { v: 1, body: "old brief".into() }];
    t.body_v = 2;
    let mut b = board("b1", Some("ws-1"), vec![task("u2", "task-2"), t]);
    b.relations = vec![StoredRelation { kind: "blocks".into(), from: "u2".into(), to: "u1".into(), at: 7, by: None, by_team_id: None }];
    seed(&mut store, std::slice::from_ref(&b));
    // An address the task had on another board before, as the rows hold it.
    {
        use diesel::prelude::*;
        let mut conn = diesel::SqliteConnection::establish(&dir.path().join("tasks.db").to_string_lossy()).unwrap();
        diesel::sql_query("INSERT INTO task_keys VALUES ('b0', 'task-9', 'u1', 0)").execute(&mut conn).unwrap();
    }
    // Read back with the change each row landed in: the one that made it.
    let mut expected = b;
    expected.tasks[1].old_keys = vec![StoredKey { board: "b0".into(), id: "task-9".into() }];
    expected.rev = 1;
    expected.receipt = Some("seed-0".into());
    for task in &mut expected.tasks {
        task.rev = 1;
        task.created_rev = 1;
    }
    expected.tasks[1].comment_revs = vec![1];
    expected.tasks[1].log_revs = vec![1];
    assert_eq!(held(&mut store, "b1"), expected);
}

#[test]
fn every_task_comment_and_log_entry_says_the_change_it_landed_in() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let t = held(&mut store, "b1").tasks[0].clone();
    let mut w = write_of(&t, 0);
    w.comments = vec![StoredComment { n: 1, at: 2, author: "lead".into(), author_team_id: None, body: "one".into() }];
    store.apply(&change("r1", board_change("b1", 1, 3, vec![w.clone()]))).unwrap();
    // Sent again with one more: the first keeps its change, the new one gets this.
    w.comments.push(StoredComment { n: 2, at: 3, author: "lead".into(), author_team_id: None, body: "two".into() });
    w.log = vec![StoredLogEntry { seq: 0, at: 3, author: "lead".into(), author_team_id: None, author_kind: None, field: "status".into(), was: None, now: None }];
    let mut fresh = write_of(&task("u3", "task-3"), 2);
    fresh.key = Some("task-3".into());
    store.apply(&change("r2", board_change("b1", 2, 4, vec![w, fresh]))).unwrap();
    let b1 = held(&mut store, "b1");
    assert_eq!((b1.tasks[0].comment_revs.clone(), b1.tasks[0].log_revs.clone()), (vec![2, 3], vec![3]));
    // Each task says the change that made it, kept after.
    assert_eq!(b1.tasks[0].created_rev, 1);
    assert_eq!(b1.tasks[2].created_rev, 3);
    let mut again = write_of(&b1.tasks[2], 2);
    again.title = "renamed".into();
    store.apply(&change("r3", board_change("b1", 3, 4, vec![again]))).unwrap();
    assert_eq!(held(&mut store, "b1").tasks[2].created_rev, 3);
}

#[test]
fn applies_a_change_and_bumps_the_rev() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let mut t = held(&mut store, "b1").tasks[0].clone();
    t.status = "in-progress".into();
    let mut w = write_of(&t, 0);
    w.log = vec![StoredLogEntry { seq: 0, at: 9, author: "impl-1".into(), author_team_id: None, author_kind: None, field: "status".into(), was: Some("todo".into()), now: Some("in-progress".into()) }];
    let applied = store.apply(&change("r1", board_change("b1", 1, 3, vec![w]))).unwrap();
    assert_eq!(applied, Applied::Applied { rev: 2 });
    let loaded = held(&mut store, "b1");
    assert_eq!(loaded.rev, 2);
    assert_eq!(loaded.tasks[0].status, "in-progress");
    assert_eq!(loaded.tasks[0].rev, 2);
    assert_eq!(loaded.tasks[0].log.len(), 1);
    // The untouched task keeps its rev: `since` reads from it.
    assert_eq!(loaded.tasks[1].rev, 1);
}

#[test]
fn a_request_sent_again_is_answered_not_applied_twice() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let t = held(&mut store, "b1").tasks[0].clone();
    let mut w = write_of(&t, 0);
    w.comments = vec![StoredComment { n: 1, at: 9, author: "impl-1".into(), author_team_id: None, body: "done".into() }];
    let first = change("r1", board_change("b1", 1, 3, vec![w]));
    store.apply(&first).unwrap();
    let again = store.apply(&first).unwrap();
    assert_eq!(again, Applied::AlreadyApplied { rev: 2 });
    assert_eq!(rev_of(&mut store, "b1"), 2);
    assert_eq!(held(&mut store, "b1").tasks[0].comments.len(), 1);
    // The same id with other content is no repeat: refused, not answered.
    let mut other = first.clone();
    other.board.next_id = 4;
    assert!(matches!(store.apply(&other), Err(StoreError::Constraint { .. })));
    assert_eq!(held(&mut store, "b1").next_id, 3);
}

#[test]
fn a_change_against_another_rev_is_a_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    store.apply(&change("r1", board_change("b1", 1, 3, vec![]))).unwrap();
    // A different request computed against rev 1 is not "already applied".
    let stale = store.apply(&change("r2", board_change("b1", 1, 3, vec![])));
    assert_eq!(stale, Err(StoreError::Conflict { board: "b1".into(), rev: 2 }));
}

/// A write sent again after its answer was lost, once the request table has
/// let its id go, meets the board's rev and a conflict — which does not say
/// whether it landed. The board's receipt does.
#[test]
fn a_board_keeps_the_id_of_the_last_request_applied_to_it_as_its_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let receipt = |store: &mut Store, b: &str| held(store, b).receipt;
    assert_eq!(receipt(&mut store, "b1").as_deref(), Some("seed-0"), "the change that made it");
    store.apply(&change("r1", board_change("b1", 1, 3, vec![]))).unwrap();
    assert_eq!(receipt(&mut store, "b1").as_deref(), Some("r1"));

    // A repeat is answered, not applied; a write refused lands nothing.
    store.apply(&change("r1", board_change("b1", 1, 3, vec![]))).unwrap();
    assert!(matches!(store.apply(&change("r2", board_change("b1", 1, 3, vec![]))), Err(StoreError::Conflict { .. })));
    assert_eq!(receipt(&mut store, "b1").as_deref(), Some("r1"));

    // A board a change makes carries it too.
    store.apply(&change("r3", board_change("b2", 0, 1, vec![]))).unwrap();
    assert_eq!(receipt(&mut store, "b2").as_deref(), Some("r3"));

    // Long after the request table let r1 go, b1 still names it.
    for n in 0..501 {
        store.apply(&change(&format!("f{n}"), board_change("b2", n + 1, 1, vec![]))).unwrap();
    }
    let sent_again = store.apply(&change("r1", board_change("b1", 1, 3, vec![])));
    assert!(matches!(sent_again, Err(StoreError::Conflict { .. })), "the id is forgotten: {sent_again:?}");
    assert_eq!(receipt(&mut store, "b1").as_deref(), Some("r1"));
    assert_eq!(receipt(&mut store, "b2").as_deref(), Some("f500"));
}

#[test]
fn a_board_written_before_the_store_kept_receipts_reads_with_none() {
    let dir = tempfile::tempdir().unwrap();
    at_first_schema(dir.path());
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(held(&mut store, "b1").receipt, None);
}

#[test]
fn the_counter_never_goes_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let back = store.apply(&change("r1", board_change("b1", 1, 2, vec![])));
    assert!(matches!(back, Err(StoreError::Constraint { .. })), "{back:?}");
}

#[test]
fn history_is_appended_never_rewritten() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let t = held(&mut store, "b1").tasks[0].clone();
    let c1 = StoredComment { n: 1, at: 9, author: "impl-1".into(), author_team_id: None, body: "done".into() };
    let mut w = write_of(&t, 0);
    w.comments = vec![c1.clone()];
    store.apply(&change("r1", board_change("b1", 1, 3, vec![w.clone()]))).unwrap();
    // The same comment sent again with a new one: no change to the first.
    let c2 = StoredComment { n: 2, at: 10, author: "lead".into(), author_team_id: None, body: "ok".into() };
    w.comments = vec![c1.clone(), c2];
    store.apply(&change("r2", board_change("b1", 2, 3, vec![w.clone()]))).unwrap();
    assert_eq!(held(&mut store, "b1").tasks[0].comments.len(), 2);
    // Stored comment 1 sent with other words: refused, nothing of r3 lands.
    w.comments = vec![StoredComment { body: "rewritten".into(), ..c1 }];
    let rewrite = store.apply(&change("r3", board_change("b1", 3, 3, vec![w.clone()])));
    assert!(matches!(rewrite, Err(StoreError::Constraint { .. })), "{rewrite:?}");
    assert_eq!(rev_of(&mut store, "b1"), 3);
    // A log entry past the end leaves a gap: refused.
    w.comments = vec![];
    w.log = vec![StoredLogEntry { seq: 3, at: 1, author: "lead".into(), author_team_id: None, author_kind: None, field: "status".into(), was: None, now: None }];
    let gap = store.apply(&change("r4", board_change("b1", 3, 3, vec![w])));
    assert!(matches!(gap, Err(StoreError::Constraint { .. })), "{gap:?}");
}

#[test]
fn a_number_is_never_handed_out_twice_and_a_task_keeps_its_address() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    // An address the task had before, as the rows of an older build hold it.
    {
        use diesel::prelude::*;
        let mut conn = diesel::SqliteConnection::establish(&dir.path().join("tasks.db").to_string_lossy()).unwrap();
        diesel::sql_query("INSERT INTO task_keys VALUES ('b1', 'task-9', 'u2', 0)").execute(&mut conn).unwrap();
    }
    // A new task takes no number another holds, now or before.
    for taken in ["task-2", "task-9"] {
        let mut fresh = write_of(&task("u7", taken), 2);
        fresh.key = Some(taken.into());
        let reuse = store.apply(&change(&format!("r-{taken}"), board_change("b1", 1, 10, vec![fresh])));
        assert!(matches!(reuse, Err(StoreError::Constraint { .. })), "{taken}: {reuse:?}");
    }
    // A task already on the board brings no address: it keeps its own.
    let mut readdressed = write_of(&held(&mut store, "b1").tasks[1], 1);
    readdressed.key = Some("task-3".into());
    let moved = store.apply(&change("r1", board_change("b1", 1, 4, vec![readdressed])));
    assert!(matches!(moved, Err(StoreError::Invalid { .. })), "{moved:?}");
    let b1 = held(&mut store, "b1");
    assert_eq!((b1.tasks[1].key.as_str(), b1.rev), ("task-2", 1));
}

#[test]
fn a_task_of_another_board_is_not_a_change_s_to_write() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let t = held(&mut store, "b1").tasks[0].clone();
    let mut moved = write_of(&t, 0);
    moved.key = Some("task-1".into());
    let silent = store.apply(&change("r1", board_change("b2", 0, 2, vec![moved])));
    assert!(matches!(silent, Err(StoreError::Constraint { .. })), "{silent:?}");
    assert_eq!(held(&mut store, "b1").tasks.len(), 2);
    assert_eq!(rev_of(&mut store, "b1"), 1);
    assert_eq!(read(&mut store, "b2").unwrap(), None, "nothing of the change landed");
}

#[test]
fn one_board_that_does_not_hold_together_leaves_the_others_and_the_backups_working() {
    use diesel::prelude::*;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    seed(&mut store, &[board("b1", Some("ws-1"), vec![task("u1", "task-1")]), board("b2", Some("ws-2"), vec![task("u2", "task-1")])]);
    drop(store);
    let mut conn = diesel::SqliteConnection::establish(&dir.path().join("tasks.db").to_string_lossy()).unwrap();
    diesel::sql_query("DELETE FROM task_keys WHERE uid = 'u1'").execute(&mut conn).unwrap();
    drop(conn);
    let mut store = Store::open(dir.path()).unwrap();
    assert!(matches!(read(&mut store, "b1"), Err(StoreError::Inconsistent { board, .. }) if board == "b1"));
    // The database is sound: the other board reads and writes, backups go on.
    assert_eq!(held(&mut store, "b2").tasks.len(), 1);
    store.apply(&change("r1", board_change("b2", 1, 2, vec![]))).unwrap();
    assert_eq!(store.status().unwrap(), StoreStatus::Ready);
    assert!(backup_if_due(&mut store, 1).unwrap().is_some());
}

#[test]
fn a_change_lands_whole_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let b1 = held(&mut store, "b1");
    // The rename is fine; the two new tasks take one place.
    let mut ok = write_of(&b1.tasks[0], 0);
    ok.title = "renamed".into();
    let mut a = write_of(&task("u7", "task-3"), 2);
    a.key = Some("task-3".into());
    let mut b = write_of(&task("u8", "task-4"), 2);
    b.key = Some("task-4".into());
    let bad = store.apply(&change("r1", board_change("b1", 1, 5, vec![ok, a, b])));
    assert!(matches!(bad, Err(StoreError::Constraint { .. })), "{bad:?}");
    let b1 = held(&mut store, "b1");
    assert_eq!((b1.tasks[0].title.as_str(), b1.tasks.len(), b1.rev), ("Task task-1", 2, 1));
}

#[test]
fn a_change_is_for_the_workspace_its_board_belongs_to() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let mut elsewhere = board_change("b1", 1, 3, vec![]);
    elsewhere.workspace = "ws-2".into();
    assert!(matches!(store.apply(&change("r1", elsewhere)), Err(StoreError::Invalid { .. })));
    assert_eq!(rev_of(&mut store, "b1"), 1);
}

#[test]
fn links_carry_their_metadata_and_a_dangling_one_stays_with_its_live_end() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let put = |at: i64, by: Option<&str>| StoredRelation {
        kind: "blocks".into(),
        from: "u1".into(),
        to: "u2".into(),
        at,
        by: by.map(Into::into),
        by_team_id: by.map(|_| "team-2".into()),
    };
    let mut c = board_change("b1", 1, 3, vec![]);
    c.relations_put = vec![put(5, Some("lead"))];
    store.apply(&change("r1", c)).unwrap();
    // The same link put again with new metadata (removed and re-added).
    let mut c = board_change("b1", 2, 3, vec![]);
    c.relations_put = vec![put(9, None)];
    store.apply(&change("r2", c)).unwrap();
    assert_eq!(held(&mut store, "b1").relations, vec![put(9, None)]);
    // A link of an unknown kind whose `from` end left: still read with its `to` end's board.
    let mut c = board_change("b1", 3, 3, vec![]);
    c.relations_put = vec![StoredRelation { kind: "future-kind".into(), from: "gone".into(), to: "u1".into(), at: 1, by: None, by_team_id: None }];
    c.relations_removed = vec![RelationKey { kind: "blocks".into(), from: "u1".into(), to: "u2".into() }];
    store.apply(&change("r3", c)).unwrap();
    let relations = held(&mut store, "b1").relations;
    assert_eq!(relations.len(), 1);
    assert_eq!(relations[0].kind, "future-kind");
}

#[test]
fn labels_are_a_set_and_artifacts_keep_their_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let t = held(&mut store, "b1").tasks[0].clone();
    let mut w = write_of(&t, 0);
    w.labels = Some(vec!["b".into(), "a".into()]);
    w.artifacts = Some(vec!["second".into(), "first".into()]);
    store.apply(&change("r1", board_change("b1", 1, 3, vec![w.clone()]))).unwrap();
    let loaded = held(&mut store, "b1").tasks[0].clone();
    assert_eq!(loaded.labels, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(loaded.artifacts, vec!["second".to_string(), "first".to_string()]);
    // A pure reorder is a change.
    w.artifacts = Some(vec!["first".into(), "second".into()]);
    store.apply(&change("r2", board_change("b1", 2, 3, vec![w]))).unwrap();
    assert_eq!(held(&mut store, "b1").tasks[0].artifacts, vec!["first".to_string(), "second".to_string()]);
}

#[test]
fn a_removed_task_takes_its_own_rows_and_its_search() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let mut c = board_change("b1", 1, 3, vec![]);
    c.removed = vec!["u1".into()];
    store.apply(&change("r1", c)).unwrap();
    let b1 = held(&mut store, "b1");
    assert_eq!(b1.tasks.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), vec!["task-2"]);
    assert!(store.search("task-1", &[], 10).unwrap().iter().all(|hit| hit.uid != "u1"));
}

#[test]
fn search_finds_tasks_and_comments_ranked_and_scoped() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut a = task("u1", "task-1");
    a.title = "Move the board to SQLite".into();
    let mut b = task("u2", "task-2");
    b.comments = vec![StoredComment { n: 1, at: 1, author: "lead".into(), author_team_id: None, body: "we discussed sqlite backups here".into() }];
    let other = task("u3", "task-1");
    seed(&mut store, &[board("b1", Some("ws-1"), vec![a, b]), board("b2", Some("ws-2"), vec![other])]);
    let hits = store.search("sqlite", &[], 10).unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().any(|h| h.uid == "u2" && h.comment == Some(1) && h.snippet.contains("[sqlite]")));
    // A word being typed already matches.
    assert_eq!(store.search("SQLi", &[], 10).unwrap().len(), 2);
    // Syntax in the words is text, not a query error.
    assert!(store.search("sqlite\" OR -", &[], 10).is_ok());
    // Scoped to a board.
    assert!(store.search("brief", &["b2".into()], 10).unwrap().iter().all(|h| h.board == "b2"));
}

/// `text` with what was found in it between `[` and `]`.
fn shown(text: &MarkedText) -> String {
    let mut shown = text.text.clone();
    for mark in text.marks.iter().rev() {
        shown.insert(mark.end, ']');
        shown.insert(mark.start, '[');
    }
    shown
}

#[test]
fn a_marked_search_tells_the_title_from_the_brief_and_where_each_word_was_found() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let written = |uid: &str, key: &str, title: &str, body: &str| StoredTask { title: title.into(), body: body.into(), ..task(uid, key) };
    let mut talked = written("u4", "task-4", "Other", "work");
    talked.comments = vec![StoredComment { n: 7, at: 1, author: "lead".into(), author_team_id: None, body: "Парсер, a [parser] of\nlines".into() }];
    let tasks = vec![
        written("u1", "task-1", "The parser", "Tokens"),
        written("u2", "task-2", "Tokens", "The parser\nand its parser"),
        written("u3", "task-3", "Parser first", "then the parser"),
        talked,
        written("u5", "task-5", "Ends in lexer", "rules begin it"),
    ];
    let elsewhere = written("u6", "task-1", "The parser", "");
    seed(&mut store, &[board("b1", Some("ws-1"), tasks), board("b2", Some("ws-2"), vec![elsewhere])]);
    let mut told = |query: &str| {
        let hits = store.search_marked(query, "b1", 10).unwrap();
        let mut told: Vec<_> = hits.iter().map(|hit| (hit.uid.clone(), hit.comment, hit.title.as_ref().map(shown), shown(&hit.text))).collect();
        told.sort();
        told
    };
    let own = |uid: &str, title: &str, text: &str| (uid.to_string(), None, Some(title.to_string()), text.to_string());
    assert_eq!(
        told("parser"),
        [
            own("u1", "The [parser]", "Tokens"),
            own("u2", "Tokens", "The [parser]\nand its [parser]"),
            own("u3", "[Parser] first", "then the [parser]"),
            // The text's own brackets are its own.
            ("u4".to_string(), Some(7), None, "Парсер, a [[parser]] of\nlines".to_string()),
        ],
        "of its own board alone"
    );
    assert_eq!(told("парс"), [("u4".to_string(), Some(7), None, "[Парсер], a [parser] of\nlines".to_string())]);
    // Words found as one, over the title's end.
    assert_eq!(told("lexer-rules"), [own("u5", "Ends in [lexer]", "[rules] begin it")]);
    assert!(told("").is_empty());
    assert_eq!(store.search_marked("parser", "b1", 2).unwrap().len(), 2, "at most its limit");
}

#[test]
fn a_task_renamed_is_found_by_its_new_words_only_and_its_comments_stay_found() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let t = held(&mut store, "b1").tasks[0].clone();
    let mut w = write_of(&t, 0);
    w.title = "Quartz migration".into();
    w.comments = vec![StoredComment { n: 1, at: 2, author: "lead".into(), author_team_id: None, body: "granite notes".into() }];
    store.apply(&change("r1", board_change("b1", 1, 3, vec![w.clone()]))).unwrap();
    w.title = "Basalt migration".into();
    w.comments = vec![];
    store.apply(&change("r2", board_change("b1", 2, 3, vec![w]))).unwrap();
    assert!(store.search("quartz", &[], 10).unwrap().is_empty());
    assert_eq!(store.search("basalt", &[], 10).unwrap().len(), 1);
    assert_eq!(store.search("granite", &[], 10).unwrap()[0].comment, Some(1));
}

/// The statements dropping `ws-1` runs, its board holding `count` tasks.
fn statements_of_a_drop(count: usize) -> Vec<String> {
    use diesel::connection::{InstrumentationEvent, SimpleConnection};
    use diesel::prelude::*;
    use std::sync::{Arc, Mutex};
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let tasks = (1..=count).map(|i| task(&format!("u{i}"), &format!("task-{i}"))).collect();
    seed(&mut store, &[board("b1", Some("ws-1"), tasks)]);
    drop(store);
    let mut conn = diesel::SqliteConnection::establish(&dir.path().join("tasks.db").to_string_lossy()).unwrap();
    conn.batch_execute("PRAGMA foreign_keys = ON").unwrap();
    let ran = Arc::new(Mutex::new(vec![]));
    let running = Arc::clone(&ran);
    conn.set_instrumentation(move |event: InstrumentationEvent<'_>| {
        if let InstrumentationEvent::StartQuery { query, .. } = event {
            running.lock().unwrap().push(query.to_string());
        }
    });
    assert!(board::drop_workspace(&mut conn, "ws-1").unwrap());
    let ran = ran.lock().unwrap().clone();
    ran
}

#[test]
fn a_board_of_any_size_is_dropped_whole() {
    // No statement names the tasks one by one, nor runs once for each: SQLite
    // takes only so many variables in one, and a board has no such limit.
    let one = statements_of_a_drop(1);
    assert!(!one.is_empty());
    assert_eq!(statements_of_a_drop(40), one);

    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let tasks: Vec<StoredTask> = (1..=40).map(|i| task(&format!("u{i}"), &format!("task-{i}"))).collect();
    seed(&mut store, &[board("b1", Some("ws-1"), tasks), board("b2", Some("ws-2"), vec![task("v1", "task-1")])]);
    assert!(store.drop_workspace("ws-1").unwrap());
    assert_eq!(store.search("brief", &[], 10).unwrap().iter().map(|h| h.uid.as_str()).collect::<Vec<_>>(), vec!["v1"]);
    // Nothing of the dropped board is left in the index's own rows.
    use diesel::prelude::*;
    #[derive(QueryableByName)]
    struct Count {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        n: i64,
    }
    let mut conn = diesel::SqliteConnection::establish(&dir.path().join("tasks.db").to_string_lossy()).unwrap();
    let left: Count = diesel::sql_query("SELECT count(*) AS n FROM fts_docs").get_result(&mut conn).unwrap();
    assert_eq!(left.n, 1);
}

#[test]
fn dropping_a_workspace_takes_its_board() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    assert!(store.drop_workspace("ws-1").unwrap());
    assert_eq!(store.load_workspace("ws-1").unwrap(), None);
    assert!(!store.drop_workspace("ws-1").unwrap());
}

#[test]
fn backups_are_verified_kept_three_and_taken_when_due() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let hour = backup::BACKUP_EVERY_MS;
    // None yet: due at once.
    assert!(backup_if_due(&mut store, 10).unwrap().is_some());
    // Within the hour: not due, changed or not.
    store.apply(&change("r1", board_change("b1", 1, 3, vec![]))).unwrap();
    assert!(backup_if_due(&mut store, 10 + hour - 1).unwrap().is_none());
    // An hour on, after a change: due.
    assert!(backup_if_due(&mut store, 10 + hour).unwrap().is_some());
    // An hour more with no change: not due.
    assert!(backup_if_due(&mut store, 10 + 2 * hour).unwrap().is_none());
    for i in 1..=3 {
        store.apply(&change(&format!("s{i}"), board_change("b1", i + 1, 3, vec![]))).unwrap();
        assert!(backup_if_due(&mut store, 10 + (2 + i) * hour).unwrap().is_some());
    }
    let kept = backup::list(&store.backup_dir()).unwrap();
    assert_eq!(kept.len(), 3);
    assert_eq!(kept[0].at, 10 + 5 * hour);
    // A copy is a whole database.
    let mut copy = Store::open(&tempdir_with(&kept[0].path)).unwrap();
    assert_eq!(held(&mut copy, "b1").rev, 5);
}

#[test]
fn a_write_that_lands_while_a_backup_is_copied_is_not_counted_as_backed_up() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let hour = backup::BACKUP_EVERY_MS;
    let job = store.backup_due(10).unwrap().unwrap();
    store.apply(&change("r1", board_change("b1", 1, 3, vec![]))).unwrap();
    job.take().unwrap();
    store.backup_taken(&job);
    assert!(store.backup_due(10 + hour).unwrap().is_some());
}

#[test]
fn a_clock_that_was_ahead_neither_stops_the_backups_nor_keeps_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let hour = backup::BACKUP_EVERY_MS;
    let ahead = 4_000_000_000_000; // the year 2096
    backup_if_due(&mut store, ahead).unwrap().unwrap();
    // The clock is right again: a change is backed up within the hour.
    store.apply(&change("r1", board_change("b1", 1, 3, vec![]))).unwrap();
    assert!(backup_if_due(&mut store, 10 * hour).unwrap().is_some());
    for i in 1..=2 {
        store.apply(&change(&format!("s{i}"), board_change("b1", i + 1, 3, vec![]))).unwrap();
        assert!(backup_if_due(&mut store, (10 + i) * hour).unwrap().is_some());
    }
    // Three copies taken by the right clock: the one from "2096" went first.
    let kept: Vec<i64> = backup::list(&store.backup_dir()).unwrap().iter().map(|b| b.at).collect();
    assert_eq!(kept, vec![12 * hour, 11 * hour, 10 * hour]);
}

#[test]
fn changes_an_earlier_session_made_after_the_newest_backup_are_backed_up_without_a_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let hour = backup::BACKUP_EVERY_MS;
    let mut store = active_store(dir.path());
    // The newest backup is two hours old; the database was written since.
    backup_if_due(&mut store, now - 2 * hour).unwrap().unwrap();
    store.apply(&change("r1", board_change("b1", 1, 3, vec![]))).unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.backup_due(now).unwrap().is_some());
    backup_if_due(&mut store, now + 60_000).unwrap().unwrap();
    drop(store);
    // Nothing written after the newest backup: none due, however old it gets.
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.backup_due(now + 3 * hour).unwrap().is_none());
}

/// A fresh root holding `db` as its tasks.db.
fn tempdir_with(db: &Path) -> std::path::PathBuf {
    let root = tempfile::tempdir().unwrap().keep();
    std::fs::copy(db, root.join("tasks.db")).unwrap();
    root
}

#[test]
fn a_damaged_database_writes_nothing_and_is_restored_from_a_verified_backup() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let taken = backup_if_due(&mut store, 1).unwrap().unwrap();
    drop(store);
    // A backup that fails the check is not offered.
    let bad = store_backup_named(dir.path(), 2);
    std::fs::write(&bad, b"not a database").unwrap();
    // The database itself is damaged.
    std::fs::write(dir.path().join("tasks.db"), b"garbage that is not sqlite at all, for sure").unwrap();
    let _ = std::fs::remove_file(dir.path().join("tasks.db-wal"));
    let mut store = Store::open(dir.path()).unwrap();
    let StoreStatus::Damaged { backups, .. } = store.status().unwrap() else { panic!("not damaged") };
    assert_eq!(backups, vec![taken.at]);
    assert!(matches!(read(&mut store, "b1"), Err(StoreError::Corrupt { .. })));
    assert!(backup_if_due(&mut store, 10_000_000).unwrap().is_none());
    // The backup that failed its check, asked for all the same, is none.
    assert_eq!(store.restore_backup(2, 99), Err(StoreError::NoSuchBackup { at: 2 }));
    store.restore_backup(taken.at, 99).unwrap();
    assert_eq!(held(&mut store, "b1").tasks.len(), 2);
    // The damaged file is kept aside, not deleted.
    assert!(dir.path().join("tasks.db.damaged-99").exists());
}

#[test]
fn a_restore_that_fails_on_the_way_leaves_the_damaged_store_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let taken = backup_if_due(&mut store, 1).unwrap().unwrap();
    drop(store);
    let garbage = b"garbage that is not sqlite at all, for sure";
    std::fs::write(dir.path().join("tasks.db"), garbage).unwrap();
    let _ = std::fs::remove_file(dir.path().join("tasks.db-wal"));
    let mut store = Store::open(dir.path()).unwrap();
    // The copy cannot be written where the candidate is built.
    std::fs::create_dir(dir.path().join("tasks.db.restoring")).unwrap();
    assert!(matches!(store.restore_backup(taken.at, 99), Err(StoreError::Io { .. })));
    // Still damaged — not off — and the damaged file where it was.
    assert!(matches!(store.status().unwrap(), StoreStatus::Damaged { .. }));
    assert!(matches!(read(&mut store, "b1"), Err(StoreError::Corrupt { .. })));
    assert_eq!(std::fs::read(dir.path().join("tasks.db")).unwrap(), garbage);
    assert!(!dir.path().join("tasks.db.damaged-99").exists());
    // Once the way is clear, the same restore goes through.
    std::fs::remove_dir(dir.path().join("tasks.db.restoring")).unwrap();
    store.restore_backup(taken.at, 99).unwrap();
    assert_eq!(held(&mut store, "b1").tasks.len(), 2);
    assert!(!dir.path().join("tasks.db.restoring").exists());
}

/// A store whose database was damaged after a backup of `b1`, opened again:
/// what a restore is made on.
fn damaged_with_backup(root: &Path) -> (Store, i64) {
    let mut store = active_store(root);
    let taken = backup_if_due(&mut store, 1).unwrap().unwrap();
    drop(store);
    std::fs::write(root.join("tasks.db"), b"garbage that is not sqlite at all, for sure").unwrap();
    let _ = std::fs::remove_file(root.join("tasks.db-wal"));
    (Store::open(root).unwrap(), taken.at)
}

#[test]
fn each_file_put_in_place_is_another_generation_and_a_failed_replacement_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, at) = damaged_with_backup(dir.path());
    assert_eq!(store.generation(), 1);
    // The damaged file cannot be set aside: the checked copy is not put in.
    let aside = dir.path().join("tasks.db.damaged-99");
    std::fs::create_dir(&aside).unwrap();
    std::fs::write(aside.join("in the way"), b"").unwrap();
    assert!(matches!(store.restore_backup(at, 99), Err(StoreError::Io { .. })));
    assert_eq!(store.generation(), 1, "the damaged file is still the one in place");
    std::fs::remove_dir_all(&aside).unwrap();
    store.restore_backup(at, 99).unwrap();
    assert_eq!(store.generation(), 2);
    drop(store);
    std::fs::write(dir.path().join("tasks.db"), b"garbage that is not sqlite at all, for sure").unwrap();
    let _ = std::fs::remove_file(dir.path().join("tasks.db-wal"));
    let mut store = Store::open(dir.path()).unwrap();
    store.start_empty(100).unwrap();
    assert_eq!(store.generation(), 2, "as opened, then one start over");
    assert_eq!(store.at(1).and_then(|store| store.load_workspace("ws-1")).unwrap_err(), StoreError::Stale { generation: 2 });
}

#[test]
fn a_file_put_in_place_that_does_not_open_is_another_generation_still() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (mut store, at) = damaged_with_backup(dir.path());
    // A backup that passes its check but cannot be opened for writing: its
    // copy keeps the mode, moves in, and does not open.
    let backup = backup::verified(&dir.path().join(backup::BACKUP_DIR)).unwrap().into_iter().find(|b| b.at == at).unwrap();
    std::fs::set_permissions(&backup.path, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(store.restore_backup(at, 99).is_err(), "put in place, not opened");
    assert!(dir.path().join("tasks.db.damaged-99").exists(), "the damaged file went aside");
    assert_eq!(store.generation(), 2);
    assert_eq!(store.at(1).and_then(|store| store.load_workspace("ws-1")).unwrap_err(), StoreError::Stale { generation: 2 });
}

#[test]
fn a_call_made_for_a_file_since_replaced_is_refused_on_entry_and_nothing_lands() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, at) = damaged_with_backup(dir.path());
    store.restore_backup(at, 99).unwrap();
    let stale = StoreError::Stale { generation: 2 };
    let write = change("r1", board_change("b1", 1, 3, vec![]));
    assert_eq!(store.at(1).and_then(|store| store.apply(&write)).unwrap_err(), stale);
    assert_eq!(store.at(1).and_then(|store| store.drop_workspace("ws-1")).unwrap_err(), stale);
    assert_eq!(store.at(1).and_then(|store| store.load_workspace("ws-1")).unwrap_err(), stale);
    assert_eq!(store.at(3).and_then(|store| store.load_workspace("ws-1")).unwrap_err(), stale, "nor a file not yet in place");
    let kept = held(&mut store, "b1");
    assert_eq!((kept.rev, kept.tasks.len()), (1, 2), "nothing written, nothing deleted");
    // Under the file in place, the same call goes through.
    store.at(2).unwrap().apply(&write).unwrap();
    assert_eq!(rev_of(&mut store, "b1"), 2);
}

#[test]
fn the_store_s_connection_waits_for_the_disk_before_a_write_is_answered() {
    use diesel::prelude::*;
    #[derive(diesel::QueryableByName)]
    struct Synchronous {
        #[diesel(sql_type = diesel::sql_types::Integer)]
        synchronous: i32,
    }
    let dir = tempfile::tempdir().unwrap();
    let mut conn = db::open(&dir.path().join("tasks.db")).unwrap();
    let mode: Vec<Synchronous> = diesel::sql_query("PRAGMA synchronous").load(&mut conn).unwrap();
    assert_eq!(mode[0].synchronous, 2, "FULL");
}

#[test]
fn a_restore_candidate_that_fails_its_check_is_removed_before_anything_moves() {
    let dir = tempfile::tempdir().unwrap();
    let staged = dir.path().join("tasks.db.restoring");
    let built = db::stage(&staged, |path| {
        std::fs::write(path, b"half a copy").unwrap();
        Ok(())
    });
    assert!(built.is_err());
    assert!(!staged.exists());
}

fn remove_database(root: &Path) {
    for name in ["tasks.db", "tasks.db-wal", "tasks.db-shm"] {
        let _ = std::fs::remove_file(root.join(name));
    }
}

#[test]
fn a_missing_database_beside_its_backups_is_never_created_empty_in_silence() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let taken = backup_if_due(&mut store, 1).unwrap().unwrap();
    drop(store);
    remove_database(dir.path());
    let mut store = Store::open(dir.path()).unwrap();
    let StoreStatus::Missing { backups, .. } = store.status().unwrap() else { panic!("not missing") };
    assert_eq!(backups, vec![taken.at]);
    assert!(matches!(store.load_workspace("ws-1"), Err(StoreError::Missing { .. })));
    assert!(!dir.path().join("tasks.db").exists());
    // The person restores the backup: every board is back.
    store.restore_backup(taken.at, 99).unwrap();
    assert_eq!(held(&mut store, "b1").tasks.len(), 2);
}

#[test]
fn a_missing_or_damaged_database_with_no_backup_is_started_empty_by_the_person_only() {
    let dir = tempfile::tempdir().unwrap();
    drop(active_store(dir.path()));
    let garbage = b"garbage that is not sqlite at all, for sure";
    std::fs::write(dir.path().join("tasks.db"), garbage).unwrap();
    let _ = std::fs::remove_file(dir.path().join("tasks.db-wal"));
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.status().unwrap(), StoreStatus::Damaged { error: read(&mut store, "b1").unwrap_err(), backups: vec![] });
    store.start_empty(5).unwrap();
    // A new database, the source at once, holding no board yet.
    assert_eq!(store.status().unwrap(), StoreStatus::Ready);
    assert_eq!(store.load_workspace("ws-1").unwrap(), None);
    assert_eq!(std::fs::read(dir.path().join("tasks.db.damaged-5")).unwrap(), garbage);
    drop(store);
    // Gone again: the copy set aside says there was a database here.
    remove_database(dir.path());
    let mut store = Store::open(dir.path()).unwrap();
    assert!(matches!(store.status().unwrap(), StoreStatus::Missing { backups, .. } if backups.is_empty()));
    store.start_empty(6).unwrap();
    assert_eq!(store.status().unwrap(), StoreStatus::Ready);
    // A healthy one is not started over.
    assert_eq!(store.start_empty(7), Err(StoreError::NotReplaceable));
}

#[test]
fn a_healthy_database_is_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    let taken = backup_if_due(&mut store, 1).unwrap().unwrap();
    assert_eq!(store.restore_backup(taken.at, 99), Err(StoreError::NotReplaceable));
    assert!(!dir.path().join("tasks.db.damaged-99").exists());
    assert_eq!(held(&mut store, "b1").tasks.len(), 2);
}

fn store_backup_named(root: &Path, at: i64) -> std::path::PathBuf {
    root.join("backups").join(format!("tasks-{at}.db"))
}

/// The step the disk's refusal names, its words leading with the place.
fn step_of<T: std::fmt::Debug>(outcome: Result<T>, place: &Path) -> DiskStep {
    match outcome {
        Err(StoreError::Io { step, detail }) => {
            assert!(detail.starts_with(&place.display().to_string()), "{detail}");
            step
        }
        other => panic!("expected the disk's refusal, got {other:?}"),
    }
}

#[test]
fn a_backup_the_disk_will_not_put_in_place_or_let_go_of_says_which() {
    let dir = tempfile::tempdir().unwrap();
    let _store = active_store(dir.path());
    let db = dir.path().join("tasks.db");
    let backups = dir.path().join(backup::BACKUP_DIR);
    // Its name is taken by a folder with something in it.
    let taken = store_backup_named(dir.path(), 5);
    std::fs::create_dir_all(taken.join("kept")).unwrap();
    assert_eq!(step_of(backup::take(&db, &backups, 5), &taken), DiskStep::PlaceCopy);
    std::fs::remove_dir_all(&taken).unwrap();
    // The oldest of four, to go past the count kept, is a folder.
    let oldest = store_backup_named(dir.path(), 1);
    std::fs::create_dir_all(oldest.join("kept")).unwrap();
    for at in [2, 3] {
        std::fs::write(store_backup_named(dir.path(), at), b"a copy").unwrap();
    }
    assert_eq!(step_of(backup::take(&db, &backups, 4), &oldest), DiskStep::RemoveBackup);
}

#[test]
fn a_backup_that_fails_its_check_never_enters_the_set() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = active_store(dir.path());
    backup_if_due(&mut store, 1).unwrap().unwrap();
    store.apply(&change("r1", board_change("b1", 1, 3, vec![]))).unwrap();
    backup_if_due(&mut store, 1 + backup::BACKUP_EVERY_MS).unwrap().unwrap();
    store.apply(&change("r2", board_change("b1", 2, 3, vec![]))).unwrap();
    backup_if_due(&mut store, 1 + 2 * backup::BACKUP_EVERY_MS).unwrap().unwrap();
    let before = backup::list(&store.backup_dir()).unwrap();
    assert_eq!(before.len(), 3);
    // A fourth, newer copy that is not a database: refused, the three untouched.
    let candidate = store.backup_dir().join("candidate.tmp");
    std::fs::write(&candidate, b"half a copy").unwrap();
    assert!(backup::admit(&candidate, &store.backup_dir(), 9 * backup::BACKUP_EVERY_MS).is_err());
    assert_eq!(backup::list(&store.backup_dir()).unwrap(), before);
    assert!(!candidate.exists());
}

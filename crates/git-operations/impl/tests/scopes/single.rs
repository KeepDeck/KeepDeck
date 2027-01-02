use super::{command, git, roots, target, GitOperations};
use keepdeck_git_operations::domain::wire::{
    GitConflictOutcome as Outcome, GitFailure, GitIndexRecovery, GitIntegrationKind as Kind, GitIntegrationPlan,
    GitPlanRequest, GitRelation, GitStartRequest,
};
use keepdeck_git_operations::infrastructure::Write;
use std::{fs, path::Path, sync::Arc};
use uuid::Uuid;

fn read(root: &Path, args: &[&str]) -> String {
    let output = command(root).args(args).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit(root: &Path, name: &str, text: &str) -> String {
    fs::write(root.join(name), text).unwrap();
    git(root, &["add", name]);
    git(root, &["commit", "-qm", text]);
    read(root, &["rev-parse", "HEAD"])
}

fn init(root: &Path) -> String {
    fs::create_dir(root).unwrap();
    git(root, &["init", "-qb", "main"]);
    git(root, &["config", "user.name", "Writer"]);
    git(root, &["config", "user.email", "writer@example.invalid"]);
    git(root, &["config", "core.editor", "touch editor-ran"]);
    commit(root, "file", "base")
}

struct Session {
    ops: GitOperations,
    owner: String,
    scope: String,
    recovery: Option<GitIndexRecovery>,
}

impl Session {
    async fn open(root: &Path) -> Self {
        let state = roots(root);
        let ops = GitOperations::start(
            |_| None,
            |_, _, _| unreachable!(),
            root.parent().unwrap().join("journal"),
            |_, _, write, publish| {
                assert!(matches!(write, Write::Shared(_, _) | Write::Resolution(_)));
                publish()
            },
            move || state.clone(),
            |_, _| None,
        );
        let owner = ops.bind().unwrap();
        let found = ops.discover(owner.clone(), target(), 1).await.unwrap();
        Self {
            ops,
            owner,
            scope: found.scope,
            recovery: found.recovery,
        }
    }

    async fn preview(
        &self,
        kind: Kind,
        target: &str,
        mainline: Option<&str>,
        attempt: u64,
    ) -> Result<Arc<GitIntegrationPlan>, GitFailure> {
        let version = self
            .ops
            .snapshot(self.owner.clone(), self.scope.clone())
            .await
            .unwrap()
            .version;
        self.ops
            .plan_integration(
                self.owner.clone(),
                self.scope.clone(),
                GitPlanRequest {
                    version,
                    attempt,
                    target: target.into(),
                    kind,
                    reference: None,
                    rewrite: None,
                    mainline: mainline.map(str::to_owned),
                },
            )
            .await
    }

    async fn start(&self, plan: &GitIntegrationPlan) -> Result<Outcome, GitFailure> {
        self.ops
            .start_plan(
                self.owner.clone(),
                self.scope.clone(),
                GitStartRequest {
                    id: Uuid::new_v4().to_string(),
                    token: plan.token.clone(),
                },
            )
            .await
    }
}

#[tokio::test]
async fn picks_and_reverts_one_commit_and_cleans_up_both_empty_results() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    init(root);
    git(root, &["checkout", "-qb", "source"]);
    let source = commit(root, "file", "applied");
    git(root, &["checkout", "-q", "main"]);
    let dest = commit(root, "other", "stay");
    for (index, (kind, expected, body)) in [
        (Kind::CherryPick, Outcome::Completed, "applied"),
        (Kind::CherryPick, Outcome::Empty, "applied"),
        (Kind::Revert, Outcome::Completed, "base"),
        (Kind::Revert, Outcome::Empty, "base"),
    ]
    .into_iter()
    .enumerate()
    {
        let session = Session::open(root).await;
        let plan = session
            .preview(kind, &source, None, index as u64 + 1)
            .await
            .unwrap();
        assert_eq!(plan.branch, "main");
        assert_eq!(plan.relation, GitRelation::Single);
        assert_eq!(plan.commits[0].oid, source);
        assert_eq!(session.start(&plan).await, Ok(expected));
        assert_eq!(session.start(&plan).await, Err(GitFailure::Stale));
        drop(session);
        assert!(matches!(
            Session::open(root).await.recovery,
            Some(GitIndexRecovery::Integration {
                operation,
                empty,
                stopped: false,
                ..
            }) if operation == kind && empty == (expected == Outcome::Empty).then_some(true)
        ));
        assert_eq!(read(root, &["show", "main:file"]), body);
        let reference = if expected == Outcome::Completed {
            "main^"
        } else {
            "main"
        };
        assert_eq!(read(root, &["rev-parse", reference]), plan.head);
        for marker in [
            "AUTO_MERGE",
            "MERGE_MSG",
            "REVERT_HEAD",
            "CHERRY_PICK_HEAD",
            "sequencer",
        ] {
            assert!(!root.join(".git").join(marker).exists(), "{marker}");
        }
    }
    assert_eq!(read(root, &["rev-parse", "main^^"]), dest);
    assert!(!root.join("editor-ran").exists());
}

#[tokio::test]
async fn merge_pick_protects_ignored_files_and_directories_against_each_mainline() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let base = init(root);
    git(root, &["checkout", "-qb", "right"]);
    let second = commit(root, "settings.local", "from right");
    git(root, &["checkout", "-qb", "left", &base]);
    let first = commit(root, "one", "from left");
    git(root, &["merge", "-q", "--no-edit", "right"]);
    let merge = read(root, &["rev-parse", "HEAD"]);
    git(root, &["checkout", "-q", "main"]);
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/exclude"), "settings.local\none\n").unwrap();
    let session = Session::open(root).await;
    for (attempt, parent, path) in [(1, &first, "settings.local"), (4, &second, "one")] {
        let plan = session
            .preview(Kind::CherryPick, &merge, Some(parent), attempt)
            .await
            .unwrap();
        let ignored = root.join(path);
        fs::write(&ignored, b"local\0data").unwrap();
        assert_eq!(session.start(&plan).await, Err(GitFailure::OperationDirty));
        assert_eq!(fs::read(&ignored).unwrap(), b"local\0data");
        assert_eq!(
            session.preview(Kind::CherryPick, &merge, Some(parent), attempt + 1).await,
            Err(GitFailure::OperationDirty)
        );
        fs::remove_file(&ignored).unwrap();
        fs::create_dir(&ignored).unwrap();
        fs::write(ignored.join("keep"), "local").unwrap();
        assert_eq!(
            session.preview(Kind::CherryPick, &merge, Some(parent), attempt + 2).await,
            Err(GitFailure::OperationDirty)
        );
        assert_eq!(fs::read(ignored.join("keep")).unwrap(), b"local");
        fs::remove_dir_all(&ignored).unwrap();
        assert_eq!(read(root, &["rev-parse", "HEAD"]), base);
        assert!(!root.join(".git/CHERRY_PICK_HEAD").exists());
    }
}

#[tokio::test]
async fn merge_revert_protects_ignored_content_at_a_deleted_path_for_the_selected_parent() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    init(root);
    commit(root, "settings.local", "tracked");
    git(root, &["checkout", "-qb", "side"]);
    git(root, &["rm", "-q", "settings.local"]);
    git(root, &["commit", "-qm", "remove settings"]);
    let second = read(root, &["rev-parse", "HEAD"]);
    git(root, &["checkout", "-q", "main"]);
    let first = commit(root, "one", "from left");
    git(root, &["merge", "-q", "--no-edit", "side"]);
    let merge = read(root, &["rev-parse", "HEAD"]);
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/exclude"), "settings.local\n").unwrap();
    let session = Session::open(root).await;
    let plan = session.preview(Kind::Revert, &merge, Some(&first), 1).await.unwrap();
    let settings = root.join("settings.local");
    fs::write(&settings, "local").unwrap();
    assert_eq!(session.start(&plan).await, Err(GitFailure::OperationDirty));
    assert_eq!(read(root, &["rev-parse", "HEAD"]), merge);
    assert_eq!(fs::read(&settings).unwrap(), b"local");
    assert_eq!(
        session.preview(Kind::Revert, &merge, Some(&first), 2).await,
        Err(GitFailure::OperationDirty)
    );
    let plan = session.preview(Kind::Revert, &merge, Some(&second), 3).await.unwrap();
    assert_eq!(session.start(&plan).await, Ok(Outcome::Completed));
    assert_eq!(fs::read(&settings).unwrap(), b"local");
    assert!(!root.join("one").exists());
}

#[tokio::test]
async fn merge_requires_an_exact_mainline_and_rechecks_the_destination() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let base = init(root);
    git(root, &["checkout", "-qb", "topic"]);
    let second = commit(root, "two", "from topic");
    git(root, &["checkout", "-qb", "left", &base]);
    let first = commit(root, "one", "from left");
    git(root, &["merge", "-q", "--no-edit", "topic"]);
    let merge = read(root, &["rev-parse", "HEAD"]);
    git(root, &["checkout", "-q", "main"]);
    let session = Session::open(root).await;
    for (attempt, parent) in [(1, None), (2, Some(base.as_str()))] {
        assert_eq!(
            session
                .preview(Kind::CherryPick, &merge, parent, attempt)
                .await,
            Err(GitFailure::OperationUnsupported)
        );
    }
    let old = session
        .preview(Kind::CherryPick, &merge, Some(&first), 3)
        .await
        .unwrap();
    fs::write(root.join("file"), "mine").unwrap();
    assert_eq!(session.start(&old).await, Err(GitFailure::Stale));
    assert_eq!(
        session.preview(Kind::Revert, &merge, Some(&first), 4).await,
        Err(GitFailure::OperationDirty)
    );
    assert_eq!(read(root, &["rev-parse", "main"]), base);
    fs::write(root.join("file"), "base").unwrap();
    let plan = session
        .preview(Kind::CherryPick, &merge, Some(&second), 5)
        .await
        .unwrap();
    assert_eq!(session.start(&plan).await, Ok(Outcome::Completed));
    assert!(root.join("one").exists());
    assert!(!root.join("two").exists());
}

use keepdeck_git_operations::domain::wire::{
    GitConflictAction as Action, GitConflictActionRequest, GitConflictChoice, GitStopMatch,
};

impl Session {
    async fn control(&self, action: Action, attempt: u64) -> Result<Outcome, GitFailure> {
        let version = self
            .ops
            .snapshot(self.owner.clone(), self.scope.clone())
            .await
            .unwrap()
            .version;
        self.ops
            .apply_conflict(
                self.owner.clone(),
                self.scope.clone(),
                GitConflictActionRequest {
                    id: Uuid::new_v4().to_string(),
                    version,
                    action,
                    attempt,
                    token: None,
                },
            )
            .await
    }
}

async fn stopped(root: &Path, kind: Kind) -> String {
    let base = init(root);
    git(root, &["checkout", "-qb", "side"]);
    let change = commit(root, "file", "incoming");
    let start = if kind == Kind::Revert { &change } else { &base };
    git(root, &["checkout", "-q", "main"]);
    git(root, &["reset", "--hard", start]);
    let original = commit(root, "file", "local");
    let session = Session::open(root).await;
    let plan = session.preview(kind, &change, None, 1).await.unwrap();
    assert_eq!(session.start(&plan).await, Ok(Outcome::Conflict));
    assert_eq!(read(root, &["rev-parse", "HEAD"]), original);
    original
}

#[tokio::test]
async fn cherry_pick_continue_keeps_hash_subject_and_body_without_git_conflict_notes() {
    for message in ["#123 update", "#123 update\n\nDetails\n# original line"] {
        let home = tempfile::tempdir().unwrap();
        let root = &home.path().join("repo");
        init(root);
        git(root, &["checkout", "-qb", "side"]);
        commit(root, "file", "incoming");
        git(root, &["commit", "--amend", "--cleanup=verbatim", "-qm", message]);
        let change = read(root, &["rev-parse", "HEAD"]);
        git(root, &["checkout", "-q", "main"]);
        let original = commit(root, "file", "local");
        let session = Session::open(root).await;
        let plan = session.preview(Kind::CherryPick, &change, None, 1).await.unwrap();
        assert_eq!(session.start(&plan).await, Ok(Outcome::Conflict));
        drop(session);
        let session = Session::open(root).await;
        assert_eq!(
            session.control(Action::Resolve {
                index: 0,
                choice: GitConflictChoice::Theirs,
            }, 1).await,
            Ok(Outcome::Completed)
        );
        assert_eq!(session.control(Action::Continue, 2).await, Ok(Outcome::Completed));
        assert_eq!(read(root, &["rev-parse", "HEAD^"]), original);
        assert_eq!(read(root, &["log", "-1", "--format=%B"]), message);
        assert_eq!(read(root, &["show", "HEAD:file"]), "incoming");
        assert!(!root.join("editor-ran").exists());
    }
}

#[tokio::test]
async fn cherry_pick_and_revert_continue_only_a_recorded_resolution_after_restart() {
    for kind in [Kind::CherryPick, Kind::Revert] {
        let home = tempfile::tempdir().unwrap();
        let root = &home.path().join("repo");
        let original = stopped(root, kind).await;
        let session = Session::open(root).await;
        let snap = session
            .ops
            .snapshot(session.owner.clone(), session.scope.clone())
            .await
            .unwrap();
        assert_eq!(
            snap.repository.unwrap().stop_match,
            Some(GitStopMatch::Start)
        );
        assert_eq!(
            session.control(Action::Continue, 1).await,
            Err(GitFailure::OperationUnresolved)
        );
        assert_eq!(
            session
                .control(
                    Action::Resolve {
                        index: 0,
                        choice: GitConflictChoice::Theirs
                    },
                    2
                )
                .await,
            Ok(Outcome::Completed)
        );
        assert_eq!(
            session.control(Action::Continue, 3).await,
            Ok(Outcome::Completed)
        );
        assert_eq!(read(root, &["rev-parse", "HEAD^"]), original);
        assert_eq!(
            read(root, &["show", "HEAD:file"]),
            if kind == Kind::CherryPick {
                "incoming"
            } else {
                "base"
            }
        );
        assert_eq!(read(root, &["status", "--short"]), "");
        assert!(!root.join("editor-ran").exists());
    }
}

#[tokio::test]
async fn single_abort_restores_only_the_unmodified_stop_and_never_runs_a_foreign_sequence() {
    for kind in [Kind::CherryPick, Kind::Revert] {
        let home = tempfile::tempdir().unwrap();
        let root = &home.path().join("repo");
        let original = stopped(root, kind).await;
        let session = Session::open(root).await;
        if kind == Kind::CherryPick {
            let seq = root.join(".git/sequencer");
            fs::create_dir(&seq).unwrap();
            fs::write(seq.join("todo"), "exec touch injected\n").unwrap();
            assert!(session.control(Action::Continue, 1).await.is_err());
            assert!(!root.join("injected").exists());
            fs::remove_dir_all(seq).unwrap();
            assert_eq!(
                session.control(Action::Abort, 2).await,
                Ok(Outcome::Completed)
            );
            assert_eq!(read(root, &["status", "--short"]), "");
            assert_eq!(fs::read_to_string(root.join("file")).unwrap(), "local");
        } else {
            fs::write(root.join("file"), "keep my work").unwrap();
            assert_eq!(
                session.control(Action::Abort, 1).await,
                Err(GitFailure::OperationDirty)
            );
            assert_eq!(
                fs::read_to_string(root.join("file")).unwrap(),
                "keep my work"
            );
            fs::write(root.join(".git/MERGE_MSG"), "other").unwrap();
            assert_eq!(
                session.control(Action::Abort, 2).await,
                Err(GitFailure::OperationUnsupported)
            );
        }
        assert_eq!(read(root, &["rev-parse", "HEAD"]), original);
    }
}

#[tokio::test]
async fn abort_protects_a_restored_path_but_preserves_an_unrelated_ignored_cache() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    init(root);
    fs::create_dir(root.join("other")).unwrap();
    commit(root, "other/foo", "unchanged");
    commit(root, "settings.local", "tracked");
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/exclude"), "settings.local\nother/cache\n").unwrap();
    git(root, &["checkout", "-qb", "side"]);
    git(root, &["rm", "-q", "settings.local"]);
    let change = commit(root, "file", "incoming");
    git(root, &["checkout", "-q", "main"]);
    let head = commit(root, "file", "local");
    let cache = root.join("other/cache");
    fs::write(&cache, "preserve").unwrap();
    let session = Session::open(root).await;
    let plan = session.preview(Kind::CherryPick, &change, None, 1).await.unwrap();
    assert_eq!(session.start(&plan).await, Ok(Outcome::Conflict));
    let settings = root.join("settings.local");
    assert!(!settings.exists());
    fs::write(&settings, "ignored").unwrap();
    assert_eq!(
        session.control(Action::Abort, 1).await,
        Err(GitFailure::OperationDirty)
    );
    assert_eq!(fs::read(&settings).unwrap(), b"ignored");
    assert_eq!(fs::read(&cache).unwrap(), b"preserve");
    fs::remove_file(&settings).unwrap();
    assert_eq!(session.control(Action::Abort, 2).await, Ok(Outcome::Completed));
    assert_eq!(read(root, &["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read(&settings).unwrap(), b"tracked");
    assert_eq!(fs::read(&cache).unwrap(), b"preserve");
    assert_eq!(fs::read(root.join("file")).unwrap(), b"local");
    assert_eq!(read(root, &["status", "--short"]), "");
}

#[tokio::test]
async fn resolving_to_ours_drops_the_empty_pick_without_a_commit() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let original = stopped(root, Kind::CherryPick).await;
    let session = Session::open(root).await;
    assert_eq!(
        session
            .control(
                Action::Resolve {
                    index: 0,
                    choice: GitConflictChoice::Ours
                },
                1
            )
            .await,
        Ok(Outcome::Completed)
    );
    assert_eq!(
        session.control(Action::Continue, 2).await,
        Ok(Outcome::Empty)
    );
    assert_eq!(read(root, &["rev-parse", "HEAD"]), original);
    assert!(!root.join(".git/CHERRY_PICK_HEAD").exists());
    drop(session);
    assert!(matches!(
        Session::open(root).await.recovery,
        Some(GitIndexRecovery::Conflict {
            action: Action::Continue,
            empty: Some(true),
            stopped: false,
            ..
        })
    ));
}

#[tokio::test]
async fn merge_revert_resolves_against_the_selected_mainline_parent() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    init(root);
    git(root, &["checkout", "-qb", "side"]);
    let second = commit(root, "two", "second parent");
    git(root, &["checkout", "-q", "main"]);
    commit(root, "file", "first parent");
    git(root, &["merge", "--no-edit", "side"]);
    let merge = read(root, &["rev-parse", "HEAD"]);
    let head = commit(root, "file", "new head");
    let session = Session::open(root).await;
    let plan = session
        .preview(Kind::Revert, &merge, Some(&second), 1)
        .await
        .unwrap();
    assert_eq!(session.start(&plan).await, Ok(Outcome::Conflict));
    assert_eq!(
        session
            .control(
                Action::Resolve {
                    index: 0,
                    choice: GitConflictChoice::Theirs
                },
                1
            )
            .await,
        Ok(Outcome::Completed)
    );
    assert_eq!(
        session.control(Action::Continue, 2).await,
        Ok(Outcome::Completed)
    );
    assert_eq!(read(root, &["rev-parse", "HEAD^"]), head);
    assert_eq!(read(root, &["show", "HEAD:file"]), "base");
    assert_eq!(read(root, &["show", "HEAD:two"]), "second parent");
}

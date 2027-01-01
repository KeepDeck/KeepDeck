use super::{command, git, roots, target, GitOperations};
use keepdeck_git_operations::domain::wire::{
    GitConflictOutcome, GitFailure, GitIndexRecovery, GitIndexStatus, GitResetAction, GitResetMode,
    GitResetRequest, GitStartRequest,
};
use keepdeck_git_operations::infrastructure::Write;
use std::{fs, path::Path};
use uuid::Uuid;

async fn open(
    dir: &Path,
    home: &Path,
    branches: &'static [&'static str],
) -> (GitOperations, String, String, Option<GitIndexRecovery>) {
    let state = roots(dir);
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.join("journal.json"),
        move |_, _, write, publish| {
            let Write::Shared(_, claim) = write else {
                panic!("expected shared permit")
            };
            assert_eq!(claim.names, branches);
            assert!(!claim.changes_attachment);
            assert!(claim.updates_tip);
            publish()
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops.discover(owner.clone(), target(), 1).await.unwrap();
    (ops, owner, scope.scope, scope.recovery)
}

fn fixture(dir: &Path) -> String {
    git(dir, &["init", "-qb", "main"]);
    for value in ["old", "new"] {
        fs::write(dir.join("file"), value).unwrap();
        git(dir, &["add", "file"]);
        git(dir, &["commit", "-qm", value]);
    }
    fs::write(dir.join("file"), "staged").unwrap();
    git(dir, &["add", "file"]);
    fs::write(dir.join("file"), "working").unwrap();
    let output = command(dir).args(["rev-parse", "HEAD^"]).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[tokio::test]
async fn reset_uses_one_grant_and_recovers_outside_the_rotating_receipt_even_at_capacity() {
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dir = repo.path();
    let oid = fixture(dir);
    let id = Uuid::new_v4().to_string();
    {
        let (ops, owner, scope, _) = open(dir, home.path(), &["main"]).await;
        let version = ops
            .snapshot(owner.clone(), scope.clone())
            .await
            .unwrap()
            .version;
        let plan = |mode, attempt| {
            ops.plan_reset(
                owner.clone(),
                scope.clone(),
                GitResetRequest {
                    version: version.clone(),
                    attempt,
                    action: GitResetAction::Reset {
                        oid: oid.clone(),
                        mode,
                    },
                },
            )
        };
        let start = |token| {
            ops.start_plan(
                owner.clone(),
                scope.clone(),
                GitStartRequest {
                    id: id.clone(),
                    token,
                },
            )
        };
        let stale = plan(GitResetMode::Soft, 1).await.unwrap();
        let approved = plan(GitResetMode::Hard, 2).await.unwrap();
        assert!(approved.changes);
        assert_eq!(start(stale.token.clone()).await, Err(GitFailure::Stale));
        assert_eq!(
            start(approved.token.clone()).await,
            Ok(GitConflictOutcome::Completed)
        );
        assert_eq!(start(approved.token.clone()).await, Err(GitFailure::Stale));
        assert_eq!(fs::read(dir.join("file")).unwrap(), b"old");
    }
    {
        let (ops, owner, scope, recovery) = open(dir, home.path(), &["main"]).await;
        let snap = ops.snapshot(owner.clone(), scope.clone()).await.unwrap();
        assert!(
            matches!(recovery, Some(GitIndexRecovery::Reset { point, status: GitIndexStatus::Applied, .. }) if point == id)
        );
        let p = ops
            .plan_reset(
                owner.clone(),
                scope.clone(),
                GitResetRequest {
                    version: snap.version,
                    attempt: 1,
                    action: GitResetAction::Reset {
                        oid,
                        mode: GitResetMode::Soft,
                    },
                },
            )
            .await
            .unwrap();
        assert!(!p.changes && !p.token.is_empty());
        assert_eq!(
            ops.start_plan(
                owner,
                scope,
                GitStartRequest {
                    id: Uuid::new_v4().to_string(),
                    token: p.token.clone()
                }
            )
            .await,
            Err(GitFailure::Stale)
        );
    }
    // Simulate journal rotation and a failed reservation in another checkout.
    fs::remove_file(home.path().join("journal.json")).unwrap();
    let archive = home.path().join("journal.reset");
    for i in 0..127 {
        fs::write(archive.join(format!(".incomplete-{i}")), b"").unwrap();
    }
    let (ops, owner, scope, _) = open(dir, home.path(), &["main"]).await;
    let version = ops
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap()
        .version;
    let points = ops
        .reset_points(owner.clone(), scope.clone(), version.clone())
        .await
        .unwrap();
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].id, id);
    let p = ops
        .plan_reset(
            owner.clone(),
            scope.clone(),
            GitResetRequest {
                version,
                attempt: 1,
                action: GitResetAction::Restore { id },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        ops.start_plan(
            owner.clone(),
            scope.clone(),
            GitStartRequest {
                id: Uuid::new_v4().to_string(),
                token: p.token.clone()
            }
        )
        .await,
        Ok(GitConflictOutcome::Completed)
    );
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"working");
    let version = ops
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap()
        .version;
    let p = ops
        .plan_reset(
            owner.clone(),
            scope.clone(),
            GitResetRequest {
                version,
                attempt: 2,
                action: GitResetAction::Reset {
                    oid: points[0].after.clone(),
                    mode: GitResetMode::Hard,
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        ops.start_plan(
            owner,
            scope,
            GitStartRequest {
                id: Uuid::new_v4().to_string(),
                token: p.token.clone()
            }
        )
        .await,
        Err(GitFailure::ResetStorageFull)
    );
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"working");
}

#[tokio::test]
async fn discard_recovers_a_partial_index_after_restart_and_exports_while_locked() {
    use keepdeck_git_operations::domain::wire::{
        GitDiscardAction, GitDiscardKind, GitDiscardRequest, GitName, GitRecoveryExport,
        GitRecoveryKind,
    };
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dir = repo.path();
    fixture(dir);
    fs::write(dir.join("neighbour"), "private").unwrap();
    let service = || {
        let state = roots(dir);
        GitOperations::start(
            |_| None,
            |_, _, _| unreachable!(),
            home.path().join("journal.json"),
            |_, _, write, publish| {
                assert!(matches!(write, Write::Index(_)));
                publish()
            },
            move || state.clone(),
            |_, _| None,
        )
    };
    let start = |token| GitStartRequest { id: Uuid::new_v4().to_string(), token };
    {
        let ops = service();
        let owner = ops.bind().unwrap();
        let scope = ops.discover(owner.clone(), target(), 1).await.unwrap().scope;
        let version = ops.snapshot(owner.clone(), scope.clone()).await.unwrap().version;
        let plan = ops.plan_discard(owner.clone(), scope.clone(), GitDiscardRequest {
            version, attempt: 1,
            action: GitDiscardAction::Discard { paths: vec![GitName::Text("file".into())] },
        }).await.unwrap();
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].before.as_ref().unwrap().bytes, 7);
        assert_eq!(plan.files[0].after.as_ref().unwrap().bytes, 6);
        assert_eq!(fs::read(dir.join("file")).unwrap(), b"working");
        let run = || ops.start_plan(owner.clone(), scope.clone(), start(plan.token.clone()));
        assert_eq!(run().await, Ok(GitConflictOutcome::Completed));
        assert_eq!(run().await, Err(GitFailure::Stale));
        assert_eq!(fs::read(dir.join("file")).unwrap(), b"staged");
    }
    git(dir, &["status", "--short"]);
    let index = fs::read(dir.join(".git/index")).unwrap();
    let lock = dir.join(".git/index.lock");
    fs::write(&lock, "other").unwrap();
    let ops = service();
    let owner = ops.bind().unwrap();
    let opened = ops.discover(owner.clone(), target(), 1).await.unwrap();
    assert_eq!(opened.index_locked, Some(true));
    let Some(GitIndexRecovery::Discard {
        operation: GitDiscardKind::Discard, point, status: GitIndexStatus::Applied, ..
    }) = opened.recovery else { panic!("missing discard receipt") };
    let scope = opened.scope;
    let version = ops.snapshot(owner.clone(), scope.clone()).await.unwrap().version;
    let points = ops.discard_points(owner.clone(), scope.clone(), version.clone()).await.unwrap();
    assert_eq!(points[0].id, point);
    let output = ops.export_recovery(owner.clone(), scope.clone(), GitRecoveryExport {
        kind: GitRecoveryKind::Discard, version: version.clone(), id: point.clone(),
    }, home.path().to_owned()).await.unwrap();
    assert_eq!(fs::read(home.path().join(output).join("working-0.bin")).unwrap(), b"working");
    assert_eq!(fs::read(&lock).unwrap(), b"other");
    fs::remove_file(lock).unwrap();
    let plan = ops.plan_discard(owner.clone(), scope.clone(), GitDiscardRequest {
        version, attempt: 1, action: GitDiscardAction::Restore { id: point },
    }).await.unwrap();
    assert_eq!(ops.start_plan(owner, scope, start(plan.token.clone())).await,
        Ok(GitConflictOutcome::Completed));
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"working");
    assert_eq!(fs::read(dir.join("neighbour")).unwrap(), b"private");
    assert_eq!(fs::read(dir.join(".git/index")).unwrap(), index);
}

#[tokio::test]
async fn refuse_archive_inside_a_different_checkout() {
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["init", "-q"]);
    refuse_storage(other.path()).await;
    assert!(!other.path().join("journal.reset").exists());
    let missing = other.path().join("missing");
    refuse_storage(&missing).await;
    assert!(!missing.exists());
}

#[tokio::test]
async fn refuse_a_linked_worktree_as_the_archive_directory() {
    use std::os::unix::fs::PermissionsExt;
    let other = tempfile::tempdir().unwrap();
    fixture(other.path());
    let home = tempfile::tempdir().unwrap();
    let archive = home.path().join("journal.reset");
    git(
        other.path(),
        &["worktree", "add", "--detach", archive.to_str().unwrap()],
    );
    fs::set_permissions(&archive, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(archive.join(".git").is_file());
    refuse_storage(home.path()).await;
    assert_eq!(fs::read_dir(archive).unwrap().count(), 2);
}

#[tokio::test]
async fn refuse_reset_journal_in_a_separate_git_dir_before_creating_its_parent() {
    let repo = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    let admin = external.path().join("admin");
    let oid = fixture(repo.path());
    // For a separate git-dir Git can list the admin path as the main worktree.
    // Detach so the branch occupancy guard does not reject the plan first.
    git(repo.path(), &["checkout", "-q", "--detach"]);
    git(
        repo.path(),
        &["init", "-q", "--separate-git-dir", admin.to_str().unwrap()],
    );
    assert!(repo.path().join(".git").is_file());
    let alias = external.path().join("alias");
    std::os::unix::fs::symlink(&admin, &alias).unwrap();
    let home = alias.join("missing");
    refuse_reset(repo.path(), oid, &home, &[]).await;
    assert!(!admin.join("missing").exists());
}

async fn refuse_storage(home: &Path) {
    let repo = tempfile::tempdir().unwrap();
    let oid = fixture(repo.path());
    refuse_reset(repo.path(), oid, home, &["main"]).await;
}

async fn refuse_reset(dir: &Path, oid: String, home: &Path, branches: &'static [&'static str]) {
    let (ops, owner, scope, _) = open(dir, home, branches).await;
    let version = ops
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap()
        .version;
    let p = ops
        .plan_reset(
            owner.clone(),
            scope.clone(),
            GitResetRequest {
                version,
                attempt: 1,
                action: GitResetAction::Reset {
                    oid,
                    mode: GitResetMode::Hard,
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        ops.start_plan(
            owner,
            scope,
            GitStartRequest {
                id: Uuid::new_v4().to_string(),
                token: p.token.clone()
            }
        )
        .await,
        Err(GitFailure::IndexJournal)
    );
    assert!(!home.join("journal.json").exists());
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"working");
}

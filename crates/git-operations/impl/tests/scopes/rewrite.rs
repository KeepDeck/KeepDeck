use super::{command, git, roots, target, GitOperations};
use keepdeck_git_operations::domain::wire::{
    GitConflictOutcome as Outcome, GitFailure, GitIntegrationKind, GitOperation, GitPlanRequest,
    GitRewriteAction as Action, GitRewriteRequest as Request, GitRewriteStatus as Status,
    GitRewriteStep, GitStartRequest,
};
use keepdeck_git_operations::infrastructure::Write;
use std::{fs, path::Path};
use uuid::Uuid;

fn read(root: &Path, args: &[&str]) -> String {
    let output = command(root).args(args).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn fixture(root: &Path) -> (String, Vec<GitRewriteStep>) {
    fs::create_dir(root).unwrap();
    git(root, &["init", "-qb", "main"]);
    git(root, &["config", "user.name", "Writer"]);
    git(root, &["config", "user.email", "writer@example.invalid"]);
    fs::write(root.join("keep"), "keep").unwrap();
    let change = |path, text| {
        fs::write(root.join(path), text).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", text]);
        read(root, &["rev-parse", "HEAD"])
    };
    let base = change("one", "base");
    let steps = [
        change("one", "first"),
        change("two", "second"),
        change("one", "third"),
    ]
    .into_iter()
    .map(|oid| GitRewriteStep {
        oid,
        action: Action::Pick,
        message: None,
    })
    .collect();
    (base, steps)
}

struct Session {
    ops: GitOperations,
    owner: String,
    scope: String,
}

impl Session {
    async fn open(root: &Path) -> Self {
        Self::with_attachment_change(root, true).await
    }

    async fn with_attachment_change(root: &Path, changes_attachment: bool) -> Self {
        let state = roots(root);
        let ops = GitOperations::start(
            |_| None,
            |_, _, _| unreachable!(),
            root.parent().unwrap().join("journal"),
            move |_, _, write, publish| {
                let Write::Shared(_, claim) = write else {
                    panic!("Expected a shared repository write permit");
                };
                assert_eq!(claim.changes_attachment, changes_attachment);
                if changes_attachment {
                    assert_eq!(claim.names, ["main"]);
                } else {
                    assert!(claim.names.is_empty());
                }
                publish()
            },
            move || state.clone(),
            |_, _| None,
        );
        let owner = ops.bind().unwrap();
        let scope = ops
            .discover(owner.clone(), target(), 1)
            .await
            .unwrap()
            .scope;
        Self { ops, owner, scope }
    }

    async fn status(&self) -> GitOperation {
        self.ops
            .snapshot(self.owner.clone(), self.scope.clone())
            .await
            .unwrap()
            .repository
            .unwrap()
            .operation
    }

    async fn preview(&self, base: &str, attempt: u64, req: Request) -> Result<String, GitFailure> {
        let version = self
            .ops
            .snapshot(self.owner.clone(), self.scope.clone())
            .await
            .unwrap()
            .version;
        let result = self
            .ops
            .plan_integration(
                self.owner.clone(),
                self.scope.clone(),
                GitPlanRequest {
                    mainline: None,
                    version,
                    attempt,
                    target: base.into(),
                    kind: GitIntegrationKind::Rebase,
                    reference: None,
                    rewrite: Some(req),
                },
            )
            .await?;
        Ok(result.token.clone())
    }

    async fn start(&self, id: &str, token: &str) -> Result<Outcome, GitFailure> {
        self.ops
            .start_plan(
                self.owner.clone(),
                self.scope.clone(),
                GitStartRequest {
                    id: id.into(),
                    token: token.into(),
                },
            )
            .await
    }
}

fn id() -> String {
    Uuid::new_v4().to_string()
}

#[tokio::test]
async fn rebase_hooks_are_checked_before_start_and_continue_but_do_not_prevent_abort() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let (base, mut steps) = fixture(root);
    steps[0].action = Action::Edit;
    let plan = || Request::Plan {
        steps: Some(steps.clone()),
    };
    let session = Session::open(root).await;
    let token = session.preview(&base, 1, plan()).await.unwrap();
    let hook = root.join(".git/hooks/pre-rebase");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    let install = || {
        fs::write(&hook, "#!/bin/sh\ntouch ran-hook\n").unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    };
    install();
    assert_eq!(
        session.start(&id(), &token).await,
        Err(GitFailure::OperationUnsupported)
    );
    assert_eq!(
        session.preview(&base, 2, plan()).await,
        Err(GitFailure::OperationUnsupported)
    );
    assert!(!home.path().join("journal").exists());
    fs::remove_file(&hook).unwrap();
    let token = session.preview(&base, 3, plan()).await.unwrap();
    let start = id();
    assert_eq!(session.start(&start, &token).await, Ok(Outcome::Paused));
    let resume = |abort| Request::Resume {
        id: start.clone(),
        abort,
        message: None,
    };
    let token = session.preview(&base, 4, resume(false)).await.unwrap();
    let journal = home.path().join("journal");
    let before = fs::read(&journal).unwrap();
    install();
    assert_eq!(
        session.start(&id(), &token).await,
        Err(GitFailure::OperationUnsupported)
    );
    assert_eq!(fs::read(&journal).unwrap(), before);
    let token = session.preview(&base, 5, resume(true)).await.unwrap();
    assert_eq!(session.start(&id(), &token).await, Ok(Outcome::Completed));
    assert_eq!(read(root, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert!(!root.join("ran-hook").exists());
}

#[tokio::test]
async fn empty_original_message_is_refused_before_detach_unless_reworded() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let (base, mut steps) = fixture(root);
    git(
        root,
        &["commit", "--amend", "--allow-empty-message", "-qm", ""],
    );
    let tip = read(root, &["rev-parse", "HEAD"]);
    steps[2].oid = tip.clone();
    let session = Session::open(root).await;
    let draft = session.preview(&base, 1, Request::Plan { steps: None }).await.unwrap();
    // A caller bypassing both the plugin and the host must not be able to
    // use a draft token, even with a fresh operation ID.
    assert_eq!(session.start(&id(), &draft).await, Err(GitFailure::Stale));
    assert_eq!(
        session
            .preview(
                &base,
                2,
                Request::Plan {
                    steps: Some(steps.clone())
                }
            )
            .await,
        Err(GitFailure::CommitMessage)
    );
    assert_eq!(read(root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(read(root, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert!(!home.path().join("journal").exists());
    steps[2].action = Action::Drop;
    let dropped = session
        .preview(&base, 3, Request::Plan { steps: Some(steps.clone()) })
        .await
        .unwrap();
    steps[2].action = Action::Pick;
    steps[2].message = Some("Reworded".into());
    let reworded = session
        .preview(&base, 4, Request::Plan { steps: Some(steps) })
        .await
        .unwrap();
    assert_eq!(session.start(&id(), &dropped).await, Err(GitFailure::Stale));
    assert_eq!(session.start(&id(), &reworded).await, Ok(Outcome::Completed));
    assert_eq!(read(root, &["log", "-1", "--format=%s"]), "Reworded");
    assert_eq!(read(root, &["show", "HEAD:one"]), "third");
}

#[tokio::test]
async fn edit_reopens_without_unmerged_files_and_commits_the_confirmed_message_and_index() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let (base, mut steps) = fixture(root);
    steps[0].action = Action::Edit;
    steps[1].action = Action::Fixup;
    steps[2].action = Action::Drop;
    let session = Session::open(root).await;
    let token = session
        .preview(&base, 1, Request::Plan { steps: Some(steps) })
        .await
        .unwrap();
    let original = id();
    assert_eq!(session.start(&original, &token).await, Ok(Outcome::Paused));
    assert_eq!(session.start(&id(), &token).await, Err(GitFailure::Stale));
    drop(session);
    let session = Session::open(root).await;
    assert!(
        matches!(session.status().await,GitOperation::Rewrite{status:Status::Paused{id,conflict:false,can_abort:true,..}} if id==original)
    );
    fs::remove_file(root.join("keep")).unwrap();
    assert!(session
        .preview(
            &base,
            1,
            Request::Resume {
                id: original.clone(),
                abort: true,
                message: None
            }
        )
        .await
        .is_err());
    assert!(!root.join("keep").exists());
    fs::write(root.join("keep"), "keep").unwrap();
    fs::write(root.join("one"), "edited").unwrap();
    git(root, &["add", "one"]);
    let notes = root.join("notes.tmp");
    fs::write(&notes, "local").unwrap();
    let journal = home.path().join("journal");
    let before = fs::read(&journal).unwrap();
    assert!(matches!(
        session.status().await,
        GitOperation::Rewrite {
            status: Status::Paused {
                can_continue: false,
                ..
            }
        }
    ));
    assert_eq!(
        session
            .preview(
                &base,
                2,
                Request::Resume {
                    id: original.clone(),
                    abort: false,
                    message: None,
                }
            )
            .await,
        Err(GitFailure::Stale)
    );
    assert_eq!(fs::read(&journal).unwrap(), before);
    assert_eq!(read(root, &["rev-parse", "HEAD"]), base);
    assert_eq!(fs::read(&notes).unwrap(), b"local");
    fs::remove_file(notes).unwrap();
    drop(session);
    let session = Session::open(root).await;
    let token = session
        .preview(
            &base,
            1,
            Request::Resume {
                id: original,
                abort: false,
                message: Some("Changed".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(session.start(&id(), &token).await, Ok(Outcome::Completed));
    assert_eq!(read(root, &["log", "-1", "--format=%s"]), "Changed");
    assert_eq!(read(root, &["show", "HEAD:one"]), "edited");
    assert_eq!(read(root, &["show", "HEAD:two"]), "second");
    assert_eq!(read(root, &["rev-parse", "main^"]), base);
    assert_eq!(session.status().await, GitOperation::None);
}

async fn conflict(root: &Path) -> (String, String, String) {
    let (base, mut steps) = fixture(root);
    let original = steps[2].oid.clone();
    steps.rotate_left(1);
    steps[2].action = Action::Drop;
    let session = Session::open(root).await;
    let token = session
        .preview(&base, 1, Request::Plan { steps: Some(steps) })
        .await
        .unwrap();
    let start = id();
    assert_eq!(session.start(&start, &token).await, Ok(Outcome::Conflict));
    assert_eq!(read(root, &["rev-parse", "main"]), original);
    (base, original, start)
}

#[tokio::test]
async fn conflict_after_a_group_reopens_and_continues_from_the_resolution() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let (base, _, start) = conflict(root).await;
    let session = Session::open(root).await;
    assert!(matches!(
        session.status().await,
        GitOperation::Rewrite {
            status: Status::Paused {
                group: 2,
                can_continue: false,
                conflict: true,
                ..
            }
        }
    ));
    fs::write(root.join("one"), "resolved").unwrap();
    git(root, &["add", "one"]);
    let token = session
        .preview(
            &base,
            1,
            Request::Resume {
                id: start,
                abort: false,
                message: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(session.start(&id(), &token).await, Ok(Outcome::Completed));
    assert_eq!(read(root, &["show", "main:one"]), "resolved");
    assert_eq!(read(root, &["log", "-2", "--format=%s"]), "third\nsecond");
    assert_eq!(read(root, &["rev-parse", "main^^"]), base);
}

#[tokio::test]
async fn abort_discards_only_an_unchanged_stop_and_reattaches_the_original_branch() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let (base, original, start) = conflict(root).await;
    let session = Session::open(root).await;
    let token = session
        .preview(
            &base,
            1,
            Request::Resume {
                id: start,
                abort: true,
                message: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(session.start(&id(), &token).await, Ok(Outcome::Completed));
    assert_eq!(read(root, &["rev-parse", "HEAD"]), original);
    assert_eq!(read(root, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(read(root, &["status", "--short"]), "");
}

#[tokio::test]
async fn dropping_a_prerequisite_of_a_deletion_leaves_an_abort_only_pause() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let (_, mut steps) = fixture(root);
    let base = steps[1].oid.clone();
    let mut prerequisite = steps.pop().unwrap();
    prerequisite.action = Action::Drop;
    git(root, &["rm", "-q", "one"]);
    git(root, &["commit", "-qm", "remove"]);
    let tip = read(root, &["rev-parse", "HEAD"]);
    let remove = GitRewriteStep {
        oid: tip.clone(),
        action: Action::Pick,
        message: None,
    };
    let session = Session::open(root).await;
    let token = session
        .preview(
            &base,
            1,
            Request::Plan {
                steps: Some(vec![prerequisite, remove]),
            },
        )
        .await
        .unwrap();
    let start = id();
    assert_eq!(session.start(&start, &token).await, Ok(Outcome::Paused));
    assert_eq!(read(root, &["rev-parse", "main"]), tip);
    assert_eq!(read(root, &["rev-parse", "HEAD"]), base);
    assert_eq!(read(root, &["--no-optional-locks", "status", "--short"]), "");
    drop(session);
    let session = Session::open(root).await;
    assert!(matches!(
        session.status().await,
        GitOperation::Rewrite {
            status: Status::Paused {
                blocked: true,
                conflict: false,
                can_abort: true,
                can_continue: false,
                ..
            }
        }
    ));
    let resume = |abort| Request::Resume {
        id: start.clone(),
        abort,
        message: None,
    };
    assert_eq!(
        session.preview(&base, 1, resume(false)).await,
        Err(GitFailure::Stale)
    );
    let token = session.preview(&base, 2, resume(true)).await.unwrap();
    assert_eq!(session.start(&id(), &token).await, Ok(Outcome::Completed));
    assert_eq!(read(root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(read(root, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert!(!root.join("one").exists());
    assert_eq!(session.status().await, GitOperation::None);
}

#[tokio::test]
async fn ignored_collision_invalidates_abort_before_a_new_receipt() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    fixture(root);
    fs::write(root.join(".gitignore"), "notes.tmp\n").unwrap();
    git(root, &["add", ".gitignore"]);
    git(root, &["commit", "-qm", "ignore notes"]);
    let base = read(root, &["rev-parse", "HEAD"]);
    let notes = root.join("notes.tmp");
    fs::write(&notes, "original").unwrap();
    fs::write(root.join("one"), "first").unwrap();
    git(root, &["add", "-f", "notes.tmp", "one"]);
    git(root, &["commit", "-qm", "first"]);
    let first = read(root, &["rev-parse", "HEAD"]);
    fs::write(root.join("one"), "last").unwrap();
    git(root, &["commit", "-qam", "last"]);
    let tip = read(root, &["rev-parse", "HEAD"]);
    let steps = [(first, Action::Drop), (tip.clone(), Action::Pick)]
        .into_iter()
        .map(|(oid, action)| GitRewriteStep {
            oid,
            action,
            message: None,
        })
        .collect();
    let session = Session::open(root).await;
    let token = session
        .preview(&base, 1, Request::Plan { steps: Some(steps) })
        .await
        .unwrap();
    let start = id();
    assert_eq!(session.start(&start, &token).await, Ok(Outcome::Conflict));
    let abort = || Request::Resume {
        id: start.clone(),
        abort: true,
        message: None,
    };
    let token = session.preview(&base, 2, abort()).await.unwrap();
    let journal = home.path().join("journal");
    let before = fs::read(&journal).unwrap();
    fs::write(&notes, "local").unwrap();
    assert_eq!(session.start(&id(), &token).await, Err(GitFailure::Stale));
    assert!(matches!(
        session.status().await,
        GitOperation::Rewrite {
            status: Status::Paused { can_abort: false, .. }
        }
    ));
    assert_eq!(session.preview(&base, 3, abort()).await, Err(GitFailure::Stale));
    assert_eq!(fs::read(&journal).unwrap(), before);
    assert_eq!(fs::read(&notes).unwrap(), b"local");
    fs::remove_file(&notes).unwrap();
    drop(session);
    let session = Session::open(root).await;
    let token = session.preview(&base, 1, abort()).await.unwrap();
    assert_eq!(session.start(&id(), &token).await, Ok(Outcome::Completed));
    assert_eq!(read(root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(fs::read(&notes).unwrap(), b"original");
}

// Model a crash after the checkpoint write but before the stop became
// durable. Preserve field order for the v1 checksum and leave the file in place.
fn interrupt_before_stop(path: &Path) {
    use sha2::{Digest, Sha256};
    let disk = fs::read_to_string(path).unwrap();
    let (header, rest) = disk.split_once("\"records\":").unwrap();
    let (records, _) = rest.split_once(",\"checksum\":").unwrap();
    let (before, tail) = records.rsplit_once("\"phase\":{\"Stopped\":").unwrap();
    let (_, after) = tail.split_once('}').unwrap();
    let records = format!("{before}\"phase\":\"Started\"{after}");
    let checksum = serde_json::to_string(&Sha256::digest(records.as_bytes())[..]).unwrap();
    fs::write(
        path,
        format!("{header}\"records\":{records},\"checksum\":{checksum}}}"),
    )
    .unwrap();
}

#[tokio::test]
async fn interrupted_replay_needs_an_explicit_clear_on_a_clean_attached_branch() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let (base, original, start) = conflict(root).await;
    let journal = home.path().join("journal");
    interrupt_before_stop(&journal);
    let interrupted = fs::read(&journal).unwrap();
    let session = Session::open(root).await;
    assert_eq!(
        session.status().await,
        GitOperation::Rewrite { status: Status::Unknown }
    );
    let clear = || Request::Acknowledge { id: start.clone() };
    assert!(session.preview(&base, 1, clear()).await.is_err());
    drop(session);

    // External recovery, first detached, then attached with a local edit.
    git(root, &["reset", "--hard", "-q", &original]);
    let session = Session::open(root).await;
    assert!(session.preview(&original, 1, clear()).await.is_err());
    git(root, &["switch", "-q", "main"]);
    fs::write(root.join("local"), "keep").unwrap();
    assert!(session.preview(&original, 2, clear()).await.is_err());
    assert_eq!(fs::read(&journal).unwrap(), interrupted);
    fs::remove_file(root.join("local")).unwrap();
    drop(session);

    // A team may hold the branch attachment during journal-only recovery.
    let session = Session::with_attachment_change(root, false).await;
    assert_eq!(
        session.status().await,
        GitOperation::Rewrite {
            status: Status::Recoverable { id: start.clone() }
        }
    );
    assert_eq!(
        session.preview(&original, 1, Request::Acknowledge { id: id() }).await,
        Err(GitFailure::Stale)
    );
    let token = session.preview(&original, 2, clear()).await.unwrap();
    fs::write(root.join("local"), "changed after review").unwrap();
    assert!(session.start(&id(), &token).await.is_err());
    assert_eq!(fs::read(&journal).unwrap(), interrupted);
    fs::remove_file(root.join("local")).unwrap();
    let token = session.preview(&original, 3, clear()).await.unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();
    let log = fs::read(root.join(".git/logs/HEAD")).unwrap();
    assert_eq!(session.start(&id(), &token).await, Ok(Outcome::Completed));
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(root.join(".git/logs/HEAD")).unwrap(), log);
    assert_eq!(read(root, &["rev-parse", "HEAD"]), original);
    assert_eq!(read(root, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    drop(session);

    let session = Session::open(root).await;
    assert_eq!(session.status().await, GitOperation::None);
    assert!(session.preview(&original, 1, clear()).await.is_err());
    let token = session.preview(&base, 2, Request::Plan { steps: None }).await.unwrap();
    assert_eq!(session.start(&id(), &token).await, Ok(Outcome::Completed));
}

#[tokio::test]
async fn lost_checkpoint_after_confirmation_is_unknown_and_never_resets() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("repo");
    let (base, original, start) = conflict(root).await;
    let session = Session::open(root).await;
    let token = session
        .preview(
            &base,
            1,
            Request::Resume {
                id: start,
                abort: true,
                message: None,
            },
        )
        .await
        .unwrap();
    let file = fs::read_dir(home.path())
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().contains(".rewrite-"))
        .unwrap();
    fs::write(file.path(), b"{}").unwrap();
    assert!(session.start(&id(), &token).await.is_err());
    assert!(matches!(
        session.status().await,
        GitOperation::Rewrite {
            status: Status::Unknown
        }
    ));
    assert_eq!(read(root, &["rev-parse", "main"]), original);
    assert!(read(root, &["status", "--short"]).contains("UU one"));
}

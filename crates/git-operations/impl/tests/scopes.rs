use keepdeck_git_operations::domain::wire::{
    GitCommitRange, GitCommitRequest, GitCommitResult, GitContent, GitExtent, GitFailure,
    GitFileRequest, GitGraphPage, GitGraphRequest, GitHead, GitIndexSelection, GitLineEdit,
    GitLocalCommitRequest, GitLocalRequest, GitLocalView, GitName, GitTarget, GitTeam,
    GitRangeChoice, GitRangeExport, GitTraceMode, GitTraceRequest, GitTreeDirectory,
};
use keepdeck_git_operations::domain::Roots;
use keepdeck_git_operations::infrastructure::GitOperations;
use keepdeck_lifecycle_api::{LiveDirectory, LiveRoots, LiveWorkspace, TeamId, WorkspaceId};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

fn command(dir: &Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TEMPLATE_DIR", "")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ]);
    git
}

fn git(dir: &Path, args: &[&str]) {
    let output = command(dir).args(args).output().unwrap();
    assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
}

fn stamp(path: &Path) -> Option<String> {
    let info = path.metadata().ok()?;
    Some(format!("{}:{}", info.dev(), info.ino()))
}

fn target() -> GitTarget {
    GitTarget {
        workspace: WorkspaceId("ws-1".into()),
        instance: "first".into(),
        assigned_at: 4,
        team: None, folder_id: Some("root".into()), linked: None,
    }
}

fn roots(dir: &Path) -> Roots {
    let workspace = LiveWorkspace {
        instance: "first".into(),
        assigned_at: 4,
        generation: 1,
        folders: BTreeMap::from([("root".into(), LiveDirectory {
            cwd: dir.to_str().unwrap().into(),
            assigned_at: 4,
            generation: 1,
        })]),
        teams: BTreeMap::new(),
        git_folders: BTreeMap::new(),
        unproven: ["root".to_owned()].into(),
        starts: BTreeMap::new(),
    };
    Roots {
        version: 1,
        live: LiveRoots(Arc::new(BTreeMap::from([(
            target().workspace,
            Arc::new(workspace),
        )]))),
    }
}

#[tokio::test]
async fn project_worktrees_reads_verified_repositories_without_changing_the_local_scope() {
    use keepdeck_git_operations::domain::wire::{
        GitIndexAction, GitIndexDecision, GitIndexRequest, GitLinked, GitNotice,
    };
    use keepdeck_lifecycle_api::LiveGitFolder;
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let [core, k0, occupied, free, notes] = ["core", "k0", "occupied", "free", "notes"].map(|name| root.join(name));
    for path in [&core, &k0] {
        fs::create_dir(path).unwrap();
        git(path, &["init", "-q", "-b", "main"]);
        git(path, &["commit", "-q", "--allow-empty", "-m", "initial"]);
    }
    fs::create_dir(&notes).unwrap();
    git(&k0, &["worktree", "add", "-q", "-b", "uart", occupied.to_str().unwrap()]);
    git(&k0, &["worktree", "add", "-q", "--detach", free.to_str().unwrap()]);
    fs::write(core.join("change"), b"local to core").unwrap();

    let mut before = roots(&core);
    let project = Arc::make_mut(Arc::make_mut(&mut before.live.0).get_mut(&target().workspace).unwrap());
    let common = k0.join(".git");
    for (id, path, generation) in [("k0", &k0, 3), ("same-common", &occupied, 4)] {
        project.git_folders.insert(id.into(), LiveGitFolder {
            directory: LiveDirectory { cwd: path.to_str().unwrap().into(), assigned_at: 4, generation },
            identity: stamp(path).unwrap(), root: path.to_str().unwrap().into(),
            common: common.to_str().unwrap().into(), common_identity: stamp(&common).unwrap(),
        });
    }
    let team = TeamId("team-uart".into());
    project.teams.insert(team.clone(), LiveDirectory { cwd: occupied.to_str().unwrap().into(), assigned_at: 4, generation: 5 });
    project.teams.insert(TeamId("notes".into()), LiveDirectory { cwd: notes.to_str().unwrap().into(), assigned_at: 4, generation: 6 });
    let published = Arc::new(Mutex::new(before));
    let latest = published.clone();
    let service = GitOperations::start(
        stamp, |_, _, _| unreachable!(), root.join("journal"), |_, _, _, publish| publish(),
        move || latest.lock().unwrap().clone(), |_, _| None,
    );
    let owner = service.bind().unwrap();
    let scope = service.discover(owner.clone(), target(), 1).await.unwrap().scope;
    let local = service.worktrees(owner.clone(), scope.clone()).await.unwrap();
    let catalog = || service.project_worktrees(owner.clone(), scope.clone());
    let snapshot = || service.snapshot(owner.clone(), scope.clone());
    let before = snapshot().await.unwrap();
    let result = catalog().await.unwrap();
    assert!(result.unavailable.is_empty());
    assert_eq!(result.repositories.len(), 2);
    assert!(result.repositories[0].current);
    assert_eq!(result.repositories[0].folder_id.as_deref(), Some("root"));
    assert!(result.repositories[0].worktrees.is_empty());
    assert_eq!(local.len(), 1);
    assert_eq!(local[0].branch.as_deref(), Some("main"));
    let neighbor = &result.repositories[1];
    assert_eq!(neighbor.folder_id.as_deref(), Some("k0"));
    assert!(!neighbor.current);
    assert_eq!(neighbor.worktrees.len(), 3);
    let row = |path: &Path| neighbor.worktrees.iter().find(|tree| tree.path == path.to_str().unwrap()).unwrap();
    assert_eq!(row(&k0).branch.as_deref(), Some("main"));
    assert_eq!(row(&occupied).teams, [team]);
    assert!(row(&occupied).available);
    assert!(row(&free).available && row(&free).teams.is_empty() && row(&free).branch.is_none());
    assert_eq!(service.worktrees(owner.clone(), scope.clone()).await.unwrap(), local);
    assert_eq!(snapshot().await.unwrap().version, before.version);
    let neighbor_scope = service.discover(owner.clone(), GitTarget { folder_id: Some("k0".into()), ..target() }, 2).await.unwrap().scope;
    let foreign = service.worktrees(owner.clone(), neighbor_scope).await.unwrap()
        .into_iter().find(|tree| tree.path == free.to_str().unwrap()).unwrap();
    let foreign = GitLinked { path: foreign.path, registration: foreign.registration.unwrap() };
    assert_eq!(
        service.discover(owner.clone(), GitTarget { linked: Some(foreign), ..target() }, 3).await,
        Err(GitFailure::Changed)
    );
    let scope = service.discover(owner.clone(), target(), 4).await.unwrap().scope;
    assert_eq!(service.snapshot(owner.clone(), scope.clone()).await.unwrap().version, before.version);
    let index = service.prepare_index(owner.clone(), scope.clone(), GitIndexRequest {
        version: before.version, attempt: 1, action: GitIndexAction::Stage,
        selection: GitIndexSelection::Files { indices: vec![0] },
    }).await.unwrap();
    service.decide_index(owner.clone(), scope.clone(), index.id, GitIndexDecision::Apply).await.unwrap();
    assert_eq!(command(&core).args(["show", ":change"]).output().unwrap().stdout, b"local to core");
    assert!(command(&k0).args(["ls-files"]).output().unwrap().stdout.is_empty());

    fs::rename(&common, root.join("old-common")).unwrap();
    git(&k0, &["init", "-q", "-b", "main"]);
    let result = service.project_worktrees(owner.clone(), scope.clone()).await.unwrap();
    assert_eq!(result.repositories.len(), 1);
    assert!(result.unavailable.iter().any(|source| source == k0.to_str().unwrap()));
    assert_eq!(service.wait(owner.clone(), scope.clone()).await, Ok(GitNotice::Lost));
    let updated = {
        let mut next = published.lock().unwrap();
        next.version += 1;
        let project = Arc::make_mut(Arc::make_mut(&mut next.live.0).get_mut(&target().workspace).unwrap());
        project.git_folders.clear();
        next.clone()
    };
    assert!(service.refresh(updated));
    assert_eq!(service.wait(owner.clone(), scope.clone()).await, Ok(GitNotice::ProjectFolders));
    let result = service.project_worktrees(owner.clone(), scope.clone()).await.unwrap();
    assert!(result.unavailable.is_empty());
    assert_eq!(result.repositories.len(), 1);
    assert!(service.snapshot(owner, scope).await.is_ok());
}

#[tokio::test]
async fn review_access_expires_with_the_original_worktree_and_activation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q"]);
    let alias = dir.join("alias");
    std::os::unix::fs::symlink(dir, &alias).unwrap();
    let mut state = roots(&alias);
    let mut selected = target();
    let team = TeamId("team-a".into());
    selected.team = Some(GitTeam { id: team.clone(), assigned_at: 4 });
    selected.folder_id = None;
    let row = Arc::make_mut(Arc::make_mut(&mut state.live.0).get_mut(&selected.workspace).unwrap());
    row.teams.insert(team.clone(), row.folders["root"].clone());
    let latest = state.clone();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        dir.join("index-journal"),
        |_, _, _, publish| publish(),
        move || latest.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let key = service.discover(owner.clone(), selected.clone(), 1).await.unwrap().scope;
    assert!(service.review_access("foreign".into(), key.clone()).await.is_err());
    let permit = service.review_access(owner.clone(), key).await.unwrap();
    assert!(permit.hold(&state.live).is_some());
    let borrowed = permit.checkout().unwrap();
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(dir.join(".git"), &alias).unwrap();
    assert!(borrowed.verify().is_err());
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(dir, &alias).unwrap();
    let mut moved = state.live.clone();
    let row = Arc::make_mut(Arc::make_mut(&mut moved.0).get_mut(&selected.workspace).unwrap());
    row.teams.get_mut(&team).unwrap().generation += 1;
    assert!(permit.hold(&moved).is_none());
    let key = service.discover(owner.clone(), selected, 2).await.unwrap().scope;
    assert!(permit.hold(&state.live).is_none());
    let permit = service.review_access(owner.clone(), key).await.unwrap();
    std::fs::rename(dir.join(".git"), dir.join("old.git")).unwrap();
    git(dir, &["init", "-q"]);
    assert!(permit.checkout().is_none());
    service.revoke(owner);
    assert!(permit.hold(&state.live).is_none());
}

#[tokio::test]
async fn checkout_identity_survives_reopening_but_not_replacement_of_a_linked_worktree() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(dir, &["worktree", "add", "-q", "--detach", "copy"]);
    let copy = dir.join("copy");
    let state = roots(&copy);
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        dir.join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let discover = |n| ops.discover(owner.clone(), target(), n);
    let first = discover(1).await.unwrap();
    let reopened = discover(2).await.unwrap();
    assert!(first.linked && first.checkout_id.is_some());
    assert_ne!(first.scope, reopened.scope);
    assert_eq!(first.checkout_id, reopened.checkout_id);

    git(dir, &["worktree", "move", "copy", "previous"]);
    git(dir, &["worktree", "add", "-q", "--detach", "copy"]);
    let replacement = discover(3).await.unwrap();
    assert!(replacement.linked && replacement.checkout_id.is_some());
    assert_eq!(replacement.head, first.head);
    assert_ne!(replacement.checkout_id, first.checkout_id);
}

#[tokio::test]
async fn an_existing_scope_observes_commits_but_never_follows_a_replacement_index() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let git_ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = git_ops.bind().unwrap();
    let scope = git_ops.discover(owner.clone(), target(), 1).await.unwrap();
    assert_eq!(
        scope.head,
        GitHead::Unborn {
            branch: GitName::Text("main".into())
        }
    );
    assert_eq!(scope.extent, GitExtent::Checkout);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(dir, &["tag", "main"]);
    let updated = git_ops
        .snapshot(owner.clone(), scope.scope.clone())
        .await
        .unwrap();
    assert!(
        matches!(updated.head, GitHead::Branch { branch: GitName::Text(ref branch), .. } if branch == "main"),
        "{updated:?}"
    );
    std::fs::rename(dir.join(".git"), dir.join("old.git")).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    assert_eq!(
        git_ops.snapshot(owner.clone(), scope.scope.clone()).await,
        Err(GitFailure::Changed)
    );
    assert_eq!(
        git_ops.snapshot(owner, scope.scope).await,
        Err(GitFailure::Revoked)
    );
}

#[tokio::test]
async fn commit_requirements_can_retry_without_reopening_but_cannot_follow_a_replaced_checkout() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, _| panic!("reading requirements must not request publication"),
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let scope = service
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let read = || service.commit_requirements(owner.clone(), scope.clone());
    git(dir, &["config", "commit.gpgSign", "invalid"]);
    assert_eq!(read().await, Err(GitFailure::Unavailable));
    git(dir, &["config", "commit.gpgSign", "false"]);
    service
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap();

    let hook = dir.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\ntouch ran-hook\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let requirements = read().await.unwrap();
    assert!(requirements.hooks && !requirements.signing);
    assert!(!dir.join("ran-hook").exists());

    std::fs::rename(dir.join(".git"), dir.join("old.git")).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    assert_eq!(read().await, Err(GitFailure::Changed));
    assert_eq!(
        service.snapshot(owner, scope).await,
        Err(GitFailure::Revoked)
    );
}

#[tokio::test]
async fn amend_confirmation_is_bound_to_the_index_and_cannot_authorize_other_operations() {
    use keepdeck_git_operations::domain::wire::{GitCommitPlanRequest, GitStartRequest};

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Local"]);
    git(dir, &["config", "user.email", "local@example.invalid"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let key = service
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let snapshot = || service.snapshot(owner.clone(), key.clone());
    let preview = |version, attempt| {
        service.plan_commit(
            owner.clone(),
            key.clone(),
            GitCommitPlanRequest {
                version,
                attempt,
                amend: true,
                public_key: None,
                message: "Amended root".into(),
            },
        )
    };
    let request = |token: &str| GitStartRequest {
        id: uuid::Uuid::new_v4().to_string(),
        token: token.to_owned(),
    };
    let publish = |token: &str| service.publish_commit(owner.clone(), key.clone(), request(token));
    let before = snapshot().await.unwrap();
    let GitHead::Branch { oid, .. } = before.head else {
        panic!()
    };
    let first = preview(before.version, 1).await.unwrap();
    let info = first.amend.as_ref().unwrap();
    assert_eq!(info.replaced, oid);
    assert!(info.parents.is_empty() && info.published);
    assert_eq!(
        service
            .start_plan(owner.clone(), key.clone(), request(&first.token))
            .await,
        Err(GitFailure::Stale)
    );
    let GitCommitResult::Committed { oid: new } = publish(&first.token).await.unwrap() else {
        panic!()
    };
    assert_ne!(new, oid);
    assert_eq!(publish(&first.token).await, Err(GitFailure::Stale));
    let next = snapshot().await.unwrap();
    let obsolete = preview(next.version, 2).await.unwrap();
    std::fs::write(dir.join("file"), "staged").unwrap();
    git(dir, &["add", "file"]);
    assert_eq!(publish(&obsolete.token).await, Err(GitFailure::Stale));
    let staged = snapshot().await.unwrap();
    let last = preview(staged.version, 3).await.unwrap();
    assert_eq!(last.amend.as_ref().unwrap().replaced, new);
    assert_ne!(last.tree, first.tree);
    assert!(matches!(
        publish(&last.token).await.unwrap(),
        GitCommitResult::Committed { .. }
    ));
    let show = command(dir)
        .args(["show", "-s", "--format=%T %s%P", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(
        show.stdout,
        format!("{} Amended root\n", last.tree).as_bytes()
    );
}

#[tokio::test]
async fn local_commit_rechecks_the_branch_and_index_and_keeps_unstaged_edits() {
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Local"]);
    git(dir, &["config", "user.email", "local@example.invalid"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(dir, &["branch", "other"]);
    let file = dir.join("tracked");
    std::fs::write(&file, "first").unwrap();
    git(dir, &["add", "tracked"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |selected, generation, write, publish| {
            assert_eq!(selected, &target());
            assert_eq!(generation, 1);
            assert!(matches!(write, Write::Shared(_, _)));
            publish()
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let key = service
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let snapshot = || service.snapshot(owner.clone(), key.clone());
    let id = uuid::Uuid::new_v4().to_string();
    let commit = |version, attempt| {
        service.commit(
            owner.clone(),
            key.clone(),
            GitLocalCommitRequest {
                id: id.clone(),
                version,
                attempt,
                message: "Only staged changes".into(),
            },
        )
    };
    let before = snapshot().await.unwrap();
    git(dir, &["symbolic-ref", "HEAD", "refs/heads/other"]);
    assert_eq!(
        commit(before.version.clone(), 1).await,
        Err(GitFailure::Stale)
    );
    git(dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    std::fs::write(&file, "staged").unwrap();
    git(dir, &["add", "tracked"]);
    std::fs::write(&file, "remaining").unwrap();
    assert_eq!(commit(before.version, 2).await, Err(GitFailure::Stale));

    let staged = snapshot().await.unwrap();
    git(dir, &["config", "commit.gpgSign", "true"]);
    assert_eq!(
        commit(staged.version.clone(), 3).await,
        Err(GitFailure::CommitSigning)
    );
    git(dir, &["config", "commit.gpgSign", "false"]);
    let GitCommitResult::Committed { oid } = commit(staged.version, 4).await.unwrap() else {
        panic!("missing commit receipt");
    };
    let after = snapshot().await.unwrap();
    assert!(matches!(after.head, GitHead::Branch { oid: head, .. } if head == oid));
    assert_eq!(after.changes.len(), 1);
    assert_eq!(after.changes[0].unstaged, 'M');
    let show = |spec| command(dir).args(["show", spec]).output().unwrap().stdout;
    assert_eq!(show("HEAD:tracked"), b"staged");
    assert_eq!(show(":tracked"), b"staged");
    assert_eq!(std::fs::read(file).unwrap(), b"remaining");
    git(dir, &["diff", "--quiet", "--cached"]);
    git(dir, &["merge-base", "--is-ancestor", "other", "HEAD"]);
    // A fresh snapshot and attempt cannot publish again under a recorded ID.
    git(dir, &["add", "tracked"]);
    let retry = snapshot().await.unwrap();
    assert_eq!(
        commit(retry.version, 5).await,
        Err(GitFailure::IndexJournal)
    );
    assert_eq!(
        command(dir)
            .args(["rev-list", "--count", "HEAD"])
            .output()
            .unwrap()
            .stdout,
        b"2\n"
    );
}

#[tokio::test]
async fn discovery_reports_an_unreadable_local_head_and_can_retry_after_repair() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let objects = dir.join(".git/objects");
    let held = dir.join("held");
    std::fs::rename(&objects, &held).unwrap();
    std::fs::create_dir(&objects).unwrap();
    assert_eq!(
        service.discover(owner.clone(), target(), 1).await,
        Err(GitFailure::HeadUnavailable)
    );

    std::fs::remove_dir(&objects).unwrap();
    std::fs::rename(&held, &objects).unwrap();
    let scope = service.discover(owner, target(), 2).await.unwrap();
    assert!(matches!(scope.head, GitHead::Branch { .. }));
}

#[tokio::test]
async fn a_team_has_its_own_detached_checkout_and_never_uses_a_workspace_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(dir, &["worktree", "add", "-q", "--detach", "copy"]);
    let folder = dir.join("copy/src");
    std::fs::create_dir(&folder).unwrap();
    let mut state = roots(dir);
    let team = TeamId("team-a".into());
    Arc::make_mut(
        Arc::make_mut(&mut state.live.0)
            .get_mut(&target().workspace)
            .unwrap(),
    )
    .teams
    .insert(
        team.clone(),
        LiveDirectory {
            cwd: folder.to_str().unwrap().into(),
            assigned_at: 5,
            generation: 2,
        },
    );
    let shared = Arc::new(Mutex::new(state));
    let current = shared.clone();
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || current.lock().unwrap().clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let selection = GitTarget {
        team: Some(GitTeam {
            id: team,
            assigned_at: 5,
        }),
        folder_id: None,
        ..target()
    };
    let scope = service
        .discover(owner.clone(), selection.clone(), 1)
        .await
        .unwrap();
    assert_eq!(scope.extent, GitExtent::Folder);
    assert!(scope.checkout_id.is_none());
    assert!(scope.linked && matches!(scope.head, GitHead::Detached { .. }));
    std::fs::write(folder.join("visible"), "a").unwrap();
    std::fs::write(dir.join("copy/outside"), "b").unwrap();
    let snapshot = service
        .snapshot(owner.clone(), scope.scope.clone())
        .await
        .unwrap();
    assert!(snapshot.repository.is_none());
    assert_eq!(
        service
            .commit_requirements(owner.clone(), scope.scope.clone())
            .await,
        Err(GitFailure::NotCheckout)
    );
    assert_eq!(
        service
            .graph(
                owner.clone(),
                scope.scope.clone(),
                request("unknown", 1, None)
            )
            .await,
        Err(GitFailure::NotCheckout)
    );
    let GitHead::Detached { oid } = scope.head else {
        panic!()
    };
    assert_eq!(
        service
            .tree(
                owner.clone(),
                scope.scope.clone(),
                request("unknown", 1, None),
                GitTreeDirectory {
                    commit: oid.clone(),
                    path: GitName::Text(String::new())
                }
            )
            .await,
        Err(GitFailure::NotCheckout)
    );
    assert_eq!(
        service
            .changes(
                owner.clone(),
                scope.scope.clone(),
                request("unknown", 1, None),
                GitCommitRange {
                    commit: oid.clone(),
                    parent: None
                },
            )
            .await,
        Err(GitFailure::NotCheckout)
    );
    assert_eq!(
        service
            .file(
                owner.clone(),
                scope.scope.clone(),
                GitFileRequest {
                    version: "unknown".into(),
                    attempt: 1,
                    commit: oid,
                    path: GitName::Text("outside".into()),
                },
            )
            .await,
        Err(GitFailure::NotCheckout)
    );
    assert_eq!(
        service
            .compare_commit(
                owner.clone(),
                scope.scope.clone(),
                GitCommitRequest {
                    version: "unknown".into(),
                    attempt: 2,
                    selection: "unknown".into(),
                    index: 0,
                },
            )
            .await,
        Err(GitFailure::NotCheckout)
    );
    assert_eq!(snapshot.changes.len(), 1);
    assert_eq!(snapshot.changes[0].path, GitName::Text("visible".into()));
    // Do not deliver a watch update. Admission must sample current facts.
    {
        let mut next = shared.lock().unwrap();
        next.version += 1;
        Arc::make_mut(
            Arc::make_mut(&mut next.live.0)
                .get_mut(&target().workspace)
                .unwrap(),
        )
        .teams
        .clear();
    }
    assert_eq!(
        service.snapshot(owner.clone(), scope.scope).await,
        Err(GitFailure::Revoked)
    );
    assert_eq!(
        service.discover(owner, selection, 2).await,
        Err(GitFailure::Revoked)
    );
}

#[tokio::test]
async fn delayed_revocation_cannot_displace_a_new_owner() {
    let tmp = tempfile::tempdir().unwrap();
    git(tmp.path(), &["init", "-q", "-b", "main"]);
    let state = roots(tmp.path());
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let old = service.bind().unwrap();
    let owner = service.bind().unwrap();
    service.revoke(old.clone());
    let scope = service.discover(owner.clone(), target(), 1).await.unwrap();
    assert_eq!(
        service
            .commit_requirements(old.clone(), scope.scope.clone())
            .await,
        Err(GitFailure::Revoked)
    );
    assert_eq!(
        service.snapshot(old, scope.scope.clone()).await,
        Err(GitFailure::Revoked)
    );
    service.page_gone();
    assert_eq!(
        service.snapshot(owner, scope.scope).await,
        Err(GitFailure::Revoked)
    );
}

#[tokio::test]
async fn distinct_non_utf8_head_names_survive_discovery_and_refresh() {
    use std::os::unix::ffi::OsStrExt;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let point_at = |byte: u8| {
        let name = [b"refs/heads/topic/".as_slice(), &[byte]].concat();
        assert!(command(dir)
            .args(["symbolic-ref", "HEAD"])
            .arg(std::ffi::OsStr::from_bytes(&name))
            .status()
            .unwrap()
            .success());
        GitHead::Unborn {
            branch: GitName::Raw {
                bytes: name[b"refs/heads/".len()..].to_vec(),
            },
        }
    };
    let first = point_at(0xfe);
    let scope = service.discover(owner.clone(), target(), 1).await.unwrap();
    assert_eq!(scope.head, first);
    let second = point_at(0xff);
    let refreshed = service.snapshot(owner, scope.scope).await.unwrap();
    assert_eq!(refreshed.head, second);
}

#[tokio::test]
async fn refresh_preserves_both_sides_of_a_staged_rename_with_worktree_edits() {
    use keepdeck_git_operations::domain::wire::GitDetail;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main", "--object-format=sha256"]);
    std::fs::write(dir.join("old"), "original\n").unwrap();
    git(dir, &["add", "old"]);
    git(dir, &["commit", "-qm", "root"]);
    git(dir, &["mv", "old", "new"]);
    std::fs::write(dir.join("new"), "edited\n").unwrap();
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let git_ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = git_ops.bind().unwrap();
    let scope = git_ops.discover(owner.clone(), target(), 1).await.unwrap();
    let current = git_ops
        .snapshot(owner.clone(), scope.scope.clone())
        .await
        .unwrap();
    assert_eq!(current.scope, scope.scope);
    assert_eq!(current.repository.unwrap().refs.len(), 1);
    assert_eq!(current.changes.len(), 1);
    let change = &current.changes[0];
    assert_eq!(change.path, GitName::Text("new".into()));
    assert_eq!((change.staged, change.unstaged), ('R', 'M'));
    let GitDetail::Tracked {
        index,
        movement: Some(movement),
        ..
    } = &change.detail
    else {
        panic!("missing rename");
    };
    assert_eq!(movement.from, GitName::Text("old".into()));
    assert_eq!(index.oid.len(), 64);
    let read = |attempt, view| {
        git_ops.compare_local(
            owner.clone(),
            scope.scope.clone(),
            GitLocalRequest {
                attempt,
                version: current.version.clone(),
                index: 0,
                view,
            },
        )
    };
    let staged = read(1, GitLocalView::Staged).await.unwrap();
    assert_eq!(staged.edits, Some(vec![]));
    assert_eq!(staged.before.as_ref().unwrap().path, movement.from);
    assert_eq!(staged.after.as_ref().unwrap().path, change.path);
    let work = read(2, GitLocalView::Working).await.unwrap();
    assert_eq!(
        work.edits.as_deref().unwrap(),
        [GitLineEdit {
            before: 0,
            removed: 1,
            after: 0,
            added: 1
        }]
    );
    assert_eq!(work.before, staged.after);
    assert_eq!(work.after.as_ref().unwrap().path, change.path);
    assert_eq!(
        work.after.as_ref().unwrap().content,
        GitContent::Text {
            text: "edited\n".into()
        }
    );
    std::fs::write(dir.join("other"), "second\n").unwrap();
    std::fs::rename(dir.join("other"), dir.join("new")).unwrap();
    assert_eq!(read(3, GitLocalView::Working).await, Err(GitFailure::Stale));
    std::fs::write(dir.join("new"), "a second edit\n").unwrap();
    let next = git_ops
        .snapshot(owner.clone(), scope.scope.clone())
        .await
        .unwrap();
    assert_eq!(current.changes, next.changes);
    assert_ne!(current.version, next.version);
    assert_eq!(read(4, GitLocalView::Staged).await, Err(GitFailure::Stale));
}

#[tokio::test]
async fn notices_survive_a_gap_between_waiters_and_stop_when_the_owner_leaves() {
    use keepdeck_git_operations::domain::wire::GitNotice;
    use keepdeck_git_operations::infrastructure::Signal;
    let tmp = tempfile::tempdir().unwrap();
    git(tmp.path(), &["init", "-q", "-b", "main"]);
    let state = roots(tmp.path());
    let saved = Arc::new(Mutex::new(None::<Signal>));
    let watch = saved.clone();
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        move |_, signal| {
            *watch.lock().unwrap() = Some(signal);
            Some(Box::new(()))
        },
    );
    let owner = service.bind().unwrap();
    let scope = service
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let signal = saved.lock().unwrap().take().unwrap();
    let wait = || {
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            service.wait(owner.clone(), scope.clone()),
        )
    };
    for _ in 0..500 {
        signal(false);
    }
    assert_eq!(wait().await.unwrap(), Ok(GitNotice::Changed));
    signal(false);
    assert_eq!(wait().await.unwrap(), Ok(GitNotice::Changed));
    signal(true);
    assert_eq!(wait().await.unwrap(), Ok(GitNotice::Lost));
    assert!(service.snapshot(owner.clone(), scope.clone()).await.is_ok());
    service.revoke(owner.clone());
    signal(false);
    assert_eq!(wait().await.unwrap(), Err(GitFailure::Revoked));
}

fn request(version: &str, attempt: u64, next: Option<String>) -> GitGraphRequest {
    GitGraphRequest {
        version: version.into(),
        attempt,
        next,
    }
}

fn history(dir: &Path) {
    use std::io::{Seek, Write};
    git(dir, &["init", "-q", "-b", "main"]);
    let mut input = tempfile::tempfile().unwrap();
    for i in 1..=132 {
        let subject = format!("commit {i}");
        writeln!(input, "commit refs/heads/main\ncommitter Test <test@example.invalid> {} +0000\ndata {}\n{subject}\n", 1700000000 + i, subject.len()).unwrap();
    }
    input.rewind().unwrap();
    assert!(command(dir)
        .args(["fast-import", "--quiet"])
        .stdin(input)
        .status()
        .unwrap()
        .success());
}

#[tokio::test]
async fn one_shot_pages_survive_wip_but_not_new_tips_or_a_replaced_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    history(dir);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let key = ops
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let snapshot = || ops.snapshot(owner.clone(), key.clone());
    let read = |r| ops.graph(owner.clone(), key.clone(), r);
    assert_eq!(
        read(request("unknown", 1, None)).await,
        Err(GitFailure::Stale)
    );
    let version = snapshot().await.unwrap().repository.unwrap().graph_version;
    let start = || request(&version, 1, None);
    assert_eq!(
        ops.graph("wrong".into(), key.clone(), start()).await,
        Err(GitFailure::Revoked)
    );
    let first = read(start()).await.unwrap();
    assert_eq!((&first.scope, &first.version), (&key, &version));
    assert_eq!(first.rows.len(), 128);
    assert_eq!(first.rows[0].subject, "commit 132");
    let next = request(&version, 1, Some(first.next.unwrap()));
    std::fs::write(dir.join("wip"), "edit").unwrap();
    assert_eq!(
        snapshot().await.unwrap().repository.unwrap().graph_version,
        version
    );
    let (a, b) = tokio::join!(read(next.clone()), read(next));
    let last = match (a, b) {
        (Ok(page), Err(GitFailure::Stale)) | (Err(GitFailure::Stale), Ok(page)) => page,
        pair => panic!("{pair:?}"),
    };
    assert_eq!(last.rows.len(), 4);
    assert!(last.next.is_none());
    assert_eq!(first.rows[127].parents, [last.rows[0].oid.clone()]);
    assert!(last.rows[3].parents.is_empty());
    assert_eq!(last.rows[3].subject, "commit 1");

    let second = read(request(&version, 2, None)).await.unwrap();
    git(dir, &["tag", "added"]);
    let changed = snapshot().await.unwrap().repository.unwrap().graph_version;
    assert_ne!(changed, version);
    assert_eq!(
        read(request(&version, 2, second.next)).await,
        Err(GitFailure::Stale)
    );
    let live = read(request(&changed, 3, None)).await.unwrap();
    std::fs::rename(dir.join(".git"), dir.join("old.git")).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    assert_eq!(
        read(request(&changed, 3, live.next)).await,
        Err(GitFailure::Changed)
    );
    assert_eq!(snapshot().await, Err(GitFailure::Revoked));
}

#[tokio::test]
async fn linked_checkout_checks_common_shallow_before_open_and_between_pages() {
    let source = tempfile::tempdir().unwrap();
    history(source.path());
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(
        dir,
        &[
            "clone",
            "-q",
            "--no-local",
            "--depth=129",
            source.path().to_str().unwrap(),
            ".",
        ],
    );
    git(dir, &["worktree", "add", "-q", "--detach", "linked"]);
    let state = roots(&dir.join("linked"));
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let key = ops
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let snapshot = || ops.snapshot(owner.clone(), key.clone());
    let read = |r| ops.graph(owner.clone(), key.clone(), r);
    let before = snapshot().await.unwrap().repository.unwrap();
    git(dir, &["fetch", "-q", "--deepen=1"]);
    assert_eq!(
        read(request(&before.graph_version, 1, None)).await,
        Err(GitFailure::Stale)
    );
    let deeper = snapshot().await.unwrap().repository.unwrap();
    assert_eq!(before.refs, deeper.refs);
    assert_ne!(before.graph_version, deeper.graph_version);
    let first = read(request(&deeper.graph_version, 2, None)).await.unwrap();
    let next = first.next.unwrap();
    git(dir, &["fetch", "-q", "--unshallow"]);
    assert_eq!(
        read(request(&deeper.graph_version, 2, Some(next))).await,
        Err(GitFailure::Stale)
    );
    let full = snapshot().await.unwrap().repository.unwrap();
    assert_eq!(full.refs, deeper.refs);
    assert_ne!(full.graph_version, deeper.graph_version);
    let first = read(request(&full.graph_version, 3, None)).await.unwrap();
    assert_eq!(
        read(request(&full.graph_version, 3, first.next))
            .await
            .unwrap()
            .rows
            .len(),
        4
    );
}

async fn open_history(dir: &Path) -> (GitOperations, String, GitGraphPage) {
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let key = ops
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let snapshot = ops.snapshot(owner.clone(), key.clone()).await.unwrap();
    let version = snapshot.repository.unwrap().graph_version;
    let page = ops
        .graph(owner.clone(), key, request(&version, 1, None))
        .await
        .unwrap();
    assert_eq!(page.version, version);
    (ops, owner, page)
}

#[tokio::test]
async fn a_working_deletion_expires_when_the_file_returns_without_a_graph_change() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    let path = dir.join("gone");
    std::fs::write(&path, "original").unwrap();
    git(dir, &["add", "gone"]);
    git(dir, &["commit", "-qm", "root"]);
    std::fs::remove_file(&path).unwrap();
    let (ops, owner, graph) = open_history(dir).await;
    let snapshot = ops.snapshot(owner.clone(), graph.scope.clone()).await.unwrap();
    let page = ops
        .range(
            owner.clone(),
            graph.scope.clone(),
            request(&graph.version, 1, None),
            GitRangeChoice::Working {
                left: graph.rows[0].oid.clone(),
                version: snapshot.version,
                untracked: false,
            },
        )
        .await
        .unwrap();
    let compare = |attempt| {
        ops.compare_commit(
            owner.clone(),
            graph.scope.clone(),
            GitCommitRequest {
                version: graph.version.clone(),
                selection: page.selection.clone(),
                index: 0,
                attempt,
            },
        )
    };
    assert!(compare(1).await.unwrap().after.is_none());
    std::fs::write(&path, "original").unwrap();
    assert_eq!(compare(2).await, Err(GitFailure::Stale));
}

#[tokio::test]
async fn range_export_rechecks_working_tree_and_rejects_replaced_selections() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("file"), "first").unwrap();
    git(dir, &["add", "file"]);
    git(dir, &["commit", "-qm", "root"]);
    std::fs::write(dir.join("file"), "dirty").unwrap();
    let (ops, owner, graph) = open_history(dir).await;
    let snapshot = ops.snapshot(owner.clone(), graph.scope.clone()).await.unwrap();
    let head = graph.rows[0].oid.clone();
    let page = ops.range(owner.clone(), graph.scope.clone(), request(&graph.version, 1, None),
        GitRangeChoice::Working { left: head.clone(), version: snapshot.version, untracked: false },
    ).await.unwrap();
    assert_eq!(page.range.parent.as_ref(), Some(&head));
    let comparison = ops.compare_commit(owner.clone(), graph.scope.clone(), GitCommitRequest {
        version: graph.version.clone(), attempt: 1, selection: page.selection.clone(), index: 0,
    }).await.unwrap();
    assert_eq!(comparison.after.unwrap().content, GitContent::Text { text: "dirty".into() });
    let export = |attempt, selection: &str| ops.export_patch(owner.clone(), graph.scope.clone(),
        GitRangeExport { version: graph.version.clone(), attempt, selection: selection.into() });
    let patch = export(2, &page.selection).await.unwrap();
    assert!(patch.windows(6).any(|s| s == b"+dirty"));
    assert_eq!(export(2, &page.selection).await, Err(GitFailure::Stale));
    std::fs::write(dir.join("file"), "later").unwrap();
    assert_eq!(export(3, &page.selection).await, Err(GitFailure::Stale));
    let parent = ops.changes(owner.clone(), graph.scope.clone(), request(&graph.version, 2, None),
        GitCommitRange { commit: head, parent: None }).await.unwrap();
    assert_eq!(export(4, &page.selection).await, Err(GitFailure::Stale));
    assert!(export(5, &parent.selection).await.is_ok());
}

#[tokio::test]
async fn file_trace_uses_the_graph_revision_and_rejects_replayed_attempts() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("file"), "first\nsecond").unwrap();
    std::fs::write(dir.join("binary"), b"a\0b").unwrap();
    let large = vec![b'a'; keepdeck_git::blob::BLOB_MAX_BYTES + 1];
    std::fs::write(dir.join("large"), large).unwrap();
    git(dir, &["add", "file", "binary", "large"]);
    git(dir, &["commit", "-qm", "root"]);
    std::fs::write(dir.join("file"), "dirty").unwrap();
    let (ops, owner, graph) = open_history(dir).await;
    let trace = |mode, attempt, version: &str, path: &str| {
        ops.file_trace(
            owner.clone(),
            graph.scope.clone(),
            GitTraceRequest {
                version: version.into(),
                attempt,
                mode,
                offset: 0,
                commit: graph.rows[0].oid.clone(),
                path: GitName::Text(path.into()),
            },
        )
    };
    let page = trace(GitTraceMode::Blame, 1, &graph.version, "file").await.unwrap();
    assert_eq!(page.rows, graph.rows);
    assert_eq!(page.lines, [0, 0]);
    assert_eq!(page.next_offset, None);
    assert_eq!(
        trace(GitTraceMode::History, 1, &graph.version, "file").await,
        Err(GitFailure::Stale)
    );
    assert_eq!(
        trace(GitTraceMode::History, 2, "wrong", "file").await,
        Err(GitFailure::Stale)
    );
    let history = trace(GitTraceMode::History, 2, &graph.version, "file")
        .await
        .unwrap();
    assert_eq!(history.rows, graph.rows);
    assert!(history.lines.is_empty());
    assert_eq!(
        trace(GitTraceMode::Blame, 3, &graph.version, "binary").await,
        Err(GitFailure::TraceUnsupported)
    );
    assert_eq!(
        trace(GitTraceMode::Blame, 4, &graph.version, "large").await,
        Err(GitFailure::TraceTooLarge)
    );
}

#[tokio::test]
async fn the_last_changes_page_keeps_earlier_root_files_readable() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    for i in 0..129 {
        std::fs::write(dir.join(format!("file-{i:03}")), format!("content {i}")).unwrap();
    }
    git(dir, &["add", "."]);
    git(dir, &["commit", "-qm", "root"]);
    let (ops, owner, history) = open_history(dir).await;
    let range = GitCommitRange {
        commit: history.rows[0].oid.clone(),
        parent: None,
    };
    let changes = |next| {
        ops.changes(
            owner.clone(),
            history.scope.clone(),
            request(&history.version, 1, next),
            range.clone(),
        )
    };
    let first = changes(None).await.unwrap();
    assert_eq!(
        (&first.scope, &first.version),
        (&history.scope, &history.version)
    );
    assert_eq!(first.changes.len(), 128);
    let last = changes(Some(first.next.unwrap())).await.unwrap();
    assert!(last.next.is_none());
    assert_eq!(last.changes.len(), 1);
    assert_eq!(last.changes[0].index, 128);
    assert_eq!(first.selection, last.selection);
    let comparison = ops
        .compare_commit(
            owner,
            history.scope.clone(),
            GitCommitRequest {
                version: first.version,
                attempt: 1,
                selection: first.selection,
                index: first.changes[7].index,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (comparison.scope, comparison.version),
        (history.scope, history.version)
    );
    assert!(comparison.before.is_none());
    assert_eq!(
        comparison.edits.unwrap(),
        [GitLineEdit {
            before: 0,
            removed: 0,
            after: 0,
            added: 1
        }]
    );
    let after = comparison.after.unwrap();
    assert_eq!(after.path, GitName::Text("file-007".into()));
    assert_eq!(
        after.content,
        GitContent::Text {
            text: "content 7".into()
        }
    );
}

#[tokio::test]
async fn switching_merge_parents_invalidates_the_old_selection_even_for_the_same_path() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    conflicting_merge(dir);
    std::fs::write(dir.join("file"), "merged").unwrap();
    git(dir, &["add", "file"]);
    git(dir, &["commit", "-qm", "merge"]);
    let (ops, owner, history) = open_history(dir).await;
    let merge = &history.rows[0];
    let text = |s: &str| GitContent::Text { text: s.into() };
    // A file can be opened before any change table exists.
    let file = ops
        .file(
            owner.clone(),
            history.scope.clone(),
            GitFileRequest {
                version: history.version.clone(),
                attempt: 1,
                commit: merge.parents[1].clone(),
                path: GitName::Text("file".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (&file.scope, &file.version),
        (&history.scope, &history.version)
    );
    assert_eq!(file.file.content, text("theirs\n"));

    let changes = |attempt, parent: usize| {
        ops.changes(
            owner.clone(),
            history.scope.clone(),
            request(&history.version, attempt, None),
            GitCommitRange {
                commit: merge.oid.clone(),
                parent: Some(merge.parents[parent].clone()),
            },
        )
    };
    let compare = |attempt, selection: &str| {
        ops.compare_commit(
            owner.clone(),
            history.scope.clone(),
            GitCommitRequest {
                version: history.version.clone(),
                attempt,
                selection: selection.into(),
                index: 0,
            },
        )
    };
    let main = changes(1, 0).await.unwrap();
    let first = compare(2, &main.selection).await.unwrap();
    assert_eq!(first.before.unwrap().content, text("ours\n"));
    let topic = changes(2, 1).await.unwrap();
    assert_eq!(compare(3, &main.selection).await, Err(GitFailure::Stale));
    let second = compare(4, &topic.selection).await.unwrap();
    assert_eq!(second.before.unwrap(), file.file);
    assert_eq!(first.after, second.after);
    assert_eq!(second.after.unwrap().content, text("merged"));
}

#[tokio::test]
async fn separate_rows_for_the_same_path_distinguish_deletion_from_empty_text() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("empty"), "").unwrap();
    git(dir, &["add", "empty"]);
    git(dir, &["commit", "-qm", "root"]);
    git(dir, &["rm", "--cached", "-q", "empty"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let snapshot = ops.snapshot(owner.clone(), scope.clone()).await.unwrap();
    assert_eq!(snapshot.changes.len(), 2);
    let read = |attempt, index, view| {
        ops.compare_local(
            owner.clone(),
            scope.clone(),
            GitLocalRequest {
                version: snapshot.version.clone(),
                attempt,
                index,
                view,
            },
        )
    };
    let deleted = read(1, 0, GitLocalView::Staged).await.unwrap();
    let new = read(2, 1, GitLocalView::Working).await.unwrap();
    assert_eq!(deleted.after, None);
    assert_eq!(new.before, None);
    assert_eq!(deleted.edits, Some(vec![]));
    assert_eq!(new.edits, Some(vec![]));
    for side in [
        deleted.before.as_ref().unwrap(),
        new.after.as_ref().unwrap(),
    ] {
        assert_eq!(
            side.content,
            GitContent::Text {
                text: String::new()
            }
        );
    }
    assert_eq!(
        read(3, 0, GitLocalView::Working).await,
        Err(GitFailure::Stale)
    );
    assert_eq!(
        read(4, 1, GitLocalView::Staged).await,
        Err(GitFailure::Stale)
    );
}

fn conflicting_merge(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["commit", "--allow-empty", "-qm", "root"]);
    git(dir, &["branch", "topic"]);
    for (branch, text) in [("topic", "theirs\n"), ("main", "ours\n")] {
        git(dir, &["checkout", "-q", branch]);
        std::fs::write(dir.join("file"), text).unwrap();
        git(dir, &["add", "file"]);
        git(dir, &["commit", "-qm", branch]);
    }
    assert_eq!(
        command(dir)
            .args(["merge", "topic"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
}

#[tokio::test]
async fn rebase_snapshot_keeps_resolved_paths_outside_status_and_inside_checkout_scope() {
    use keepdeck_git_operations::domain::wire::{GitDetail, GitOperation};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let outside = "outside\nname";
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["commit", "--allow-empty", "-qm", "root"]);
    git(dir, &["branch", "topic"]);
    for branch in ["main", "topic"] {
        git(dir, &["checkout", "-q", branch]);
        if branch == "topic" {
            // After replaying this change HEAD will no longer identify onto.
            std::fs::write(dir.join("clean"), "first pick").unwrap();
            git(dir, &["add", "clean"]);
            git(dir, &["commit", "-qm", "first pick"]);
        }
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for path in [outside, "sub/file"] {
            std::fs::write(dir.join(path), branch).unwrap();
        }
        git(dir, &["add", "--", outside, "sub/file"]);
        git(dir, &["commit", "-qm", branch]);
    }
    let oid = |name| {
        let out = command(dir).args(["rev-parse", name]).output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let onto = oid("main");
    let pick = oid("topic");
    assert_eq!(
        command(dir)
            .args(["rebase", "--merge", "main"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    assert_ne!(oid("HEAD"), onto);

    let home = tempfile::tempdir().unwrap();
    let open = |path: &Path| {
        let state = roots(path);
        GitOperations::start(
            |_| None,
            |_, _, _| unreachable!(),
            home.path().join("git-index.json"),
            |_, _, _, _| panic!("snapshot must not write"),
            move || state.clone(),
            |_, _| None,
        )
    };
    let service = open(dir);
    let owner = service.bind().unwrap();
    let discover = |n| service.discover(owner.clone(), target(), n);
    let scope = discover(1).await.unwrap().scope;
    let read = |key| service.snapshot(owner.clone(), key);
    let first = read(scope.clone()).await.unwrap();
    assert_eq!(first.changes.len(), 2);
    assert!(first
        .changes
        .iter()
        .all(|row| matches!(row.detail, GitDetail::Unmerged { .. })));
    let repo = first.repository.unwrap();
    assert!(repo.resolved.is_empty());
    assert!(matches!(&repo.operation, GitOperation::Rebase {
        head: Some(head), onto: Some(base), ..
    } if head == &pick && base == &onto));

    // Choosing ours removes the path from status altogether.
    git(dir, &["checkout", "--ours", "--", outside]);
    git(dir, &["add", "--", outside]);
    let refreshed = read(scope).await.unwrap();
    let reopened = read(discover(2).await.unwrap().scope).await.unwrap();
    for snapshot in [refreshed, reopened] {
        assert_eq!(snapshot.changes.len(), 1);
        assert_eq!(snapshot.changes[0].path, GitName::Text("sub/file".into()));
        assert!(matches!(
            snapshot.changes[0].detail,
            GitDetail::Unmerged { .. }
        ));
        let current = snapshot.repository.unwrap();
        assert_eq!(current.operation, repo.operation);
        assert_eq!(current.resolved, [GitName::Text(outside.into())]);
    }
    let folder = open(&dir.join("sub"));
    let owner = folder.bind().unwrap();
    let scope = folder.discover(owner.clone(), target(), 1).await.unwrap();
    let limited = folder.snapshot(owner, scope.scope).await.unwrap();
    assert!(limited.repository.is_none());
    assert_eq!(limited.changes.len(), 1);
    assert_eq!(limited.changes[0].path, GitName::Text("file".into()));
}

#[tokio::test]
async fn worktrees_share_the_preview_grant_but_only_lifecycle_can_publish() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictOutcome, GitStartRequest, GitWorktreeAction as Action, GitWorktreeRequest,
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["commit", "--allow-empty", "-qm", "base"]);
    let state = roots(&dir);
    let home = tempfile::tempdir().unwrap();
    let ledger = home.path().join("git-index.json");
    let parent = home.path().canonicalize().unwrap().join("parent");
    std::fs::create_dir(&parent).unwrap();
    let destination = parent.join("child");
    let expected = destination.clone();
    let ops = GitOperations::start(
        |_| None,
        move |at, generation, plan| {
            assert_eq!(at, &target());
            assert_eq!(generation, 1);
            assert_eq!(plan.path, expected);
            Ok(GitConflictOutcome::Partial)
        },
        ledger.clone(),
        |_, _, _, _| unreachable!(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let version = ops
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap()
        .version;
    let (trees, remotes) = tokio::join!(
        ops.worktrees(owner.clone(), scope.clone()),
        ops.remotes(owner.clone(), scope.clone()),
    );
    assert!(remotes.unwrap().is_empty());
    let active = trees.unwrap().pop().unwrap();
    assert!(active.main);
    let preview = |attempt, action| {
        ops.plan_worktree(
            owner.clone(),
            scope.clone(),
            GitWorktreeRequest {
                version: version.clone(),
                attempt,
                action,
            },
        )
    };
    let start = |token| {
        ops.start_plan(
            owner.clone(),
            scope.clone(),
            GitStartRequest {
                id: uuid::Uuid::new_v4().to_string(),
                token,
            },
        )
    };
    assert_eq!(
        preview(
            1,
            Action::Lock {
                id: active.id.clone()
            }
        )
        .await
        .unwrap_err(),
        GitFailure::WorktreeMain
    );
    assert_eq!(
        preview(2, Action::Remove { id: active.id })
            .await
            .unwrap_err(),
        GitFailure::WorktreeMain
    );
    let action = Action::Detach {
        path: destination.to_str().unwrap().into(),
        commit: active.head.unwrap(),
    };
    let plan = preview(3, action.clone()).await.unwrap();
    std::fs::rename(&parent, parent.with_extension("old")).unwrap();
    std::fs::create_dir(&parent).unwrap();
    assert_eq!(start(plan.token.clone()).await, Err(GitFailure::Stale));
    let fresh = preview(4, action).await.unwrap();
    assert_eq!(
        start(fresh.token.clone()).await,
        Ok(GitConflictOutcome::Partial)
    );
    assert_eq!(start(fresh.token.clone()).await, Err(GitFailure::Stale));
    assert!(!ledger.exists());
    assert!(!destination.exists());

    git(
        &dir,
        &["worktree", "add", "--detach", destination.to_str().unwrap()],
    );
    let rows = ops
        .worktrees(owner.clone(), scope.clone())
        .await
        .unwrap();
    let linked = rows.into_iter().find(|row| !row.main).unwrap();
    let snapshot = ops.snapshot(owner.clone(), scope.clone()).await.unwrap();
    let remove = ops
        .plan_worktree(
            owner.clone(),
            scope.clone(),
            GitWorktreeRequest {
                version: snapshot.version.clone(),
                attempt: 5,
                action: Action::Remove { id: linked.id },
            },
        )
        .await
        .unwrap();
    let late = destination.join("draft");
    std::fs::write(&late, "save me").unwrap();
    assert_eq!(
        start(remove.token.clone()).await,
        Err(GitFailure::OperationDirty)
    );
    assert_eq!(std::fs::read_to_string(late).unwrap(), "save me");
}

#[tokio::test]
async fn opening_a_locked_worktree_checks_the_selected_registration_on_disk() {
    use keepdeck_git_operations::domain::wire::GitLinked;
    use keepdeck_lifecycle_api::LiveGitFolder;

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let home = tempfile::tempdir().unwrap();
    let linked = home.path().canonicalize().unwrap().join("linked");
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["commit", "--allow-empty", "-qm", "base"]);
    let path = linked.to_str().unwrap();
    git(&dir, &["worktree", "add", "--lock", "--detach", path]);
    let mut state = roots(&dir);
    let workspace = Arc::make_mut(&mut state.live.0).get_mut(&target().workspace).unwrap();
    let workspace = Arc::make_mut(workspace);
    let common = dir.join(".git");
    workspace.git_folders.insert("root".into(), LiveGitFolder {
        directory: workspace.folders["root"].clone(),
        identity: stamp(&dir).unwrap(),
        root: dir.to_str().unwrap().into(),
        common: common.to_str().unwrap().into(),
        common_identity: stamp(&common).unwrap(),
    });
    let ops = GitOperations::start(
        stamp,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, _| unreachable!(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let rows = ops.worktrees(owner.clone(), scope.clone()).await.unwrap();
    let row = rows.into_iter().find(|r| r.locked).unwrap();
    assert!(!row.prunable);
    let catalog = ops.project_worktrees(owner.clone(), scope).await.unwrap();
    let source = catalog.repositories.into_iter().find(|row| row.current).unwrap();
    assert_eq!(source.folder_id.as_deref(), Some("root"));
    let selection = GitTarget {
        folder_id: source.folder_id,
        linked: Some(GitLinked { path: row.path, registration: row.registration.unwrap() }),
        ..target()
    };
    let open = |attempt| ops.discover(owner.clone(), selection.clone(), attempt);
    assert!(open(2).await.unwrap().linked);
    let saved = linked.with_file_name("offline");
    std::fs::rename(&linked, &saved).unwrap();
    assert_eq!(open(3).await.unwrap_err(), GitFailure::Changed);
    let scope = ops.discover(owner.clone(), target(), 4).await.unwrap().scope;
    let row = ops.worktrees(owner.clone(), scope).await.unwrap().into_iter()
        .find(|row| row.locked).unwrap();
    assert!(row.registration.is_none());
    std::fs::create_dir(&linked).unwrap();
    git(&linked, &["init", "-q"]);
    assert_eq!(open(5).await.unwrap_err(), GitFailure::Changed);
}

#[tokio::test]
async fn remote_inspection_requires_the_live_grant_and_unchanged_destination() {
    use keepdeck_git_operations::domain::wire::{GitAccess, GitContactRequest, GitDirection};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    let fetch = "https://example.invalid/team/source.git";
    let push = "https://example.invalid/team/destination.git";
    git(dir, &["remote", "add", "origin", fetch]);
    git(dir, &["remote", "set-url", "--push", "origin", push]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, _| unreachable!(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let version = ops
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap()
        .version;
    let plan = |attempt, direction| {
        ops.plan_contact(
            owner.clone(),
            scope.clone(),
            GitContactRequest {
                purpose: Default::default(),
                attempt,
                version: version.clone(),
                name: "origin".into(),
                direction,
                access: GitAccess::Anonymous,
            },
        )
    };
    let first = plan(1, GitDirection::Fetch).await.unwrap();
    let second = plan(2, GitDirection::Push).await.unwrap();
    assert_eq!(first.address, fetch);
    assert_eq!(second.address, push);
    assert!(!format!("{second:?}").contains(push));
    // Keep the remote but make both addresses unsupported and local. A live
    // grant must reach validation, while a cancelled one would return Stale.
    git(dir, &["config", "remote.origin.url", "./source"]);
    git(dir, &["config", "remote.origin.pushurl", "./destination"]);
    let inspect = |token| ops.inspect_contact(owner.clone(), scope.clone(), token);
    assert_eq!(inspect(first.token.clone()).await, Err(GitFailure::Stale));
    ops.cancel_contact(owner.clone(), scope.clone(), first.token.clone());
    ops.cancel_contact("other".into(), scope.clone(), second.token.clone());
    assert_eq!(
        inspect(second.token.clone()).await,
        Err(GitFailure::RemoteUnsupported)
    );
    assert_eq!(inspect(second.token.clone()).await, Err(GitFailure::Stale));
}

#[tokio::test]
async fn local_remote_settings_do_not_require_refs_or_leave_addresses_in_the_journal() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictOutcome, GitIndexRecovery, GitIndexStatus, GitRemoteAction, GitRemoteKind,
        GitRemoteRequest, GitStartRequest,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ledger = home.path().join("git-index.json");
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        ledger.clone(),
        move |_, _, write, publish| {
            assert!(matches!(write, Write::Shared(_, _)));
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
    let version = ops
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap()
        .version;
    let list = || ops.remotes(owner.clone(), scope.clone());
    assert!(list().await.unwrap().is_empty());
    let url = "https://example.invalid/team/sample.git";
    let action = GitRemoteAction::Add {
        name: "origin".into(),
        url: url.into(),
        push: None,
    };
    let plan = ops
        .plan_remote(
            owner.clone(),
            scope.clone(),
            GitRemoteRequest {
                version,
                action,
                attempt: 1,
            },
        )
        .await
        .unwrap();
    assert!(plan.refs.is_empty() && plan.branches.is_empty());
    assert!(!format!("{plan:?}").contains("example.invalid"));
    assert_eq!(
        ops.start_plan(
            owner.clone(),
            scope.clone(),
            GitStartRequest {
                id: uuid::Uuid::new_v4().to_string(),
                token: plan.token.clone(),
            }
        )
        .await,
        Ok(GitConflictOutcome::Completed)
    );
    let remotes = list().await.unwrap();
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].url.as_deref(), Some(url));
    assert!(!format!("{remotes:?}").contains("example.invalid"));
    assert!(!std::fs::read_to_string(ledger)
        .unwrap()
        .contains("example.invalid"));
    let reopened = ops.discover(owner, target(), 2).await.unwrap();
    assert!(matches!(
        reopened.recovery,
        Some(GitIndexRecovery::Remote {
            operation: GitRemoteKind::Add,
            status: GitIndexStatus::Applied,
            ..
        })
    ));
}

#[tokio::test]
async fn submodule_contacts_and_writes_are_distinct_single_use_grants() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictOutcome, GitIndexRecovery, GitIndexStatus, GitStartRequest,
        GitSubmodulePreview, GitSubmoduleRequest, GitSubmoduleState,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-qb", "main"]);
    let lib = dir.join("lib");
    git(dir, &["init", "-qb", "main", "lib"]);
    git(&lib, &["commit", "--allow-empty", "-qm", "module"]);
    let head = || {
        let out = command(&lib).args(["rev-parse", "HEAD"]).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let oid = head();
    std::fs::write(
        dir.join(".gitmodules"),
        "[submodule \"missing\"]\n path = missing\n url = https://example.invalid/lib.git\n\
         [submodule \"lib\"]\n path = lib\n url = https://example.invalid/lib.git\n",
    ).unwrap();
    git(dir, &["add", ".gitmodules"]);
    for path in ["lib", "missing"] {
        git(dir, &["update-index", "--add", "--cacheinfo", &format!("160000,{oid},{path}")]);
    }
    git(dir, &["commit", "-qm", "parent"]);
    git(&lib, &["commit", "--allow-empty", "-qm", "advance"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        move |_, _, write, publish| {
            assert!(matches!(write, Write::Submodule { relative: "lib", child: Some(_), .. }));
            publish()
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops.discover(owner.clone(), target(), 1).await.unwrap().scope;
    let version = ops.snapshot(owner.clone(), scope.clone()).await.unwrap().version;
    let rows = ops.submodules(owner.clone(), scope.clone(), version.clone()).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].state, GitSubmoduleState::Uninitialized);
    let plan = |path: &str, current, attempt| {
        ops.plan_submodule(owner.clone(), scope.clone(), GitSubmoduleRequest {
            version: version.clone(), attempt, path: path.into(), current, index: oid.clone(), access: None,
        })
    };
    let start = |token| {
        ops.start_plan(owner.clone(), scope.clone(), GitStartRequest {
            id: uuid::Uuid::new_v4().to_string(), token,
        })
    };
    let GitSubmodulePreview::Contact(ask) = plan("missing", None, 1).await.unwrap() else { panic!() };
    assert_eq!(ask.address, "https://example.invalid/lib.git");
    assert_eq!(start(ask.token.clone()).await, Err(GitFailure::Stale));
    ops.cancel_contact(owner.clone(), scope.clone(), ask.token.clone());
    assert_eq!(ops.inspect_contact(owner.clone(), scope.clone(), ask.token.clone()).await, Err(GitFailure::Stale));
    assert!(!dir.join("missing").exists());
    let GitSubmodulePreview::Local(local) = plan("lib", Some(head()), 2).await.unwrap() else { panic!() };
    assert_eq!(start(local.token.clone()).await, Ok(GitConflictOutcome::Completed));
    assert_eq!(head(), oid);
    assert_eq!(start(local.token.clone()).await, Err(GitFailure::Stale));
    let reopened = ops.discover(owner, target(), 2).await.unwrap();
    assert!(matches!(reopened.recovery, Some(GitIndexRecovery::Submodule {
        status: GitIndexStatus::Applied, init: false, path: Some(path), oid: target_oid, ..
    }) if path == "lib" && target_oid == oid));
}

#[tokio::test]
async fn stash_conflict_has_no_grant_and_does_not_replace_the_save_receipt() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictOutcome, GitIndexRecovery, GitIndexStatus, GitStartRequest, GitStashAction,
        GitStashKind, GitStashRequest,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.invalid"]);
    git(dir, &["commit", "--allow-empty", "-m", "root"]);
    std::fs::write(dir.join("keep"), "outside").unwrap();
    let path = dir.join("private-file");
    std::fs::write(&path, "saved").unwrap();
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let journal = home.path().join("git-index.json");
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        journal.clone(),
        move |_, _, write, publish| {
            assert!(matches!(write, Write::Shared(_, _)));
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
    let snapshot = || ops.snapshot(owner.clone(), scope.clone());
    let plan = |version, action, attempt| {
        ops.plan_stash(
            owner.clone(),
            scope.clone(),
            GitStashRequest {
                version,
                action,
                attempt,
            },
        )
    };
    let start = |token| {
        ops.start_plan(
            owner.clone(),
            scope.clone(),
            GitStartRequest {
                id: uuid::Uuid::new_v4().to_string(),
                token,
            },
        )
    };
    let save = GitStashAction::Save {
        indices: vec![1],
        message: "private-message".into(),
    };
    let preview = plan(snapshot().await.unwrap().version, save, 1)
        .await
        .unwrap();
    assert!(preview.files[0].untracked);
    assert!(!format!("{preview:?}").contains("private-"));
    assert_eq!(
        start(preview.token.clone()).await,
        Ok(GitConflictOutcome::Completed)
    );
    assert!(!path.exists());
    assert_eq!(std::fs::read(dir.join("keep")).unwrap(), b"outside");
    std::fs::write(&path, "new").unwrap();
    let version = snapshot().await.unwrap().version;
    let entries = ops
        .stashes(owner.clone(), scope.clone(), version.clone())
        .await
        .unwrap();
    let pop = GitStashAction::Apply {
        key: entries[0].key.clone(),
        index: true,
        pop: true,
    };
    let blocked = plan(version, pop, 2).await.unwrap();
    assert_eq!(blocked.conflicts, [GitName::Text("private-file".into())]);
    assert_eq!(start(blocked.token.clone()).await, Err(GitFailure::Stale));
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert!(!std::fs::read_to_string(journal)
        .unwrap()
        .contains("private-"));
    let reopened = ops.discover(owner, target(), 2).await.unwrap();
    assert!(matches!(reopened.recovery, Some(GitIndexRecovery::Stash {
        operation: GitStashKind::SaveStash,
        status: GitIndexStatus::Applied, oid, ..
    }) if oid == preview.oid));
}

#[tokio::test]
async fn annotated_tag_details_and_removal_use_the_tag_object_not_the_peeled_commit() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictOutcome, GitIndexRecovery, GitIndexStatus, GitTagAction, GitTagRequest, GitStartRequest,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.invalid"]);
    git(dir, &["commit", "--allow-empty", "-m", "root"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let journal = home.path().join("git-index.json");
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        journal.clone(),
        move |_, _, write, publish| {
            assert!(matches!(write, Write::Shared(_, _)));
            publish()
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops.discover(owner.clone(), target(), 1).await.unwrap().scope;
    let snapshot = || ops.snapshot(owner.clone(), scope.clone());
    let initial = snapshot().await.unwrap();
    let GitHead::Branch { oid: commit, .. } = initial.head else { panic!() };
    let plan = |version, action, attempt| ops.plan_tag(
        owner.clone(), scope.clone(), GitTagRequest { version, action, attempt },
    );
    let start = |token| ops.start_plan(owner.clone(), scope.clone(), GitStartRequest {
        id: uuid::Uuid::new_v4().to_string(),
        token,
    });
    let name = String::from("build/test");
    let message = Some(String::from("release details\n\nbody\n"));
    let create = plan(initial.version.clone(), GitTagAction::Create {
        name: name.clone(), commit: commit.clone(), message: message.clone(),
    }, 1).await.unwrap();
    assert_ne!(create.tag.oid, commit);
    assert!(!format!("{create:?}").contains("release details"));
    assert_eq!(start(create.token.clone()).await, Ok(GitConflictOutcome::Completed));
    let version = snapshot().await.unwrap().version;
    let tag = ops.tag(owner.clone(), scope.clone(), version.clone(), name.clone()).await.unwrap();
    assert_eq!(tag, create.tag);
    assert_eq!(tag.message, message);
    let delete = |oid| GitTagAction::Delete { name: name.clone(), oid };
    assert_eq!(plan(version.clone(), delete(commit), 2).await, Err(GitFailure::Stale));
    let remove = plan(version, delete(tag.oid), 3).await.unwrap();
    assert!(remove.deleting);
    assert_eq!(start(remove.token.clone()).await, Ok(GitConflictOutcome::Completed));
    assert_eq!(snapshot().await.unwrap().version, initial.version.clone());
    assert!(!std::fs::read_to_string(journal).unwrap().contains("release details"));
    let reopened = ops.discover(owner, target(), 2).await.unwrap();
    assert!(matches!(reopened.recovery, Some(GitIndexRecovery::Tag {
        deleting: true, status: GitIndexStatus::Applied, ..
    })));
}

#[tokio::test]
async fn tracking_settings_and_local_ref_removal_use_separate_one_shot_approvals() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictOutcome, GitRemoteAction, GitRemoteRequest, GitStartRequest,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["commit", "--allow-empty", "-m", "root"]);
    git(dir, &["remote", "add", "origin", "https://example.invalid/repo"]);
    git(dir, &["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        move |_, _, write, publish| {
            assert!(matches!(write, Write::Shared(_, _)));
            publish()
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops.discover(owner.clone(), target(), 1).await.unwrap().scope;
    let snapshot = || ops.snapshot(owner.clone(), scope.clone());
    let remote = String::from("origin");
    let merge = String::from("refs/heads/topic");
    let branch = String::from("main");
    let commands = [
        GitRemoteAction::SetUpstream {
            branch: branch.clone(),
            remote: remote.clone(),
            merge: merge.clone(),
        },
        GitRemoteAction::ForgetTracking { remote, merge },
        GitRemoteAction::UnsetUpstream { branch },
    ];
    for (i, action) in commands.into_iter().enumerate() {
        let version = snapshot().await.unwrap().version;
        let plan = ops.plan_remote(
            owner.clone(), scope.clone(),
            GitRemoteRequest { version, action, attempt: i as u64 + 1 },
        ).await.unwrap();
        let tracking = plan.tracking.as_ref().unwrap();
        assert_eq!(tracking.local_oid.is_some(), i != 1);
        assert_eq!(tracking.after.is_some(), i == 0);
        if i == 1 {
            assert_eq!(plan.branches, ["main"]);
            assert!(tracking.before.as_ref().unwrap().oid.is_some());
        }
        if i == 2 {
            assert!(tracking.before.as_ref().unwrap().oid.is_none());
        }
        let apply = || ops.start_plan(owner.clone(), scope.clone(), GitStartRequest {
            id: uuid::Uuid::new_v4().to_string(),
            token: plan.token.clone(),
        });
        assert_eq!(apply().await, Ok(GitConflictOutcome::Completed));
        assert!(apply().await.is_err());
        let refs = snapshot().await.unwrap().repository.unwrap().refs;
        let local = refs.iter().find(|r| r.name == GitName::Text("refs/heads/main".into())).unwrap();
        assert_eq!(local.upstream.is_some(), i != 2);
        assert_eq!(refs.iter().any(|r| r.name == GitName::Text("refs/remotes/origin/topic".into())), i == 0);
    }
}

#[tokio::test]
async fn a_branch_claim_requires_the_latest_preview_and_reopens_as_a_receipt() {
    use keepdeck_git_operations::domain::wire::{
        GitBranchAction, GitBranchKind, GitBranchRequest, GitConflictOutcome, GitIndexRecovery,
        GitIndexStatus, GitIntegrationKind, GitPlanRequest, GitStartRequest,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["commit", "--allow-empty", "-m", "root"]);
    git(dir, &["branch", "feature"]);
    git(dir, &["switch", "feature"]);
    git(dir, &["commit", "--allow-empty", "-m", "topic"]);
    git(dir, &["switch", "main"]);
    let oid = String::from_utf8(
        command(dir)
            .args(["rev-parse", "feature"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let oid = oid.trim();
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        move |_, _, write, publish| {
            let Write::Shared(_, claim) = write else {
                panic!("no repository lock")
            };
            assert_eq!(claim.names, ["review"]);
            assert!(!claim.changes_attachment);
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
    let version = ops
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap()
        .version;
    let prior = ops
        .plan_integration(
            owner.clone(),
            scope.clone(),
            GitPlanRequest {
                mainline: None,
                version: version.clone(),
                kind: GitIntegrationKind::Merge,
                rewrite: None,
                target: oid.into(),
                reference: Some("refs/heads/feature".into()),
                attempt: 1,
            },
        )
        .await
        .unwrap();
    let plan = ops
        .plan_branch(
            owner.clone(),
            scope.clone(),
            GitBranchRequest {
                version,
                action: GitBranchAction::Create {
                    name: "review".into(),
                },
                target: oid.into(),
                reference: Some("refs/heads/feature".into()),
                attempt: 2,
            },
        )
        .await
        .unwrap();
    let wire = serde_json::to_value(&plan).unwrap();
    assert_eq!(wire["kind"], "branch");
    assert!(wire.get("evidence").is_none());
    let start = |token| {
        ops.start_plan(
            owner.clone(),
            scope.clone(),
            GitStartRequest {
                id: uuid::Uuid::new_v4().to_string(),
                token,
            },
        )
    };
    assert_eq!(start(prior.token.clone()).await, Err(GitFailure::Stale));
    assert_eq!(
        start(plan.token.clone()).await,
        Ok(GitConflictOutcome::Completed)
    );
    assert_eq!(start(plan.token.clone()).await, Err(GitFailure::Stale));
    let opened = ops.discover(owner, target(), 2).await.unwrap();
    assert!(
        matches!(opened.head, GitHead::Branch { branch: GitName::Text(name), .. } if name == "main")
    );
    assert!(matches!(opened.recovery, Some(GitIndexRecovery::Branch {
        operation: GitBranchKind::Create, target, status: GitIndexStatus::Applied, ..
    }) if target == oid));
    git(dir, &["show-ref", "--verify", "refs/heads/review"]);
}

#[tokio::test]
async fn saving_a_reflog_position_reserves_only_the_new_branch_and_records_its_target() {
    use keepdeck_git_operations::domain::wire::{
        GitBranchAction, GitBranchKind, GitBranchRequest, GitConflictOutcome, GitIndexRecovery,
        GitIndexStatus, GitStartRequest,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    for subject in ["first", "lost"] {
        git(dir, &["commit", "-q", "--allow-empty", "-m", subject]);
    }
    git(dir, &["reflog", "expire", "--expire=all", "--all"]);
    git(dir, &["reset", "--soft", "HEAD^"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        move |_, _, write, publish| {
            let Write::Shared(_, claim) = write else {
                panic!("no repository lock")
            };
            assert_eq!(claim.names, ["rescued"]);
            assert!(!claim.changes_attachment);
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
    let version = ops
        .snapshot(owner.clone(), scope.clone())
        .await
        .unwrap()
        .version;
    let reference = Some("refs/heads/main".to_owned());
    let log = ops
        .reflog(owner.clone(), scope.clone(), reference.clone())
        .await
        .unwrap();
    let [row] = &log.entries[..] else {
        panic!("expected one reset")
    };
    let old = row.previous.clone().unwrap();
    assert!(row.previous_available);
    let plan = ops
        .plan_branch(
            owner.clone(),
            scope.clone(),
            GitBranchRequest {
                version,
                reference,
                target: old.clone(),
                attempt: 1,
                action: GitBranchAction::Restore {
                    name: "rescued".into(),
                },
            },
        )
        .await
        .unwrap();
    let result = ops
        .start_plan(
            owner.clone(),
            scope,
            GitStartRequest {
                id: uuid::Uuid::new_v4().to_string(),
                token: plan.token.clone(),
            },
        )
        .await;
    assert_eq!(result, Ok(GitConflictOutcome::Completed));
    let opened = ops.discover(owner, target(), 2).await.unwrap();
    assert!(matches!(opened.recovery, Some(GitIndexRecovery::Branch {
        operation: GitBranchKind::Restore, target, status: GitIndexStatus::Applied, ..
    }) if target == old));
}

#[tokio::test]
async fn reopening_distinguishes_a_stopped_rebase_from_the_completed_skip() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictAction, GitConflictActionRequest, GitConflictOutcome, GitIndexRecovery,
        GitIndexStatus, GitIntegrationKind, GitPlanRequest, GitStartRequest,
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    conflicting_merge(dir);
    git(dir, &["merge", "--abort"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.invalid"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let discover = |n| ops.discover(owner.clone(), target(), n);
    let key = discover(1).await.unwrap().scope;
    let clean = ops.snapshot(owner.clone(), key.clone()).await.unwrap();
    let topic = command(dir).args(["rev-parse", "topic"]).output().unwrap();
    let plan = ops.plan_integration(owner.clone(), key.clone(), GitPlanRequest {
        kind: GitIntegrationKind::Rebase,
        version: clean.version,
        target: String::from_utf8(topic.stdout).unwrap().trim().into(),
        reference: Some("refs/heads/topic".into()),
        mainline: None,
        rewrite: None,
        attempt: 1,
    }).await.unwrap();
    let start = GitStartRequest {
        id: uuid::Uuid::new_v4().to_string(),
        token: plan.token.clone(),
    };
    assert_eq!(ops.start_plan(owner.clone(), key, start).await, Ok(GitConflictOutcome::Conflict));
    let reopened = discover(2).await.unwrap();
    assert!(matches!(reopened.recovery, Some(GitIndexRecovery::Integration {
        operation: GitIntegrationKind::Rebase, stopped: true, status: GitIndexStatus::Applied, ..
    })));
    let paused = ops.snapshot(owner.clone(), reopened.scope.clone()).await.unwrap();
    let skip = GitConflictActionRequest {
        id: uuid::Uuid::new_v4().to_string(),
        version: paused.version,
        action: GitConflictAction::Skip,
        token: None,
        attempt: 1,
    };
    assert_eq!(ops.apply_conflict(owner.clone(), reopened.scope, skip).await, Ok(GitConflictOutcome::Completed));
    assert!(matches!(discover(3).await.unwrap().recovery, Some(GitIndexRecovery::Conflict {
        action: GitConflictAction::Skip, stopped: false, status: GitIndexStatus::Applied, head: Some(head), ..
    }) if head == plan.head));
}

#[tokio::test]
async fn resolving_a_file_and_finishing_its_merge_are_separate_one_shot_writes() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictAction as Action, GitConflictActionRequest, GitConflictChoice,
        GitConflictOutcome, GitConflictRequest, GitIndexRecovery, GitIndexStatus,
        GitIntegrationKind, GitOperation, GitPlanRequest, GitStartRequest,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    conflicting_merge(dir);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.invalid"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let published = Arc::new(Mutex::new(Vec::new()));
    let writes = published.clone();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        move |_, _, write, publish| {
            writes
                .lock()
                .unwrap()
                .push(matches!(write, Write::Shared(_, _)));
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
    git(dir, &["merge", "--abort"]);
    let clean = ops.snapshot(owner.clone(), scope.clone()).await.unwrap();
    let topic = String::from_utf8(
        command(dir)
            .args(["rev-parse", "topic"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let plan = |attempt, kind| {
        ops.plan_integration(
            owner.clone(),
            scope.clone(),
            GitPlanRequest {
                mainline: None,
                version: clean.version.clone(),
                kind,
                rewrite: None,
                target: topic.trim().into(),
                reference: Some("refs/heads/topic".into()),
                attempt,
            },
        )
    };
    let start = |token| {
        ops.start_plan(
            owner.clone(),
            scope.clone(),
            GitStartRequest {
                id: uuid::Uuid::new_v4().to_string(),
                token,
            },
        )
    };
    let old = plan(1, GitIntegrationKind::Rebase).await.unwrap();
    let approved = plan(2, GitIntegrationKind::Merge).await.unwrap();
    assert_eq!(start(old.token.clone()).await, Err(GitFailure::Stale));
    assert_eq!(
        start(approved.token.clone()).await,
        Ok(GitConflictOutcome::Conflict)
    );
    assert_eq!(start(approved.token.clone()).await, Err(GitFailure::Stale));
    let reopened = ops.discover(owner.clone(), target(), 2).await.unwrap();
    assert!(matches!(
        reopened.recovery,
        Some(GitIndexRecovery::Integration { stopped: true, .. })
    ));
    let scope = reopened.scope;
    let apply = |version: &str, action, token, attempt| {
        ops.apply_conflict(
            owner.clone(),
            scope.clone(),
            GitConflictActionRequest {
                id: uuid::Uuid::new_v4().to_string(),
                version: version.into(),
                action,
                token,
                attempt,
            },
        )
    };
    let stopped = ops.snapshot(owner.clone(), scope.clone()).await.unwrap();
    assert_eq!(
        stopped.repository.unwrap().stop_match,
        Some(keepdeck_git_operations::domain::wire::GitStopMatch::Start)
    );
    let snapshot = || ops.snapshot(owner.clone(), scope.clone());
    let version = stopped.version;
    let read = ops
        .conflict(
            owner.clone(),
            scope.clone(),
            GitConflictRequest {
                version: version.clone(),
                index: 0,
                attempt: 1,
            },
        )
        .await
        .unwrap();
    let pick = Action::Resolve {
        index: 0,
        choice: GitConflictChoice::Theirs,
    };
    assert_eq!(
        apply(&version, pick, Some("wrong".into()), 1).await,
        Err(GitFailure::Stale)
    );
    assert_eq!(
        apply(&version, pick, Some(read.token), 2).await,
        Ok(GitConflictOutcome::Completed)
    );
    assert_eq!(apply(&version, pick, None, 2).await, Err(GitFailure::Stale));
    let ready = snapshot().await.unwrap();
    assert_eq!(
        ready.repository.as_ref().unwrap().stop_match,
        Some(keepdeck_git_operations::domain::wire::GitStopMatch::Start)
    );
    assert!(matches!(
        ready.repository.unwrap().operation,
        GitOperation::Merge { .. }
    ));
    assert_eq!(std::fs::read(dir.join("file")).unwrap(), b"theirs\n");
    assert_eq!(
        apply(&ready.version, Action::Continue, None, 3).await,
        Ok(GitConflictOutcome::Completed)
    );
    assert_eq!(
        apply(&ready.version, Action::Continue, None, 3).await,
        Err(GitFailure::Stale)
    );
    assert_eq!(*published.lock().unwrap(), vec![true, false, true]);
    assert!(matches!(
        snapshot().await.unwrap().repository.unwrap().operation,
        GitOperation::None
    ));
    let recovered = ops.discover(owner, target(), 3).await.unwrap().recovery;
    assert!(matches!(
        recovered,
        Some(GitIndexRecovery::Conflict {
            stopped: false,
            action: Action::Continue,
            status: GitIndexStatus::Applied,
            head: Some(head),
            ..
        }) if head == approved.head
    ));
}

#[tokio::test]
async fn conflict_resolution_requires_a_fresh_read_and_preserves_every_index_stage() {
    use keepdeck_git_operations::domain::wire::{
        GitConflictBlock, GitConflictRequest, GitResolutionOutcome, GitResolutionRequest,
    };
    use keepdeck_git_operations::infrastructure::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    conflicting_merge(dir);
    let file = dir.join("file");
    let index = || std::fs::read(dir.join(".git/index")).unwrap();
    let original = index();
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |selected, generation, write, publish| {
            assert_eq!(selected, &target());
            assert_eq!(generation, 1);
            assert!(matches!(write, Write::Resolution(_)));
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
    let snapshot = || ops.snapshot(owner.clone(), scope.clone());
    let read = |version: &str, attempt| {
        ops.conflict(
            owner.clone(),
            scope.clone(),
            GitConflictRequest {
                version: version.into(),
                index: 0,
                attempt,
            },
        )
    };
    let text = "ours\r\nmanual edit";
    let save = |version: &str, token: &str| {
        ops.save_resolution(
            owner.clone(),
            scope.clone(),
            GitResolutionRequest {
                version: version.into(),
                index: 0,
                token: token.into(),
                text: text.into(),
            },
        )
    };
    let version = snapshot().await.unwrap().version;
    let first = read(&version, 1).await.unwrap();
    assert_eq!(first.working, std::fs::read_to_string(&file).unwrap());
    assert!(
        matches!(first.blocks.as_slice(), [GitConflictBlock::Conflict { ours, base, theirs }]
        if ours == "ours\n" && base.is_empty() && theirs == "theirs\n")
    );
    let second = read(&version, 2).await.unwrap();
    assert_ne!(first.token, second.token);
    assert_eq!(save(&version, &first.token).await, Err(GitFailure::Stale));
    std::fs::write(&file, "external edit").unwrap();
    assert_eq!(save(&version, &second.token).await, Err(GitFailure::Stale));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "external edit");

    let version = snapshot().await.unwrap().version;
    let current = read(&version, 3).await.unwrap();
    assert_eq!(current.working, "external edit");
    assert_eq!(
        save(&version, &current.token).await,
        Ok(GitResolutionOutcome::Saved)
    );
    assert_eq!(save(&version, &current.token).await, Err(GitFailure::Stale));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    let version = snapshot().await.unwrap().version;
    let reopened = read(&version, 4).await.unwrap();
    assert_eq!(reopened.working, text);
    ops.revoke(owner.clone());
    assert_eq!(
        save(&version, &reopened.token).await,
        Err(GitFailure::Revoked)
    );
    assert_eq!(index(), original);
}

#[tokio::test]
async fn conflict_compares_selected_stages_and_distinguishes_a_missing_base() {
    use keepdeck_git_operations::domain::wire::GitConflictSide::{Base, Ours, Theirs, Working};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    conflicting_merge(dir);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let snapshot = ops.snapshot(owner.clone(), scope.clone()).await.unwrap();
    let read = |attempt, before, after| {
        ops.compare_local(
            owner.clone(),
            scope.clone(),
            GitLocalRequest {
                version: snapshot.version.clone(),
                attempt,
                index: 0,
                view: GitLocalView::Conflict { before, after },
            },
        )
    };
    let pair = read(1, Ours, Theirs).await.unwrap();
    assert_eq!(
        pair.before.as_ref().unwrap().content,
        GitContent::Text {
            text: "ours\n".into()
        }
    );
    assert_eq!(
        pair.after.as_ref().unwrap().content,
        GitContent::Text {
            text: "theirs\n".into()
        }
    );
    let pair = read(2, Base, Working).await.unwrap();
    assert!(pair.before.is_none());
    assert_eq!(
        pair.after.as_ref().unwrap().content,
        GitContent::Text {
            text: std::fs::read_to_string(dir.join("file")).unwrap()
        }
    );
    assert_eq!(read(3, Theirs, Theirs).await, Err(GitFailure::Stale));
}

#[tokio::test]
async fn index_actions_use_the_selected_axis_and_preserve_unselected_changes() {
    use keepdeck_git_operations::domain::wire::{
        GitIndexAction::*, GitIndexDecision::*, GitIndexOutcome, GitIndexRequest,
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |target_ref, generation, _, publish| {
            assert_eq!(target_ref, &target());
            assert_eq!(generation, 1);
            publish()
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let key = service
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let read = || service.snapshot(owner.clone(), key.clone());
    let prepare = |version, attempt, action, indices| {
        service.prepare_index(
            owner.clone(),
            key.clone(),
            GitIndexRequest {
                version,
                attempt,
                action,
                selection: GitIndexSelection::Files { indices },
            },
        )
    };
    let decide = |id, decision| service.decide_index(owner.clone(), key.clone(), id, decision);
    for file in ["a", "b", "c"] {
        std::fs::write(dir.join(file), file).unwrap();
    }
    let snapshot = read().await.unwrap();
    let plan = prepare(snapshot.version, 1, Stage, vec![2, 0])
        .await
        .unwrap();
    assert_eq!(plan.changes.len(), 2);
    assert!(!dir.join(".git/index").exists());
    std::fs::write(dir.join("c"), "changed").unwrap();
    assert_eq!(decide(plan.id, Apply).await, Err(GitFailure::Stale));
    assert!(!dir.join(".git/index").exists());
    let snapshot = read().await.unwrap();
    let plan = prepare(snapshot.version, 2, Stage, vec![2, 0])
        .await
        .unwrap();
    assert_eq!(
        decide(plan.id.clone(), Apply).await,
        Ok(GitIndexOutcome::Applied)
    );
    assert_eq!(decide(plan.id, Status).await, Ok(GitIndexOutcome::Applied));
    assert_eq!(
        command(dir).arg("ls-files").output().unwrap().stdout,
        b"a\nc\n"
    );
    std::fs::write(dir.join("a"), "working").unwrap();
    let snapshot = read().await.unwrap();
    let plan = prepare(snapshot.version, 3, Unstage, vec![0])
        .await
        .unwrap();
    assert_eq!(decide(plan.id, Apply).await, Ok(GitIndexOutcome::Applied));
    assert_eq!(
        command(dir).arg("ls-files").output().unwrap().stdout,
        b"c\n"
    );
    assert_eq!(std::fs::read(dir.join("a")).unwrap(), b"working");
    git(dir, &["commit", "-qm", "initial"]);
    git(dir, &["mv", "c", "renamed"]);
    std::fs::write(dir.join("renamed"), "second").unwrap();
    let snapshot = read().await.unwrap();
    let row = snapshot
        .changes
        .iter()
        .position(|row| row.staged == 'R')
        .unwrap() as u32;
    let plan = prepare(snapshot.version.clone(), 4, Stage, vec![row])
        .await
        .unwrap();
    assert_eq!(plan.changes.len(), 1);
    assert_eq!(
        decide(plan.id, Cancel).await,
        Ok(GitIndexOutcome::Cancelled)
    );
    let plan = prepare(snapshot.version, 5, Unstage, vec![row])
        .await
        .unwrap();
    assert_eq!(plan.changes.len(), 2);
    let id = plan.id.clone();
    assert_eq!(decide(plan.id, Apply).await, Ok(GitIndexOutcome::Applied));
    assert_eq!(
        command(dir).arg("ls-files").output().unwrap().stdout,
        b"c\n"
    );
    assert_eq!(std::fs::read(dir.join("renamed")).unwrap(), b"second");

    use keepdeck_git_operations::domain::wire::{GitIndexRecovery, GitIndexStatus};
    drop(service);
    let state = roots(dir);
    let reopened = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, _| panic!("discovery must never publish an index"),
        move || state.clone(),
        |_, _| None,
    );
    let scope = reopened
        .discover(reopened.bind().unwrap(), target(), 1)
        .await
        .unwrap();
    assert!(matches!(scope.recovery, Some(GitIndexRecovery::Receipt {
        id: receipt, action: Unstage, count: 1, lines: false, status: GitIndexStatus::Applied, ..
    }) if receipt == id));
}

#[tokio::test]
async fn damaged_journal_allows_reading_but_blocks_index_and_ref_publication() {
    use keepdeck_git_operations::domain::wire::{
        GitIndexAction, GitIndexDecision, GitIndexRecovery, GitIndexRequest,
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("file"), b"original").unwrap();
    git(dir, &["add", "file"]);
    std::fs::write(dir.join("file"), b"working").unwrap();
    let original = std::fs::read(dir.join(".git/index")).unwrap();
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("git-index.json");
    std::fs::write(&path, b"{").unwrap();
    let state = roots(dir);
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        path.clone(),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let scope = service.discover(owner.clone(), target(), 1).await.unwrap();
    assert_eq!(scope.recovery, Some(GitIndexRecovery::Unavailable));
    let snapshot = service
        .snapshot(owner.clone(), scope.scope.clone())
        .await
        .unwrap();
    git(dir, &["config", "user.name", "Local"]);
    git(dir, &["config", "user.email", "local@example.invalid"]);
    assert_eq!(
        service
            .commit(
                owner.clone(),
                scope.scope.clone(),
                GitLocalCommitRequest {
                    id: uuid::Uuid::new_v4().to_string(),
                    version: snapshot.version.clone(),
                    attempt: 1,
                    message: "Must not publish".into(),
                }
            )
            .await,
        Err(GitFailure::IndexJournal)
    );
    assert!(!command(dir)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .unwrap()
        .status
        .success());
    let plan = service
        .prepare_index(
            owner.clone(),
            scope.scope.clone(),
            GitIndexRequest {
                version: snapshot.version,
                attempt: 1,
                action: GitIndexAction::Stage,
                selection: GitIndexSelection::Files { indices: vec![0] },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        service
            .decide_index(owner, scope.scope, plan.id, GitIndexDecision::Apply)
            .await,
        Err(GitFailure::IndexJournal)
    );
    assert_eq!(std::fs::read(path).unwrap(), b"{");
    assert_eq!(std::fs::read(dir.join(".git/index")).unwrap(), original);
    assert_eq!(std::fs::read(dir.join("file")).unwrap(), b"working");
}

#[tokio::test]
async fn lines_belong_to_one_comparison_and_update_only_the_index() {
    use keepdeck_git_operations::domain::wire::{
        GitIndexAction::*, GitIndexDecision::Apply, GitIndexOutcome, GitIndexRequest, GitLineRange,
        GitLineSide::*,
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    let file = dir.join("text");
    let gap = "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n";
    let original = format!("A\r\nB\r\n{gap}end");
    let working = format!("X\r\nY\r\n{gap}last");
    std::fs::write(&file, &original).unwrap();
    git(dir, &["add", "text"]);
    git(dir, &["commit", "-qm", "initial"]);
    std::fs::write(&file, &working).unwrap();
    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, publish| publish(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let key = service
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let read = || service.snapshot(owner.clone(), key.clone());
    let compare = |version, attempt, view| {
        service.compare_local(
            owner.clone(),
            key.clone(),
            GitLocalRequest {
                index: 0,
                view,
                version,
                attempt,
            },
        )
    };
    let prepare = |version, attempt, action, comparison, ranges| {
        service.prepare_index(
            owner.clone(),
            key.clone(),
            GitIndexRequest {
                version,
                attempt,
                action,
                selection: GitIndexSelection::Lines {
                    index: 0,
                    comparison,
                    ranges,
                },
            },
        )
    };
    let apply = |id| service.decide_index(owner.clone(), key.clone(), id, Apply);
    let check = |expected: &str| {
        let staged = command(dir).args(["show", ":text"]).output().unwrap();
        assert!(staged.status.success());
        assert_eq!(staged.stdout, expected.as_bytes());
        assert_eq!(std::fs::read(&file).unwrap(), working.as_bytes());
    };
    let line = |edit, side, start| GitLineRange {
        edit,
        side,
        start,
        end: start + 1,
    };
    let version = read().await.unwrap().version;
    let pair = compare(version.clone(), 1, GitLocalView::Working)
        .await
        .unwrap();
    assert_eq!(pair.edits.as_ref().unwrap().len(), 2);
    let lines = vec![line(0, Before, 1), line(0, After, 0)];
    compare(version.clone(), 2, GitLocalView::Working)
        .await
        .unwrap();
    assert_eq!(
        prepare(version.clone(), 1, Stage, 1, lines.clone()).await,
        Err(GitFailure::Stale)
    );
    assert_eq!(
        prepare(version.clone(), 2, Unstage, 2, lines.clone()).await,
        Err(GitFailure::Stale)
    );
    let plan = prepare(version, 3, Stage, 2, lines).await.unwrap();
    check(&original);
    assert_eq!(apply(plan.id).await, Ok(GitIndexOutcome::Applied));
    check(&format!("A\r\nX\r\n{gap}end"));
    let mm = read().await.unwrap();
    assert_eq!((mm.changes[0].staged, mm.changes[0].unstaged), ('M', 'M'));
    let unstaged = compare(mm.version.clone(), 3, GitLocalView::Working)
        .await
        .unwrap();
    // X is now context only on the working side. Find the final edit
    // independently in each comparison.
    let last = |pair: &keepdeck_git_operations::domain::wire::GitComparison| {
        let edits = pair.edits.as_ref().unwrap();
        let pos = edits.len() as u32 - 1;
        assert_eq!(edits.last().unwrap().before, 9);
        vec![line(pos, Before, 0), line(pos, After, 0)]
    };
    let plan = prepare(mm.version, 4, Stage, 3, last(&unstaged))
        .await
        .unwrap();
    assert_eq!(apply(plan.id).await, Ok(GitIndexOutcome::Applied));
    check(&format!("A\r\nX\r\n{gap}last"));
    let version = read().await.unwrap().version;
    let staged = compare(version.clone(), 4, GitLocalView::Staged)
        .await
        .unwrap();
    let plan = prepare(version, 5, Unstage, 4, last(&staged))
        .await
        .unwrap();
    assert_eq!(apply(plan.id).await, Ok(GitIndexOutcome::Applied));
    check(&format!("A\r\nX\r\n{gap}end"));
}

#[tokio::test]
async fn index_refusals_distinguish_limits_and_unsupported_files_without_staging_a_prefix() {
    use keepdeck_git::index::MAX_PATHS;
    use keepdeck_git_operations::domain::wire::{GitIndexAction, GitIndexRequest};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join(".gitattributes"), "filtered filter=external\n").unwrap();
    std::fs::write(dir.join("filtered"), "data").unwrap();
    std::fs::File::create(dir.join("large"))
        .unwrap()
        .set_len(17 * 1024 * 1024)
        .unwrap();
    for i in 3..=MAX_PATHS {
        std::fs::write(dir.join(format!("other-{i}")), []).unwrap();
    }

    let state = roots(dir);
    let home = tempfile::tempdir().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("git-index.json"),
        |_, _, _, _| panic!("refused selection reached publication"),
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let key = service
        .discover(owner.clone(), target(), 1)
        .await
        .unwrap()
        .scope;
    let snapshot = service.snapshot(owner.clone(), key.clone()).await.unwrap();
    assert_eq!(snapshot.changes.len(), MAX_PATHS + 1);
    let prepare = |attempt, indices| {
        service.prepare_index(
            owner.clone(),
            key.clone(),
            GitIndexRequest {
                version: snapshot.version.clone(),
                attempt,
                action: GitIndexAction::Stage,
                selection: GitIndexSelection::Files { indices },
            },
        )
    };
    assert_eq!(
        prepare(1, (0..=MAX_PATHS as u32).collect()).await,
        Err(GitFailure::IndexTooLarge)
    );
    let row = |name: &str| {
        let path = GitName::Text(name.into());
        snapshot
            .changes
            .iter()
            .position(|c| c.path == path)
            .unwrap() as u32
    };
    let ordinary = row("other-3");
    assert_eq!(
        prepare(2, vec![ordinary, row("large")]).await,
        Err(GitFailure::IndexTooLarge)
    );
    assert_eq!(
        prepare(3, vec![ordinary, row("filtered")]).await,
        Err(GitFailure::IndexUnsupported)
    );
    assert_eq!(
        prepare(4, vec![ordinary, ordinary]).await,
        Err(GitFailure::Stale)
    );
    assert!(!dir.join(".git/index").exists());
}

#[tokio::test]
async fn confirmed_writes_do_not_follow_a_replacement_at_the_same_path() {
    use keepdeck_git_operations::domain::wire::{
        GitBranchAction, GitBranchRequest, GitIndexAction, GitIndexDecision, GitIndexRequest,
        GitStartRequest,
    };
    use std::{fs, os::unix::fs::MetadataExt};

    fn state(dir: &Path) -> Vec<Vec<u8>> {
        let refs = command(dir)
            .args([
                "for-each-ref",
                "--format=%(refname) %(objectname) %(symref)",
            ])
            .output()
            .unwrap();
        assert!(refs.status.success());
        for lock in [
            ".git/index.lock",
            ".git/HEAD.lock",
            ".git/refs/heads/review.lock",
        ] {
            assert!(!dir.join(lock).exists());
        }
        let mut files = vec![refs.stdout];
        for name in [".git/HEAD", ".git/index", "f"] {
            files.push(fs::read(dir.join(name)).unwrap());
        }
        files
    }

    for branch in [false, true] {
        for replace_git in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("repo");
            let old = tmp.path().join("old");
            fs::create_dir(&dir).unwrap();
            git(&dir, &["init", "-q", "-b", "main"]);
            fs::write(dir.join("f"), "base").unwrap();
            git(&dir, &["add", "f"]);
            git(&dir, &["commit", "-qm", "root"]);
            git(&dir, &["branch", "feature"]);
            fs::write(dir.join("f"), "index").unwrap();
            git(&dir, &["add", "f"]);
            fs::write(dir.join("f"), "working").unwrap();
            let roots = roots(&dir);
            let ops = GitOperations::start(
                |_| None,
                |_, _, _| unreachable!(),
                tmp.path().join("journal"),
                |_, _, _, publish| publish(),
                move || roots.clone(),
                |_, _| None,
            );
            let owner = ops.bind().unwrap();
            let key = ops
                .discover(owner.clone(), target(), 1)
                .await
                .unwrap()
                .scope;
            let version = ops
                .snapshot(owner.clone(), key.clone())
                .await
                .unwrap()
                .version;
            let token = if branch {
                let output = command(&dir)
                    .args(["rev-parse", "feature"])
                    .output()
                    .unwrap();
                ops.plan_branch(
                    owner.clone(),
                    key.clone(),
                    GitBranchRequest {
                        version,
                        attempt: 1,
                        action: GitBranchAction::Create {
                            name: "review".into(),
                        },
                        target: String::from_utf8(output.stdout).unwrap().trim().into(),
                        reference: Some("refs/heads/feature".into()),
                    },
                )
                .await
                .unwrap()
                .token
                .clone()
            } else {
                ops.prepare_index(
                    owner.clone(),
                    key.clone(),
                    GitIndexRequest {
                        version,
                        attempt: 1,
                        action: GitIndexAction::Stage,
                        selection: GitIndexSelection::Files { indices: vec![0] },
                    },
                )
                .await
                .unwrap()
                .id
                .clone()
            };
            let original = state(&dir);
            fs::rename(&dir, &old).unwrap();
            fs::create_dir(&dir).unwrap();
            assert_ne!(
                fs::metadata(&dir).unwrap().ino(),
                fs::metadata(&old).unwrap().ino()
            );
            if replace_git {
                fn copy_tree(from: &Path, to: &Path) {
                    for entry in fs::read_dir(from).unwrap() {
                        let entry = entry.unwrap();
                        let target = to.join(entry.file_name());
                        if entry.file_type().unwrap().is_dir() {
                            fs::create_dir(&target).unwrap();
                            copy_tree(&entry.path(), &target);
                        } else {
                            fs::copy(entry.path(), target).unwrap();
                        }
                    }
                }
                copy_tree(&old, &dir);
            } else {
                // Preserve both private metadata and file identities. Only the root changed.
                for name in [".git", "f"] {
                    fs::rename(old.join(name), dir.join(name)).unwrap();
                }
            }
            assert_eq!(state(&dir), original);
            let result = if branch {
                ops.start_plan(
                    owner,
                    key,
                    GitStartRequest {
                        id: uuid::Uuid::new_v4().to_string(),
                        token,
                    },
                )
                .await
                .map(|_| ())
            } else {
                ops.decide_index(owner, key, token, GitIndexDecision::Apply)
                    .await
                    .map(|_| ())
            };
            assert_eq!(state(&dir), original);
            if replace_git {
                assert_eq!(state(&old), original);
            } else {
                assert_eq!(fs::read_dir(old).unwrap().count(), 0);
            }
            // Stage verifies the checkout directly. Branch creation first
            // captures journal evidence, which also verifies the pinned root.
            assert!(
                matches!(result, Err(GitFailure::Changed | GitFailure::Stale)),
                "branch={branch}, replace_git={replace_git}, result={result:?}"
            );
            assert!(!tmp.path().join("journal").exists());
        }
    }
}

#[tokio::test]
async fn setup_only_writes_the_selected_live_root_and_consumes_approval_once() {
    use keepdeck_git_operations::domain::wire::{GitConflictOutcome, GitSetup};
    use keepdeck_git_operations::infrastructure::Write;
    let home = tempfile::tempdir().unwrap();
    let workspace = home.path().join("project");
    let other = home.path().join("team");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::create_dir(&other).unwrap();
    let team = TeamId("team".into());
    let mut state = roots(&workspace);
    Arc::make_mut(Arc::make_mut(&mut state.live.0).get_mut(&target().workspace).unwrap())
        .teams.insert(team.clone(), LiveDirectory {
            cwd: other.to_str().unwrap().into(), assigned_at: 5, generation: 2,
        });
    let selected = GitTarget { team: Some(GitTeam { id: team, assigned_at: 5 }), folder_id: None, ..target() };
    let expected = selected.clone();
    let path = other.canonicalize().unwrap();
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("journal"),
        move |at, generation, kind, publish| {
            assert_eq!(at, &expected);
            assert_eq!(generation, 2);
            assert!(matches!(kind, Write::Setup(dir) if dir == path));
            publish()
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let discover = |at, sequence| service.discover(owner.clone(), at, sequence);
    let init = |sequence| service.setup(owner.clone(), sequence, GitSetup::Init);
    assert_eq!(discover(target(), 1).await, Err(GitFailure::NotCheckout));
    assert_eq!(discover(selected.clone(), 2).await, Err(GitFailure::NotCheckout));
    assert_eq!(init(1).await, Err(GitFailure::Revoked));
    service.cancel_setup(owner.clone(), 2);
    assert_eq!(init(2).await, Err(GitFailure::RemoteCancelled));
    assert_eq!(discover(selected.clone(), 3).await, Err(GitFailure::NotCheckout));
    assert_eq!(init(3).await, Ok(GitConflictOutcome::Completed));
    assert_eq!(init(3).await, Err(GitFailure::Revoked));
    assert!(!workspace.join(".git").exists());
    let scope = discover(selected, 4).await.unwrap();
    assert!(matches!(scope.head, GitHead::Unborn { .. }));
    assert_eq!(init(4).await, Err(GitFailure::Revoked));
    std::fs::write(workspace.join(".git"), b"broken").unwrap();
    assert_eq!(discover(target(), 5).await, Err(GitFailure::Unavailable));
    assert_eq!(init(5).await, Err(GitFailure::Revoked));
    assert_eq!(std::fs::read(workspace.join(".git")).unwrap(), b"broken");
}

#[tokio::test]
async fn setup_revocation_while_waiting_for_the_lease_never_installs_the_checkout() {
    use keepdeck_git_operations::domain::wire::GitSetup;
    let home = tempfile::tempdir().unwrap();
    let state = roots(home.path());
    let (arrive, reached) = tokio::sync::oneshot::channel();
    let arrive = Mutex::new(Some(arrive));
    let (release, wait) = std::sync::mpsc::channel();
    let wait = Mutex::new(wait);
    let (result, observed) = tokio::sync::oneshot::channel();
    let result = Mutex::new(Some(result));
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("journal"),
        move |_, _, _, publish| {
            arrive.lock().unwrap().take().unwrap().send(()).unwrap();
            wait.lock().unwrap().recv_timeout(std::time::Duration::from_secs(10)).unwrap();
            let reply = publish();
            result.lock().unwrap().take().unwrap().send(reply).unwrap();
            reply
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    assert_eq!(service.discover(owner.clone(), target(), 1).await, Err(GitFailure::NotCheckout));
    let background = service.clone();
    let caller = owner.clone();
    let task = tokio::spawn(async move { background.setup(caller, 1, GitSetup::Init).await });
    reached.await.unwrap();
    service.page_gone();
    // Wait until revocation has been processed, independently of the
    // installer's reply, which now waits for the publication result.
    assert_eq!(service.discover(owner, target(), 2).await, Err(GitFailure::Revoked));
    release.send(()).unwrap();
    assert_eq!(observed.await.unwrap(), Err(GitFailure::Revoked));
    assert_eq!(task.await.unwrap(), Err(GitFailure::Revoked));
    assert!(!home.path().join(".git").exists());
}

#[tokio::test]
async fn setup_reports_publication_after_reselection_without_closing_the_new_scope() {
    use keepdeck_git_operations::domain::wire::{GitConflictOutcome, GitSetup};
    let home = tempfile::tempdir().unwrap();
    let state = roots(home.path());
    let (arrive, reached) = tokio::sync::oneshot::channel();
    let arrive = Mutex::new(Some(arrive));
    let (release, wait) = std::sync::mpsc::channel();
    let wait = Mutex::new(wait);
    let service = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("journal"),
        move |_, _, _, publish| {
            publish()?;
            arrive.lock().unwrap().take().unwrap().send(()).unwrap();
            wait.lock().unwrap().recv_timeout(std::time::Duration::from_secs(10)).unwrap();
            Ok(())
        },
        move || state.clone(),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    assert_eq!(service.discover(owner.clone(), target(), 1).await, Err(GitFailure::NotCheckout));
    let background = service.clone();
    let caller = owner.clone();
    let task = tokio::spawn(async move { background.setup(caller, 1, GitSetup::Init).await });
    reached.await.unwrap();
    let scope = service.discover(owner.clone(), target(), 2).await.unwrap();
    release.send(()).unwrap();
    assert_eq!(task.await.unwrap(), Ok(GitConflictOutcome::Completed));
    assert!(service.snapshot(owner, scope.scope).await.is_ok());
}

#[tokio::test]
async fn rewrite_reads_the_exact_ancestor_range_and_warns_about_published_commits() {
    use keepdeck_git_operations::domain::wire::{
        GitIntegrationKind, GitPlanRequest, GitRewriteRequest, GitRewriteAction, GitRelation,
    };
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("repo");
    std::fs::create_dir(&dir).unwrap();
    let root = dir.as_path();
    git(root, &["init", "-q", "-b", "main"]);
    let commit = |text| {
        git(root, &["commit", "-q", "--allow-empty", "-m", text]);
        let out = command(root).args(["rev-parse","HEAD"]).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let base = commit("root");
    let a = commit("first\n\nbody");
    let b = commit("second");
    git(root, &["update-ref", "refs/remotes/origin/main", &a]);
    let state = roots(root);
    let ops = GitOperations::start(
        |_| None,
        |_, _, _| unreachable!(),
        home.path().join("journal"),
        |_, _, _, _| unreachable!(),
        move || state.clone(),
        |_, _| None,
    );
    let owner = ops.bind().unwrap();
    let scope = ops.discover(owner.clone(), target(), 1).await.unwrap().scope;
    let version = ops.snapshot(owner.clone(), scope.clone()).await.unwrap().version;
    let plan = |attempt, rewrite| ops.plan_integration(owner.clone(), scope.clone(), GitPlanRequest {
        mainline: None,
        attempt, version:version.clone(), target:base.clone(), reference:None,
        kind:GitIntegrationKind::Rebase, rewrite,
    });
    let standard = plan(1,None).await.unwrap();
    assert_eq!(standard.relation,GitRelation::Current);
    assert!(standard.commits.is_empty() && standard.rewrite.is_none());
    let interactive = plan(2,Some(GitRewriteRequest::Plan{ steps:None })).await.unwrap();
    assert!(interactive.published);
    let rewrite = interactive.rewrite.as_ref().unwrap();
    assert_eq!(rewrite.groups[0].message, "first\n\nbody\n");
    let mut steps = rewrite.steps.clone();
    assert_eq!(steps[0].oid,a);
    assert_eq!(steps[1].oid,b);
    steps.reverse();
    steps[1].action = GitRewriteAction::Fixup;
    let revised = plan(3,Some(GitRewriteRequest::Plan{steps:Some(steps)})).await.unwrap();
    assert_ne!(interactive.token,revised.token);
    let groups = &revised.rewrite.as_ref().unwrap().groups;
    assert_eq!(groups.len(),1);
    assert_eq!(groups[0].members,[b,a]);
    assert_eq!(groups[0].message,"second\n");
}

#[path = "scopes/reset.rs"]
mod reset;
#[path = "scopes/rewrite.rs"]
mod rewrite;

#[path = "scopes/single.rs"]
mod single;

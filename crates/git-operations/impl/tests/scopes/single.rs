use super::{command, git, roots, target, GitOperations};
use keepdeck_git_operations::domain::wire::{
    GitConflictOutcome as Outcome, GitFailure, GitIntegrationKind as Kind, GitIntegrationPlan,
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
}

impl Session {
    async fn open(root: &Path) -> Self {
        let state = roots(root);
        let ops = GitOperations::start(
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
        let scope = ops
            .discover(owner.clone(), target(), 1)
            .await
            .unwrap()
            .scope;
        Self { ops, owner, scope }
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
    let session = Session::open(root).await;
    for (index, (kind, expected, body)) in [
        (Kind::CherryPick, Outcome::Completed, "applied"),
        (Kind::CherryPick, Outcome::Empty, "applied"),
        (Kind::Revert, Outcome::Completed, "base"),
        (Kind::Revert, Outcome::Empty, "base"),
    ]
    .into_iter()
    .enumerate()
    {
        let plan = session
            .preview(kind, &source, None, index as u64 + 1)
            .await
            .unwrap();
        assert_eq!(plan.branch, "main");
        assert_eq!(plan.relation, GitRelation::Single);
        assert_eq!(plan.commits[0].oid, source);
        assert_eq!(session.start(&plan).await, Ok(expected));
        assert_eq!(session.start(&plan).await, Err(GitFailure::Stale));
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

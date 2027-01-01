//! Host-only Git port. The trusted main page holds the activation key.
//! External plugin guests have no RPC route to these commands.

use crate::window_frame::MAIN;
use keepdeck_fsm_runtime::At;
use keepdeck_git_operations::domain::wire::{
    GitBranchSummary, GitBranchTarget, GitSyncOptions, GitSyncPreferences, GitSyncResult,
    GitSubmodule, GitSubmodulePreview, GitSubmoduleRequest, GitResetPlan, GitResetPoint,
    GitResetRequest, GitDiscardPlan, GitDiscardPoint, GitDiscardRequest, GitRecoveryExport,
    GitStashEntry, GitStashPlan, GitStashRequest, GitTag, GitTagPlan, GitTagRequest, GitBranchPlan,
    GitBranchRefusal, GitBranchRequest, GitRemote, GitRemotePlan, GitRemoteRequest, GitCommitPlan,
    GitCommitPlanRequest, GitContact, GitContactRequest, GitInspection, GitCommitPage,
    GitCommitRange, GitCommitRequest, GitCommitRequirements, GitCommitResult,
    GitConflictActionRequest, GitConflictOutcome, GitIntegrationPlan, GitPlanRequest,
    GitStartRequest, GitComparison, GitConflictFile, GitConflictRequest, GitFailure, GitFile,
    GitFileRequest, GitRangeChoice, GitRangeExport, GitReflog, GitGraphPage, GitGraphRecord,
    GitGraphRequest, GitGraphWindowPage, GitGraphWindowRequest,
    GitIndexDecision, GitIndexOutcome, GitIndexPlan, GitIndexRequest, GitLocalCommitRequest,
    GitLocalRequest, GitNotice, GitResolutionOutcome, GitResolutionRequest, GitScope, GitSearch,
    GitSnapshot, GitTarget, GitTreeDirectory, GitTracePage, GitTraceRequest, GitTreePage,
    GitProjectWorktrees, GitWorktree, GitWorktreePlan, GitWorktreeRequest,
};
use keepdeck_git_operations::domain::Roots;
use keepdeck_git_operations::infrastructure::GitOperations;
use keepdeck_lifecycle::domain::machine::State;
use tauri::{Manager, Runtime, Webview};
use tokio::sync::watch;

type Lifecycle = watch::Receiver<At<State>>;

fn latest(states: &Lifecycle) -> Roots {
    if states.has_changed().is_err() {
        return Roots {
            version: u64::MAX,
            ..Roots::default()
        };
    }
    let at = states.borrow();
    Roots {
        version: at.version,
        live: at.value.live_roots().clone(),
    }
}

pub fn start(
    machine: keepdeck_lifecycle::infrastructure::requester::Requester,
    locks: crate::worktree::RepoLocks,
    journal: std::path::PathBuf,
) -> GitOperations {
    let mut states = machine.machine().state();
    let source = states.clone();
    let lifecycle = machine.clone();
    let service = GitOperations::start(
        crate::worktree::project::folder_stamp,
        move |target, generation, plan| {
            use keepdeck_lifecycle_api::worktree::Status;
            let outcome = crate::worktree::manage_worktree(&lifecycle, target, generation, plan)?;
            Ok(match outcome.status {
                Status::Completed => GitConflictOutcome::Completed,
                Status::Partial => GitConflictOutcome::Partial,
                Status::Unknown => GitConflictOutcome::Unknown,
            })
        },
        journal,
        move |target, generation, write, publish| {
            locks.with_write(&machine, target, generation, write, publish)
        },
        move || latest(&source),
        |checkout, signal| {
            let layout = checkout.layout();
            let watchers = crate::project_git::watch_checkout(
                checkout.selected(),
                &layout.private,
                &layout.common,
                signal,
            )
            .ok()?;
            Some(Box::new(watchers))
        },
    );
    let link = service.clone();
    tokio::spawn(async move {
        let mut sent = None;
        loop {
            {
                let at = states.borrow_and_update();
                let roots = at.value.live_roots();
                if sent.as_ref() != Some(roots) {
                    if !link.refresh(Roots {
                        version: at.version,
                        live: roots.clone(),
                    }) {
                        return;
                    }
                    sent = Some(roots.clone());
                }
            }
            if states.changed().await.is_err() {
                link.refresh(latest(&states));
                return;
            }
        }
    });
    service
}

pub fn page_gone<R: Runtime>(app: &tauri::AppHandle<R>, label: &str) {
    if label == MAIN {
        if let Some(service) = app.try_state::<GitOperations>() {
            service.page_gone();
        }
    }
}

fn main_page<R: Runtime>(view: &Webview<R>) -> Result<(), GitFailure> {
    (view.label() == MAIN)
        .then_some(())
        .ok_or(GitFailure::Revoked)
}

#[tauri::command]
pub fn git_operations_bind<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
) -> Result<String, GitFailure> {
    main_page(&webview)?;
    git.bind()
}

#[tauri::command]
pub fn git_operations_revoke<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
) -> Result<(), GitFailure> {
    main_page(&webview)?;
    git.revoke(owner);
    Ok(())
}

#[tauri::command]
pub async fn git_operations_discover<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    target: GitTarget,
    selection: u64,
    expected_folder_path: Option<String>,
) -> Result<GitScope, GitFailure> {
    main_page(&webview)?;
    match expected_folder_path {
        Some(path) => git.discover_at(owner, target, selection, Some(path)).await,
        None => git.discover(owner, target, selection).await,
    }
}

#[tauri::command]
pub async fn git_operations_setup<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    selection: u64,
    request: keepdeck_git_operations::domain::wire::GitSetup,
) -> Result<GitConflictOutcome, GitFailure> {
    main_page(&webview)?;
    git.setup(owner, selection, request).await
}

#[tauri::command]
pub fn git_operations_cancel_setup<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    selection: u64,
) -> Result<(), GitFailure> {
    main_page(&webview)?;
    git.cancel_setup(owner, selection);
    Ok(())
}

#[tauri::command]
pub async fn git_operations_snapshot<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
) -> Result<GitSnapshot, GitFailure> {
    main_page(&webview)?;
    git.snapshot(owner, scope).await
}

#[tauri::command]
pub async fn git_operations_commit_requirements<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
) -> Result<GitCommitRequirements, GitFailure> {
    main_page(&webview)?;
    git.commit_requirements(owner, scope).await
}

#[tauri::command]
pub async fn git_operations_plan_contact<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitContactRequest,
) -> Result<std::sync::Arc<GitContact>, GitFailure> {
    main_page(&webview)?;
    git.plan_contact(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_sync_options<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    version: String,
    preferences: GitSyncPreferences,
    attempt: u64,
) -> Result<GitSyncOptions, GitFailure> {
    main_page(&webview)?;
    git.sync_options(owner, scope, version, preferences, attempt)
        .await
}

#[tauri::command]
pub async fn git_operations_start_sync<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    version: String,
    intent_id: String,
    receipt_id: String,
) -> Result<GitSyncResult, GitFailure> {
    main_page(&webview)?;
    git.start_sync(owner, scope, version, intent_id, receipt_id)
        .await
}

#[tauri::command]
pub fn git_operations_cancel_sync<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    intent_id: String,
) -> Result<(), GitFailure> {
    main_page(&webview)?;
    git.cancel_sync(owner, scope, intent_id);
    Ok(())
}

#[tauri::command]
pub async fn git_operations_inspect_contact<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    token: String,
) -> Result<GitInspection, GitFailure> {
    main_page(&webview)?;
    git.inspect_contact(owner, scope, token).await
}

#[tauri::command]
pub fn git_operations_cancel_contact<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    token: String,
) -> Result<(), GitFailure> {
    main_page(&webview)?;
    git.cancel_contact(owner, scope, token);
    Ok(())
}

#[tauri::command]
pub async fn git_operations_acknowledge_push<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    id: String,
) -> Result<(), GitFailure> {
    main_page(&webview)?;
    git.acknowledge_push(owner, scope, id).await
}

#[tauri::command]
pub async fn git_operations_plan_commit<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitCommitPlanRequest,
) -> Result<std::sync::Arc<GitCommitPlan>, GitFailure> {
    main_page(&webview)?;
    git.plan_commit(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_publish_commit<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitStartRequest,
) -> Result<GitCommitResult, GitFailure> {
    main_page(&webview)?;
    git.publish_commit(owner, scope, request).await
}

#[tauri::command]
pub fn git_operations_cancel_commit<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    token: String,
) -> Result<(), GitFailure> {
    main_page(&webview)?;
    git.cancel_commit(owner, scope, token);
    Ok(())
}

#[tauri::command]
pub async fn git_operations_commit<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitLocalCommitRequest,
) -> Result<GitCommitResult, GitFailure> {
    main_page(&webview)?;
    git.commit(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_conflict<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitConflictRequest,
) -> Result<GitConflictFile, GitFailure> {
    main_page(&webview)?;
    git.conflict(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_plan_integration<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitPlanRequest,
) -> Result<std::sync::Arc<GitIntegrationPlan>, GitFailure> {
    main_page(&webview)?;
    git.plan_integration(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_worktrees<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
) -> Result<Vec<GitWorktree>, GitFailure> {
    main_page(&webview)?;
    git.worktrees(owner, scope).await
}

#[tauri::command]
pub async fn git_operations_project_worktrees<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    vacant_selection: Option<u64>,
) -> Result<GitProjectWorktrees, GitFailure> {
    main_page(&webview)?;
    match vacant_selection {
        Some(selection) => git.vacant_project_worktrees(owner, selection).await,
        None => git.project_worktrees(owner, scope).await,
    }
}

#[tauri::command]
pub async fn git_operations_plan_worktree<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitWorktreeRequest,
) -> Result<std::sync::Arc<GitWorktreePlan>, GitFailure> {
    main_page(&webview)?;
    git.plan_worktree(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_submodules<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    version: String,
) -> Result<Vec<GitSubmodule>, GitFailure> {
    main_page(&webview)?;
    git.submodules(owner, scope, version).await
}

#[tauri::command]
pub async fn git_operations_plan_submodule<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitSubmoduleRequest,
) -> Result<GitSubmodulePreview, GitFailure> {
    main_page(&webview)?;
    git.plan_submodule(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_discard_points<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    version: String,
) -> Result<Vec<GitDiscardPoint>, GitFailure> {
    main_page(&webview)?;
    git.discard_points(owner, scope, version).await
}

#[tauri::command]
pub async fn git_operations_plan_discard<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitDiscardRequest,
) -> Result<std::sync::Arc<GitDiscardPlan>, GitFailure> {
    main_page(&webview)?;
    git.plan_discard(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_export_recovery<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitRecoveryExport,
) -> Result<Option<String>, GitFailure> {
    use tauri_plugin_dialog::DialogExt;
    main_page(&webview)?;
    git.review_access(owner.clone(), scope.clone()).await?;
    let (send, receive) = tokio::sync::oneshot::channel();
    webview.dialog().file()
        .set_title("Choose a folder for a new private copy outside Git")
        .pick_folder(move |path| { let _ = send.send(path); });
    let Some(folder) = receive.await.map_err(|_| GitFailure::Unavailable)? else {
        return Ok(None);
    };
    main_page(&webview)?;
    let parent = folder.into_path().map_err(|_| GitFailure::RecoveryDestination)?;
    git.export_recovery(owner, scope, request, parent).await.map(Some)
}

#[tauri::command]
pub async fn git_operations_reset_points<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    version: String,
) -> Result<Vec<GitResetPoint>, GitFailure> {
    main_page(&webview)?;
    git.reset_points(owner, scope, version).await
}

#[tauri::command]
pub async fn git_operations_plan_reset<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitResetRequest,
) -> Result<std::sync::Arc<GitResetPlan>, GitFailure> {
    main_page(&webview)?;
    git.plan_reset(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_stashes<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    version: String,
) -> Result<Vec<GitStashEntry>, GitFailure> {
    main_page(&webview)?;
    git.stashes(owner, scope, version).await
}

#[tauri::command]
pub async fn git_operations_plan_stash<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitStashRequest,
) -> Result<std::sync::Arc<GitStashPlan>, GitFailure> {
    main_page(&webview)?;
    git.plan_stash(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_tag<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    version: String,
    name: String,
) -> Result<GitTag, GitFailure> {
    main_page(&webview)?;
    git.tag(owner, scope, version, name).await
}

#[tauri::command]
pub async fn git_operations_plan_tag<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitTagRequest,
) -> Result<std::sync::Arc<GitTagPlan>, GitFailure> {
    main_page(&webview)?;
    git.plan_tag(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_reflog<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    reference: Option<String>,
) -> Result<GitReflog, GitFailure> {
    main_page(&webview)?;
    git.reflog(owner, scope, reference).await
}

#[tauri::command]
pub async fn git_operations_remotes<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
) -> Result<Vec<GitRemote>, GitFailure> {
    main_page(&webview)?;
    git.remotes(owner, scope).await
}

#[tauri::command]
pub async fn git_operations_plan_remote<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitRemoteRequest,
) -> Result<std::sync::Arc<GitRemotePlan>, GitFailure> {
    main_page(&webview)?;
    git.plan_remote(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_plan_branch<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitBranchRequest,
) -> Result<std::sync::Arc<GitBranchPlan>, GitBranchRefusal> {
    main_page(&webview)?;
    git.plan_branch(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_start_plan<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitStartRequest,
) -> Result<GitConflictOutcome, GitFailure> {
    main_page(&webview)?;
    git.start_plan(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_apply_conflict<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitConflictActionRequest,
) -> Result<GitConflictOutcome, GitFailure> {
    main_page(&webview)?;
    git.apply_conflict(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_save_resolution<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitResolutionRequest,
) -> Result<GitResolutionOutcome, GitFailure> {
    main_page(&webview)?;
    git.save_resolution(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_prepare_index<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitIndexRequest,
) -> Result<GitIndexPlan, GitFailure> {
    main_page(&webview)?;
    git.prepare_index(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_decide_index<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    id: String,
    decision: GitIndexDecision,
) -> Result<GitIndexOutcome, GitFailure> {
    main_page(&webview)?;
    git.decide_index(owner, scope, id, decision).await
}

#[tauri::command]
pub async fn git_operations_graph<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitGraphRequest,
    record: Option<GitGraphRecord>,
) -> Result<GitGraphPage, GitFailure> {
    main_page(&webview)?;
    git.graph_recorded(owner, scope, request, None, record).await
}

#[tauri::command]
pub async fn git_operations_graph_window<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitGraphWindowRequest,
) -> Result<Option<GitGraphWindowPage>, GitFailure> {
    main_page(&webview)?;
    git.graph_window(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_branch_summary<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitGraphRequest,
    target: GitBranchTarget,
) -> Result<GitBranchSummary, GitFailure> {
    main_page(&webview)?;
    git.branch_summary(owner, scope, request, target).await
}

#[tauri::command]
pub async fn git_operations_search<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitGraphRequest,
    query: GitSearch,
    record: Option<GitGraphRecord>,
) -> Result<GitGraphPage, GitFailure> {
    main_page(&webview)?;
    git.graph_recorded(owner, scope, request, Some(query), record).await
}

#[tauri::command]
pub async fn git_operations_tree<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitGraphRequest,
    directory: GitTreeDirectory,
) -> Result<GitTreePage, GitFailure> {
    main_page(&webview)?;
    git.tree(owner, scope, request, directory).await
}

#[tauri::command]
pub async fn git_operations_file<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitFileRequest,
) -> Result<GitFile, GitFailure> {
    main_page(&webview)?;
    git.file(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_file_trace<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitTraceRequest,
) -> Result<GitTracePage, GitFailure> {
    main_page(&webview)?;
    git.file_trace(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_compare_commit<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitCommitRequest,
) -> Result<GitComparison, GitFailure> {
    main_page(&webview)?;
    git.compare_commit(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_changes<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitGraphRequest,
    range: GitCommitRange,
) -> Result<GitCommitPage, GitFailure> {
    main_page(&webview)?;
    git.changes(owner, scope, request, range).await
}

#[tauri::command]
pub async fn git_operations_range<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitGraphRequest,
    choice: GitRangeChoice,
) -> Result<GitCommitPage, GitFailure> {
    main_page(&webview)?;
    git.range(owner, scope, request, choice).await
}

#[tauri::command]
pub async fn git_operations_export_patch<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitRangeExport,
) -> Result<&'static str, GitFailure> {
    use tauri_plugin_dialog::DialogExt;
    main_page(&webview)?;
    // No path from IPC. Do not retain bytes or a checkout lock across the dialog.
    let (send, receive) = tokio::sync::oneshot::channel();
    webview.dialog().file()
        .set_title("Export Git patch to a new file")
        .set_file_name("changes.patch")
        .add_filter("Git patch", &["patch"])
        .save_file(move |path| { let _ = send.send(path); });
    let Some(file) = receive.await.map_err(|_| GitFailure::Unavailable)? else {
        return Ok("cancelled");
    };
    let path = file.into_path().map_err(|_| GitFailure::PatchDestination)?;
    main_page(&webview)?;
    let bytes = git.export_patch(owner, scope, request).await?;
    tokio::task::spawn_blocking(move || keepdeck_git::compare::range::save_patch(&path, &bytes))
        .await.map_err(|_| GitFailure::Unavailable)?
        .map_err(|_| GitFailure::PatchDestination)?;
    Ok("saved")
}

#[tauri::command]
pub fn git_operations_cancel_comparison<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    local: bool,
    attempt: u64,
) -> Result<(), GitFailure> {
    main_page(&webview)?;
    git.cancel_comparison(owner, scope, local, attempt);
    Ok(())
}

#[tauri::command]
pub async fn git_operations_compare_local<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
    request: GitLocalRequest,
) -> Result<std::sync::Arc<GitComparison>, GitFailure> {
    main_page(&webview)?;
    git.compare_local(owner, scope, request).await
}

#[tauri::command]
pub async fn git_operations_wait<R: Runtime>(
    webview: Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    scope: String,
) -> Result<GitNotice, GitFailure> {
    main_page(&webview)?;
    git.wait(owner, scope).await
}

#[cfg(test)]
mod tests {
    use crate::test_app;
    use serde_json::{json, Value};
    use tauri::Manager;

    #[test]
    fn git_operations_open_only_the_directory_published_by_the_lifecycle() {
        test_app::meet(
            |home| crate::tests::mock_app(home, test_app::screens),
            |app, window| {
                let call = |name: &str, body: Value| -> Result<Value, Value> {
                    let request = tauri::webview::InvokeRequest {
                        cmd: name.into(),
                        callback: tauri::ipc::CallbackFn(0),
                        error: tauri::ipc::CallbackFn(1),
                        url: "tauri://localhost".parse().unwrap(),
                        body: tauri::ipc::InvokeBody::Json(body),
                        headers: Default::default(),
                        invoke_key: tauri::test::INVOKE_KEY.to_string(),
                    };
                    tauri::test::get_ipc_response(window, request)
                        .map(|body| body.deserialize().unwrap())
                };
                let tmp = tempfile::tempdir().unwrap();
                let repo = tmp.path();
                let git = || {
                    let mut cmd = std::process::Command::new("git");
                    cmd.env_clear()
                        .env("PATH", std::env::var_os("PATH").unwrap())
                        .env("GIT_CONFIG_NOSYSTEM", "1")
                        .env("GIT_TEMPLATE_DIR", "")
                        .env("HOME", repo)
                        .current_dir(repo);
                    cmd
                };
                assert!(git()
                    .args(["init", "-q", "-b", "main"])
                    .status()
                    .unwrap()
                    .success());
                let activated = call("deck_connect", json!({})).unwrap();
                call(
                    "lifecycle_boot_handshake",
                    json!({
                        "page": activated["page"],
                        "load": "loaded",
                        "deck": {"workspaces": [{
                            "id": "ws-git", "name": "Git", "folders": [{"id": "root", "path": repo}],
                            "archived": false, "teams": [], "panes": []
                        }]},
                        "starts": {
                            "seq": 1, "deckRev": 4, "catalogReady": true, "contextReady": true,
                            "panes": {}, "workspaces": {"ws-git": {
                                "instance": "first", "assignedAt": 4, "teams": {},
                                "folders": {"root": {"cwd": repo, "assignedAt": 4}}
                            }}
                        }
                    }),
                )
                .unwrap();
                let owner = call("git_operations_bind", json!({})).unwrap();
                let target =
                    json!({"workspace":"ws-git", "instance":"first", "assignedAt":4, "team":null, "folderId":"root"});
                let opened = call(
                    "git_operations_discover",
                    json!({
                        "owner": owner, "selection": 1, "target": target
                    }),
                )
                .unwrap();
                assert_eq!(opened["head"], json!({"kind":"unborn","branch":"main"}));
                let check = json!({"owner":owner, "scope":opened["scope"]});
                let requirements = || call("git_operations_commit_requirements", check.clone());
                assert_eq!(requirements(), Ok(json!({"hooks":false, "signing":false})));
                super::page_gone(app, "secondary");
                use std::os::unix::ffi::OsStrExt;
                // APFS rejects a raw file name. An unborn HEAD stores its name in a file.
                let raw = std::ffi::OsStr::from_bytes(b"refs/heads/topic-\xff");
                assert!(git()
                    .args(["symbolic-ref", "HEAD"])
                    .arg(raw)
                    .status()
                    .unwrap()
                    .success());
                std::fs::write(repo.join("test.txt"), b"first").unwrap();
                let changed = tauri::async_runtime::block_on(async {
                    let service = app.state::<super::GitOperations>();
                    tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        service.wait(
                            owner.as_str().unwrap().into(),
                            opened["scope"].as_str().unwrap().into(),
                        ),
                    )
                    .await
                    .expect("the external edit must wake a subscriber")
                });
                assert_eq!(changed, Ok(super::GitNotice::Changed));
                let snapshot = call("git_operations_snapshot", check.clone()).unwrap();
                assert_eq!(snapshot["scope"], opened["scope"]);
                assert_eq!(
                    snapshot["head"],
                    json!({"kind":"unborn","branch":{"bytes":b"topic-\xff"}})
                );
                assert_eq!(snapshot["changes"][0]["path"], "test.txt");
                assert_eq!(snapshot["repository"]["operation"], json!({"kind":"none"}));
                assert!(snapshot["version"].is_string());

                let mut local = json!({
                    "owner":owner, "scope":opened["scope"],
                    "request":{"version":snapshot["version"],"attempt":1,"index":0,"view":{"kind":"working"}}
                });
                let diff = call("git_operations_compare_local", local.clone()).unwrap();
                assert_eq!(diff["before"], Value::Null);
                assert_eq!(
                    diff["after"]["content"],
                    json!({"kind":"text","text":"first"})
                );
                call("git_operations_cancel_comparison", json!({
                    "owner":owner, "scope":opened["scope"], "local":true, "attempt":2
                })).unwrap();
                local["request"]["attempt"] = json!(2);
                assert_eq!(
                    call("git_operations_compare_local", local.clone()),
                    Err(json!("stale"))
                );

                let graph = |state: &Value, attempt: u64| {
                    call(
                        "git_operations_graph",
                        json!({
                            "owner": owner, "scope": opened["scope"],
                            "request": {
                                "version": state["repository"]["graphVersion"],
                                "attempt": attempt, "next": null
                            }
                        }),
                    )
                };
                assert!(git()
                    .args(["symbolic-ref", "HEAD", "refs/heads/main"])
                    .status()
                    .unwrap()
                    .success());
                // APFS cannot create a lock for the non-UTF-8 branch above.
                let current = call("git_operations_snapshot", check.clone()).unwrap();
                // Exercise both commands through the real lifecycle and repo locks.
                let plan = call("git_operations_prepare_index", json!({
                    "owner":owner, "scope": opened["scope"],
                    "request":{"version":current["version"], "attempt":1, "selection":{"kind":"files","indices":[0]}, "action":"stage"}
                })).unwrap();
                assert_eq!(plan["changes"][0]["path"], "test.txt");
                let apply = json!({"owner":owner, "scope": opened["scope"], "id":plan["id"], "decision":"apply"});
                assert_eq!(
                    call("git_operations_decide_index", apply.clone()),
                    Ok(json!("applied"))
                );
                assert_eq!(
                    git().args(["show", ":test.txt"]).output().unwrap().stdout,
                    b"first"
                );
                assert_eq!(
                    call("git_operations_decide_index", apply),
                    Ok(json!("applied"))
                );

                for (key, value) in [
                    ("user.name", "Alice"),
                    ("user.email", "alice@example.invalid"),
                ] {
                    assert!(git()
                        .args(["config", key, value])
                        .status()
                        .unwrap()
                        .success());
                }
                let staged = call("git_operations_snapshot", check.clone()).unwrap();
                let id = "39241060-f596-48d3-832b-778853130dd8";
                let commit = json!({
                    "owner":owner, "scope":opened["scope"],
                    "request":{"id":id, "version":staged["version"], "attempt":1, "message":"First commit"}
                });
                let written = call("git_operations_commit", commit.clone()).unwrap();
                assert_eq!(written["kind"], "committed");
                assert_eq!(call("git_operations_commit", commit), Err(json!("stale")));
                let fresh = call("git_operations_snapshot", check.clone()).unwrap();
                assert_eq!(written["oid"], fresh["head"]["oid"]);
                assert_eq!(
                    call("git_operations_stashes", json!({
                        "owner":owner, "scope":opened["scope"], "version":fresh["version"]
                    })),
                    Ok(json!([]))
                );
                assert_eq!(
                    call("git_operations_submodules", json!({
                        "owner":owner, "scope":opened["scope"], "version":fresh["version"]
                    })),
                    Ok(json!([]))
                );
                // The old row no longer exists after commit.
                assert_eq!(
                    call("git_operations_plan_stash", json!({
                        "owner":owner, "scope":opened["scope"],
                        "request":{"version":fresh["version"], "attempt":1,
                            "action":{"kind":"save","indices":[0],"message":"stale row"}}
                    })),
                    Err(json!("stale"))
                );
                local["request"]["attempt"] = json!(3);
                assert_eq!(
                    call("git_operations_compare_local", local),
                    Err(json!("stale"))
                );
                assert_eq!(graph(&snapshot, 1), Err(json!("stale")));
                let page = graph(&fresh, 2).unwrap();
                assert_eq!(page["scope"], opened["scope"]);
                assert_eq!(page["version"], fresh["repository"]["graphVersion"]);
                assert_eq!(page.get("next"), Some(&Value::Null));
                let row = &page["rows"][0];
                assert_eq!(row["oid"], fresh["head"]["oid"]);
                assert_eq!(row["parents"], json!([]));
                assert_eq!(row["subject"], "First commit");
                assert_eq!(row["author"], "Alice");
                assert_eq!(row["authorTruncated"], false);
                assert_eq!(row["subjectTruncated"], false);
                assert!(row["timestamp"].is_i64());
                let mut search = json!({
                    "owner":owner, "scope":opened["scope"],
                    "request":{"version":page["version"],"attempt":1,"next":null},
                    "query":{"kind":"author","text":"alice"}
                });
                assert_eq!(call("git_operations_search", search.clone()).unwrap(), page);
                let branch_target =
                    json!({"head":row["oid"],"base":{"kind":"commit","oid":row["oid"]}});
                assert_eq!(
                    call(
                        "git_operations_branch_summary",
                        json!({
                            "owner":owner, "scope":opened["scope"],
                            "request":{"version":page["version"],"attempt":1}, "target":branch_target
                        })
                    ),
                    Ok(json!({
                        "scope":opened["scope"], "version":page["version"], "target":branch_target,
                        "headOnly":0, "baseOnly":0, "shallow":false,
                        "mergeBase":{"kind":"unique","oid":row["oid"]}
                    }))
                );
                search["query"] = json!({"kind":"clear"});
                search["request"]["attempt"] = json!(2);
                assert_eq!(
                    call("git_operations_search", search).unwrap()["rows"],
                    json!([])
                );
                let directory = json!({
                    "owner":owner, "scope":opened["scope"],
                    "request":{"version":page["version"],"attempt":1,"next":null},
                    "directory":{"commit":row["oid"],"path":""}
                });
                let tree = call("git_operations_tree", directory.clone()).unwrap();
                assert_eq!(tree["commit"], row["oid"]);
                assert_eq!(tree["entries"][0]["kind"], "blob");
                assert_eq!(tree["entries"][0]["path"], "test.txt");
                assert_eq!(tree["entries"][0]["size"], 5);
                assert_eq!(tree.get("next"), Some(&Value::Null));
                let changes = call(
                    "git_operations_changes",
                    json!({
                        "owner":owner, "scope":opened["scope"],"request":directory["request"],
                        "range":{"commit":row["oid"],"parent":null}
                    }),
                )
                .unwrap();
                let added = &changes["changes"][0];
                assert_eq!(added["kind"], "added");
                let diff = call("git_operations_compare_commit",json!({
                    "owner":owner, "scope":opened["scope"],
                    "request":{"version":page["version"],"attempt":1,"selection":changes["selection"],"index":added["index"]}
                })).unwrap();
                assert_eq!(diff["before"], Value::Null);
                assert_eq!(
                    diff["after"]["content"],
                    json!({"kind":"text","text":"first"})
                );
                let file = call("git_operations_file",json!({
                    "owner":owner, "scope":opened["scope"],
                    "request":{"version":page["version"],"attempt":2,"commit":row["oid"],"path":tree["entries"][0]["path"]}
                })).unwrap();
                assert_eq!(file["file"], diff["after"]);
                let blame = call("git_operations_file_trace",json!({
                    "owner":owner, "scope":opened["scope"],
                    "request":{"version":page["version"],"attempt":3,"commit":row["oid"],
                        "path":tree["entries"][0]["path"],"mode":"blame","offset":0}
                })).unwrap();
                assert_eq!(blame["lines"], json!([0]));
                assert_eq!(blame["rows"][0], *row);

                let parent = tempfile::tempdir().unwrap();
                let parent = parent.path().canonicalize().unwrap();
                let child = parent.join("linked");
                let moved = parent.join("moved");
                let worktrees = || call("git_operations_worktrees", check.clone()).unwrap();
                assert_eq!(worktrees().as_array().unwrap().len(), 1);
                let manage = |attempt: u64, action: Value| {
                    let snapshot = call("git_operations_snapshot", check.clone()).unwrap();
                    let preview = call("git_operations_plan_worktree", json!({
                        "owner":owner, "scope":opened["scope"],
                        "request":{"action":action,"attempt":attempt,"version":snapshot["version"]}
                    })).unwrap();
                    assert_eq!(preview["kind"], "worktree");
                    let start = json!({
                        "owner":owner, "scope":opened["scope"],
                        "request":{"id":uuid::Uuid::new_v4().to_string(), "token":preview["token"]}
                    });
                    assert_eq!(call("git_operations_start_plan", start.clone()), Ok(json!("completed")));
                    assert_eq!(call("git_operations_start_plan", start), Err(json!("stale")));
                };
                manage(2, json!({"kind":"create", "path":child, "branch":"linked", "newBranch":true, "commit":written["oid"]}));
                assert_eq!(std::fs::read(child.join("test.txt")).unwrap(), b"first");
                let linked = || worktrees()[1].clone();
                assert_eq!(linked()["branch"], "linked");
                manage(3, json!({"kind":"lock", "id":linked()["id"]}));
                assert_eq!(linked()["locked"], true);
                manage(4, json!({"kind":"unlock", "id":linked()["id"]}));
                assert_eq!(linked()["locked"], false);
                manage(5, json!({"kind":"move", "id":linked()["id"], "path":moved}));
                assert_eq!(linked()["path"], json!(moved));
                assert!(!child.exists());
                assert_eq!(std::fs::read(moved.join("test.txt")).unwrap(), b"first");
                manage(6, json!({"kind":"remove", "id":linked()["id"]}));
                assert!(!moved.exists());
                assert_eq!(worktrees().as_array().unwrap().len(), 1);
                let branch = git().args(["rev-parse", "--verify", "refs/heads/linked"]).output().unwrap();
                assert!(branch.status.success());
                assert_eq!(String::from_utf8(branch.stdout).unwrap().trim(), written["oid"].as_str().unwrap());
                let current = call("git_operations_snapshot", check.clone()).unwrap();
                assert_eq!(
                    call("git_operations_reset_points", json!({
                        "owner":owner, "scope":opened["scope"], "version":current["version"]
                    })),
                    Ok(json!([]))
                );
                let reset = call("git_operations_plan_reset", json!({
                    "owner":owner, "scope":opened["scope"],
                    "request":{"version":current["version"], "attempt":7,
                        "action":{"kind":"reset","mode":"soft","oid":written["oid"]}}
                })).unwrap();
                assert_eq!(reset["kind"], "reset");
                assert_eq!(reset["changes"], false);
                assert!(reset.get("evidence").is_none());
                assert!(git()
                    .args(["config", "commit.gpgSign", "true"])
                    .status()
                    .unwrap()
                    .success());
                assert_eq!(requirements(), Ok(json!({"hooks":false, "signing":true})));
                call("git_operations_revoke", json!({"owner":owner})).unwrap();
                assert_eq!(requirements(), Err(json!("revoked")));
                assert_eq!(graph(&fresh, 3), Err(json!("revoked")));
                assert_eq!(
                    call("git_operations_tree", directory),
                    Err(json!("revoked"))
                );
                assert_eq!(
                    call("git_operations_wait", check.clone()),
                    Err(json!("revoked"))
                );
                assert_eq!(
                    call("git_operations_snapshot", check),
                    Err(json!("revoked"))
                );
                let owner = call("git_operations_bind", json!({})).unwrap();
                let reopened = call(
                    "git_operations_discover",
                    json!({"owner":owner, "target":target, "selection":1}),
                )
                .unwrap();
                let receipt = &reopened["recovery"];
                assert_eq!(receipt["kind"], "commit");
                assert_eq!(receipt["status"], "applied");
                assert_eq!(receipt["index"], "unknown");
                assert_eq!(receipt["id"], id);
                assert_eq!(receipt["oid"], written["oid"]);
                assert!(receipt["at"].is_number());

                let path = repo.join("test.txt");
                assert!(git()
                    .args(["config", "commit.gpgSign", "false"])
                    .status()
                    .unwrap()
                    .success());
                assert!(git().args(["branch", "topic"]).status().unwrap().success());
                for (branch, text) in [("topic", "theirs\n"), ("main", "ours\n")] {
                    assert!(git()
                        .args(["checkout", "-q", branch])
                        .status()
                        .unwrap()
                        .success());
                    std::fs::write(&path, text).unwrap();
                    assert!(git()
                        .args(["commit", "-qam", branch])
                        .status()
                        .unwrap()
                        .success());
                }
                assert_eq!(
                    git()
                        .args(["merge", "topic"])
                        .output()
                        .unwrap()
                        .status
                        .code(),
                    Some(1)
                );
                let index = || std::fs::read(repo.join(".git/index")).unwrap();
                let before = index();
                let scope = &reopened["scope"];
                let snapshot = call(
                    "git_operations_snapshot",
                    json!({"owner":owner, "scope":scope}),
                )
                .unwrap();
                let file = call(
                    "git_operations_conflict",
                    json!({
                        "owner":owner, "scope":scope,
                        "request":{"version":snapshot["version"], "index":0, "attempt":1}
                    }),
                )
                .unwrap();
                assert_eq!(
                    file["blocks"],
                    json!([{
                        "kind":"conflict", "base":"first", "ours":"ours\n", "theirs":"theirs\n"
                    }])
                );
                let save = json!({
                    "owner":owner, "scope":scope,
                    "request":{"version":file["version"], "index":0, "token":file["token"], "text":"merged"}
                });
                assert_eq!(
                    call("git_operations_save_resolution", save.clone()),
                    Ok(json!("saved"))
                );
                assert_eq!(
                    call("git_operations_save_resolution", save),
                    Err(json!("stale"))
                );
                assert_eq!(std::fs::read_to_string(path).unwrap(), "merged");
                assert_eq!(index(), before);
                super::page_gone(app, window.label());
                assert_eq!(
                    call(
                        "git_operations_discover",
                        json!({"owner":owner, "target":target, "selection":2})
                    ),
                    Err(json!("revoked"))
                );
            },
        );
    }
}

#[tokio::test]
async fn setup_uses_the_lifecycle_root_before_any_git_layout_exists() {
    use crate::lifecycle::{testing::{attached, claimed, deck, FakeDoors}, Lifecycle};
    use keepdeck_git_operations::domain::wire::{GitHead, GitSetup};
    use keepdeck_lifecycle::domain::{
        command::Revision, dir::Dir,
        machine::{start::{StartFacts, StartWorkspace}, Event, Load},
        model::Answer,
    };
    use keepdeck_fsm_runtime::request::Response;
    use std::sync::Arc;

    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("chosen");
    std::fs::create_dir(&dir).unwrap();
    let lifecycle = Lifecycle::start(Arc::new(FakeDoors), claimed(home.path()));
    let machine = lifecycle.requester();
    let mut deck = deck();
    let row = &mut deck.workspaces[0];
    row.folders[0].path = Dir::new(dir.to_str().unwrap());
    row.teams.clear();
    row.panes.clear();
    let target = GitTarget {
        workspace: row.id.clone(), instance: "test".into(), assigned_at: 0, team: None, folder_id: Some("root".into()), linked: None,
    };
    let starts = StartFacts {
        seq: 1, deck_rev: Revision(0), active: None, catalog_ready: true, context_ready: true,
        workspaces: [(row.id.clone(), StartWorkspace {
            archived: None, instance: target.instance.clone(), assigned_at: Revision(0),
            folders: attached(row.folders[0].path.as_str(), 0), teams: Default::default(),
        })].into(),
        panes: Default::default(),
    };
    let boot = machine.request(|ask| Event::Handshake {
        ask, deck, load: Load::Loaded, starts: Some(starts),
    }).await;
    assert!(matches!(boot, Response::Replied(Answer::Booted { .. })));
    let service = start(machine, Default::default(), home.path().join("journal"));
    let owner = service.bind().unwrap();
    assert_eq!(service.discover(owner.clone(), target.clone(), 1).await, Err(GitFailure::NotCheckout));
    std::fs::write(dir.join("notes"), b"keep").unwrap();
    let clone = GitSetup::Clone { url: "https://example.invalid/repo".into() };
    assert_eq!(service.setup(owner.clone(), 1, clone).await, Err(GitFailure::WorktreeDestination));
    assert_eq!(service.discover(owner.clone(), target.clone(), 2).await, Err(GitFailure::NotCheckout));
    assert_eq!(service.setup(owner.clone(), 2, GitSetup::Init).await, Ok(GitConflictOutcome::Completed));
    let opened = service.discover(owner.clone(), target, 3).await.unwrap();
    assert!(matches!(opened.head, GitHead::Unborn { .. }));
    assert_eq!(std::fs::read(dir.join("notes")).unwrap(), b"keep");
    service.revoke(owner);
}

#[cfg(test)]
type Gate = (tokio::sync::oneshot::Receiver<()>, std::sync::mpsc::Sender<()>);

/// Hold the first call, once, until the test lets it go.
#[cfg(test)]
fn pause_once() -> (impl Fn() -> bool + Send + Sync, Gate) {
    let (arrive, reached) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let gate = std::sync::Mutex::new(Some((arrive, wait)));
    (move || {
        let first = gate.lock().unwrap().take();
        if let Some((arrive, wait)) = first {
            arrive.send(()).unwrap();
            wait.recv().unwrap();
            return true;
        }
        false
    }, (reached, release))
}

#[cfg(test)]
async fn reached<T: std::fmt::Debug>(
    gate: tokio::sync::oneshot::Receiver<()>,
    operation: &mut tokio::task::JoinHandle<T>,
) {
    tokio::select! {
        arrival = gate => arrival.unwrap(),
        result = operation => panic!("operation ended before reaching the gate: {result:?}"),
    }
}

#[cfg(test)]
fn run_git(home: &std::path::Path, dir: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let output = std::process::Command::new("git").current_dir(dir)
        .env_clear().env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", home).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_TEMPLATE_DIR", "")
        .args(["-c", "user.name=test", "-c", "user.email=test@invalid"])
        .args(args).output().unwrap();
    assert!(output.status.success(), "{args:?} {:?}", output.stderr);
    output.stdout
}

/// A project on an older folder `root`, saved without an identity, and a
/// verified folder `second`. The target names `root`.
#[cfg(test)]
async fn project(
    home: &std::path::Path, a: &std::path::Path, b: &std::path::Path,
) -> (crate::lifecycle::Lifecycle, GitTarget) {
    use crate::lifecycle::{testing::{claimed, deck, folder, FakeDoors}, Lifecycle};
    use crate::worktree::project::folder_stamp;
    use keepdeck_fsm_runtime::request::Response;
    use keepdeck_lifecycle::domain::{
        command::Revision, dir::Dir,
        machine::{start::{StartFacts, StartFolder, StartWorkspace}, Event, Load},
        model::Answer, world::{GitIdentity, ProjectFolder},
    };

    let lifecycle = Lifecycle::start(std::sync::Arc::new(FakeDoors), claimed(home));
    let mut deck = deck();
    let row = &mut deck.workspaces[0];
    let dir = |path: &std::path::Path| Dir::new(path.to_str().unwrap());
    row.teams.clear();
    row.panes.clear();
    let common = b.join(".git");
    row.folders = vec![
        ProjectFolder { common: Some(dir(&a.join(".git"))), ..folder("root", a.to_str().unwrap()) },
        ProjectFolder {
            id: "second".into(), path: dir(b), identity: folder_stamp(b),
            session_origins: None,
            common: Some(dir(&common)), git_identity: Some(GitIdentity {
                root: dir(b), common: dir(&common), identity: folder_stamp(&common),
            }),
        },
    ];
    let first = GitTarget {
        workspace: row.id.clone(), instance: "test".into(), assigned_at: 0, team: None, folder_id: Some("root".into()), linked: None,
    };
    let starts = StartFacts {
        seq: 1, deck_rev: Revision(0), active: None, catalog_ready: true, context_ready: true,
        workspaces: [(row.id.clone(), StartWorkspace {
            archived: None, instance: first.instance.clone(), assigned_at: Revision(0),
            folders: [("root", a), ("second", b)].map(|(id, path)| {
                (id.to_owned(), StartFolder { cwd: path.to_str().unwrap().into(), assigned_at: Revision(0) })
            }).into(),
            teams: Default::default(),
        })].into(),
        panes: Default::default(),
    };
    let boot = lifecycle.requester().request(|ask| Event::Handshake {
        ask, deck, load: Load::Loaded, starts: Some(starts),
    }).await;
    assert!(matches!(boot, Response::Replied(Answer::Booted { .. })));
    (lifecycle, first)
}

#[tokio::test]
async fn returning_to_the_same_checkout_retires_only_writes_still_waiting_for_admission() {
    use crate::worktree::{project::folder_stamp, RepoLocks};
    use keepdeck_git_operations::domain::wire::{
        GitIndexAction, GitIndexOutcome, GitIndexSelection, GitTeam,
    };
    use std::fs;

    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let (a, b) = (root.join("a"), root.join("b"));
    for (path, text) in [(&a, "left"), (&b, "right")] {
        fs::create_dir(path).unwrap();
        run_git(&root, path, &["init", "-q", "-b", "main"]);
        fs::write(path.join("file"), text).unwrap();
    }
    let (lifecycle, first) = project(home.path(), &a, &b).await;
    let machine = lifecycle.requester();
    let second = GitTarget { folder_id: Some("second".into()), ..first.clone() };
    let states = machine.machine().state();
    let locks = RepoLocks::default();
    let (reading, (opened, finish_read)) = pause_once();
    let (before, (waiting, admit)) = pause_once();
    let (after, (published, finish_write)) = pause_once();
    let service = GitOperations::start(
        folder_stamp,
        |_, _, _| unreachable!(),
        root.join("journal"),
        move |target, generation, write, publish| {
            locks.with_write(&machine, target, generation, write, || {
                let delayed = before();
                publish()?;
                if !delayed { after(); }
                Ok(())
            })
        },
        move || latest(&states),
        move |_, _| { reading(); None },
    );
    let owner = service.bind().unwrap();
    let discover = |target, n| service.discover(owner.clone(), target, n);
    let mut read = {
        let (ops, owner, first) = (service.clone(), owner.clone(), first.clone());
        tokio::spawn(async move { ops.discover(owner, first, 1).await })
    };
    reached(opened, &mut read).await;
    service.discover_at(owner.clone(), second.clone(), 2, Some(b.to_str().unwrap().into()))
        .await.unwrap();
    let old = discover(first.clone(), 3).await.unwrap().scope;
    finish_read.send(()).unwrap();
    assert_eq!(read.await.unwrap(), Err(GitFailure::Revoked));

    let plan = |key: String| {
        let (ops, owner) = (service.clone(), owner.clone());
        async move {
            let version = ops.snapshot(owner.clone(), key.clone()).await.unwrap().version;
            ops.prepare_index(owner, key, GitIndexRequest {
                version, attempt: 1, action: GitIndexAction::Stage,
                selection: GitIndexSelection::Files { indices: vec![0] },
            }).await.unwrap().id
        }
    };
    let apply = |key, id| {
        let (ops, owner) = (service.clone(), owner.clone());
        tokio::spawn(async move { ops.decide_index(owner, key, id, GitIndexDecision::Apply).await })
    };
    let mut delayed = apply(old.clone(), plan(old).await);
    reached(waiting, &mut delayed).await;
    discover(second.clone(), 4).await.unwrap();
    let new = discover(first.clone(), 5).await.unwrap().scope;
    let current = plan(new.clone()).await;
    admit.send(()).unwrap();
    assert_eq!(delayed.await.unwrap(), Err(GitFailure::Revoked));
    for path in [&a, &b] {
        assert!(!path.join(".git/index").exists());
    }
    let mut writing = apply(new, current);
    reached(published, &mut writing).await;
    let other = discover(second.clone(), 6).await.unwrap().scope;
    let pending = plan(other.clone()).await;
    finish_write.send(()).unwrap();
    assert_eq!(writing.await.unwrap(), Ok(GitIndexOutcome::Applied));
    assert_eq!(run_git(&root, &a, &["show", ":file"]), b"left");
    assert!(!b.join(".git/index").exists());
    assert_eq!(apply(other, pending).await.unwrap(), Ok(GitIndexOutcome::Applied));
    assert_eq!(run_git(&root, &b, &["show", ":file"]), b"right");

    // A row read before Relink cannot open the folder ID at its current path.
    assert_eq!(
        service.discover_at(owner.clone(), second.clone(), 7, Some(a.to_str().unwrap().into())).await,
        Err(GitFailure::Changed),
    );
    // Reinitializing the same path and branch cannot confer the old grant.
    fs::rename(b.join(".git"), root.join("previous")).unwrap();
    run_git(&root, &b, &["init", "-q", "-b", "main"]);
    assert_eq!(discover(second.clone(), 8).await, Err(GitFailure::Changed));
    let mixed = GitTarget { team: Some(GitTeam { id: keepdeck_lifecycle_api::TeamId("other".into()), assigned_at: 0 }), ..second };
    assert_eq!(discover(mixed, 9).await, Err(GitFailure::Revoked));
    let unnamed = GitTarget { folder_id: None, ..first.clone() };
    assert_eq!(discover(unnamed, 10).await, Err(GitFailure::Revoked));
    discover(first, 11).await.unwrap();
    assert_eq!(fs::read(a.join("file")).unwrap(), b"left");
    assert_eq!(fs::read(b.join("file")).unwrap(), b"right");
    assert_eq!(run_git(&root, &a, &["show", ":file"]), b"left");
    assert!(!b.join(".git/index").exists());
}

#[tokio::test]
async fn a_linked_checkout_is_read_and_written_only_while_its_picked_registration_stands() {
    use crate::worktree::{project::folder_stamp, RepoLocks};
    use keepdeck_fsm_runtime::request::Response;
    use keepdeck_git_operations::domain::wire::{
        GitHead, GitIndexAction, GitIndexOutcome, GitIndexSelection, GitLinked, GitLocalView,
    };
    use keepdeck_lifecycle::domain::{dir::Dir, machine::Event, model::{Answer, Intent, Refusal}};
    use std::{fs, path::Path};

    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let git = |dir: &Path, args: &[&str]| run_git(&root, dir, args);
    let [core, k0, uart, spare, copy] = ["core", "k0", "uart", "spare", "copy"].map(|name| root.join(name));
    for (repo, tree) in [(&core, &spare), (&k0, &uart)] {
        fs::create_dir(repo).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("file"), "base").unwrap();
        git(repo, &["add", "file"]);
        git(repo, &["commit", "-qm", "base"]);
        git(repo, &["worktree", "add", "-qb", "side", tree.to_str().unwrap()]);
    }
    for (dir, text) in [(&core, "core"), (&k0, "k0"), (&uart, "uart")] {
        fs::write(dir.join("file"), text).unwrap();
    }
    let staged = || [&core, &k0, &uart].map(|dir| String::from_utf8(git(dir, &["show", ":file"])).unwrap());

    let (lifecycle, first) = project(home.path(), &core, &k0).await;
    let machine = lifecycle.requester();
    let states = machine.machine().state();
    let (after, (published, finish)) = pause_once();
    let (locks, writer) = (RepoLocks::default(), machine.clone());
    let service = GitOperations::start(
        folder_stamp,
        |_, _, _| unreachable!(),
        root.join("journal"),
        move |target, generation, write, publish| {
            locks.with_write(&writer, target, generation, write, || {
                publish()?;
                after();
                Ok(())
            })
        },
        move || latest(&states),
        |_, _| None,
    );
    let owner = service.bind().unwrap();
    let count = std::cell::Cell::new(0);
    let discover = |target: &GitTarget| {
        count.set(count.get() + 1);
        service.discover(owner.clone(), target.clone(), count.get())
    };
    // What the page holds: a row it was shown, never a path of its own.
    let pick = || async {
        let scope = discover(&first).await.unwrap().scope;
        let list = service.project_worktrees(owner.clone(), scope).await.unwrap();
        let repository = list.repositories.into_iter().find(|row| !row.current).unwrap();
        let row = |path: &Path| repository.worktrees.iter().find(|row| row.path == path.to_str().unwrap()).unwrap();
        assert_eq!(row(&k0).registration, None);
        let registration = row(&uart).registration.clone().unwrap();
        let linked = Some(GitLinked { path: row(&uart).path.clone(), registration });
        GitTarget { folder_id: repository.folder_id.clone(), linked, ..first.clone() }
    };
    let plan = |key: String, attempt| {
        let (ops, owner) = (service.clone(), owner.clone());
        async move {
            let version = ops.snapshot(owner.clone(), key.clone()).await.unwrap().version;
            let plan = ops.prepare_index(owner, key, GitIndexRequest {
                version: version.clone(), attempt, action: GitIndexAction::Stage,
                selection: GitIndexSelection::Files { indices: vec![0] },
            }).await.unwrap();
            (version, plan.id)
        }
    };
    let apply = |key, id| {
        let (ops, owner) = (service.clone(), owner.clone());
        tokio::spawn(async move { ops.decide_index(owner, key, id, GitIndexDecision::Apply).await })
    };
    let remove = || machine.request(|ask| Event::Intent { ask, intent: Intent::RemoveUnheld {
        workspace: first.workspace.clone(), path: Dir::new(uart.to_str().unwrap()), folder_id: "second".into(),
        selection: Some("shown".into()), tag: None, discard: false,
    } });

    let picked = pick().await;
    let scope = discover(&picked).await.unwrap();
    assert!(scope.linked && matches!(scope.head, GitHead::Branch { .. }));
    // The registration is the same one, whatever it has checked out.
    git(&uart, &["switch", "-q", "--detach"]);
    service.snapshot(owner.clone(), scope.scope).await.unwrap();
    let scope = discover(&picked).await.unwrap();
    assert!(matches!(scope.head, GitHead::Detached { .. }));
    let (_, id) = plan(scope.scope.clone(), 1).await;
    assert_eq!(staged(), ["base", "base", "base"]);
    let mut writing = apply(scope.scope.clone(), id);
    reached(published, &mut writing).await;
    let refused = remove().await;
    assert!(matches!(refused, Response::Replied(Answer::Refused { refusal: Refusal::Busy })), "{refused:?}");
    finish.send(()).unwrap();
    assert_eq!(writing.await.unwrap(), Ok(GitIndexOutcome::Applied));
    assert_eq!(staged(), ["base", "base", "uart"]);

    // A repaired copy takes the registration, and the old path still routes.
    fs::write(uart.join("file"), "late").unwrap();
    let (version, id) = plan(scope.scope.clone(), 2).await;
    assert!(std::process::Command::new("cp").arg("-R").args([&uart, &copy]).status().unwrap().success());
    git(&copy, &["worktree", "repair"]);
    assert_eq!(apply(scope.scope.clone(), id).await.unwrap(), Err(GitFailure::Changed));
    assert_eq!(staged(), ["base", "base", "uart"]);
    assert_eq!(service.review_access(owner.clone(), scope.scope.clone()).await.err(), Some(GitFailure::Changed));
    // The old files are still readable, and no snapshot has noticed yet.
    let request = GitLocalRequest { version, attempt: 1, index: 0, view: GitLocalView::Working };
    let late = service.compare_local(owner.clone(), scope.scope.clone(), request).await;
    assert_eq!(late.err(), Some(GitFailure::Changed));
    assert_eq!(service.snapshot(owner.clone(), scope.scope).await.err(), Some(GitFailure::Revoked));
    assert_eq!(discover(&picked).await, Err(GitFailure::Changed));

    // Another registration at the same path needs another pick.
    git(&k0, &["worktree", "remove", "--force", copy.to_str().unwrap()]);
    fs::remove_dir_all(&uart).unwrap();
    git(&k0, &["worktree", "add", "-q", uart.to_str().unwrap(), "side"]);
    fs::write(uart.join("file"), "fresh").unwrap();
    assert_eq!(discover(&picked).await, Err(GitFailure::Changed));
    let fresh = pick().await;
    let scope = discover(&fresh).await.unwrap().scope;
    let (_, id) = plan(scope.clone(), 1).await;
    assert_eq!(apply(scope, id).await.unwrap(), Ok(GitIndexOutcome::Applied));
    assert_eq!(staged(), ["base", "base", "fresh"]);

    // A folder vouches for its own checkouts and for no others.
    let scope = discover(&first).await.unwrap().scope;
    let rows = service.worktrees(owner.clone(), scope).await.unwrap();
    let row = rows.into_iter().find(|row| row.path == spare.to_str().unwrap()).unwrap();
    let own = GitLinked { path: row.path, registration: row.registration.unwrap() };
    assert!(discover(&GitTarget { linked: Some(own), ..first.clone() }).await.unwrap().linked);
    assert_eq!(discover(&GitTarget { folder_id: first.folder_id.clone(), ..fresh }).await, Err(GitFailure::Changed));
    assert!(matches!(remove().await, Response::Replied(Answer::Accepted { .. })));
}

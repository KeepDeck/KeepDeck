//! Bridge the approved Git plan to lifecycle's durable ticket and back.
//! Only the lifecycle effect takes the common lock and dispatches Git.
use super::{
    Answer, DirectoryId, Event, GitFailure, GitTarget, Refusal, RepoLocks, Requester, Response,
};
use keepdeck_git::{
    checkout::Checkout,
    operation::worktree::{self as git, Action, Error, Plan, ResultState},
};
use keepdeck_git_operations::infrastructure::worktree_failure;
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle_api::worktree::{
    Action as Intent, Failure, Outcome, Request, Status, StepResult, Ticket,
};
use std::path::Path;
use std::sync::TryLockError;

fn path(value: &Path) -> Result<String, Failure> {
    let name = value.to_str().ok_or(Failure::Unsupported)?;
    if !value.is_absolute() || Dir::new(name).as_str() != name {
        return Err(Failure::Unsupported);
    }
    Ok(name.into())
}

pub(super) fn ticket(plan: &Plan) -> Result<Ticket, Failure> {
    let action = match &plan.action {
        Action::Create { new_branch, .. } => Intent::Create {
            new_branch: *new_branch,
        },
        Action::Detach { .. } => Intent::Detach,
        Action::Move { id, path: dest } => Intent::Move {
            id: id.clone(),
            path: path(dest)?,
        },
        Action::Lock { id } => Intent::Lock { id: id.clone() },
        Action::Unlock { id } => Intent::Unlock { id: id.clone() },
        Action::Remove { id } => Intent::Remove { id: id.clone() },
    };
    let layout = keepdeck_git::layout::discover(&plan.repo).map_err(|_| Failure::Stale)?;
    let ticket = Ticket {
        action,
        repo: path(&plan.repo)?,
        repo_link: super::registered(&layout.common, &plan.repo),
        path: path(&plan.path)?,
        branch: plan.branch.clone(),
        head: plan.head.clone(),
        version: plan.version.clone(),
        common: plan.common,
        root: plan.root,
        parent: plan.parent,
        source: plan.source,
        admin: plan.admin,
        registration: plan.registration,
    };
    if &restore(&ticket)? != plan {
        return Err(Failure::Stale);
    }
    Ok(ticket)
}

fn restore(t: &Ticket) -> Result<Plan, Failure> {
    let action = match &t.action {
        Intent::Create { new_branch } => Action::Create {
            path: t.path.clone().into(),
            branch: t.branch.clone().ok_or(Failure::Stale)?,
            commit: t.head.clone(),
            new_branch: *new_branch,
        },
        Intent::Detach => Action::Detach {
            path: t.path.clone().into(),
            commit: t.head.clone(),
        },
        Intent::Move { id, path } => Action::Move {
            id: id.clone(),
            path: path.into(),
        },
        Intent::Lock { id } => Action::Lock { id: id.clone() },
        Intent::Unlock { id } => Action::Unlock { id: id.clone() },
        Intent::Remove { id } => Action::Remove { id: id.clone() },
    };
    Ok(Plan {
        action,
        repo: t.repo.clone().into(),
        path: t.path.clone().into(),
        branch: t.branch.clone(),
        head: t.head.clone(),
        version: t.version.clone(),
        common: t.common,
        root: t.root,
        parent: t.parent,
        source: t.source,
        admin: t.admin,
        registration: t.registration,
    })
}

pub(super) fn failure(error: Error) -> Failure {
    match error {
        Error::Busy => Failure::Busy,
        Error::Dirty => Failure::Dirty,
        Error::Changed => Failure::Stale,
        Error::Unsupported => Failure::Unsupported,
        Error::ExternalFilter => Failure::ExternalFilter,
        Error::Unavailable => Failure::Unavailable,
        Error::Main => Failure::Main,
        Error::Locked => Failure::Locked,
        Error::InvalidDestination => Failure::InvalidDestination,
        Error::InvalidName => Failure::InvalidName,
        Error::Occupied => Failure::Occupied,
        Error::Exists => Failure::Exists,
    }
}

fn report(error: Failure) -> GitFailure {
    worktree_failure(match error {
        Failure::Busy => Error::Busy,
        Failure::PathUnresolved => return GitFailure::WorktreePathUnresolved,
        Failure::Dirty => Error::Dirty,
        Failure::Stale => Error::Changed,
        Failure::Unsupported => Error::Unsupported,
        Failure::ExternalFilter => Error::ExternalFilter,
        Failure::Unavailable => Error::Unavailable,
        Failure::Main => Error::Main,
        Failure::Locked => Error::Locked,
        Failure::InvalidDestination => Error::InvalidDestination,
        Failure::InvalidName => Error::InvalidName,
        Failure::Occupied => Error::Occupied,
        Failure::Exists => Error::Exists,
    })
}

pub(crate) fn manage_worktree(
    machine: &Requester,
    target: &GitTarget,
    generation: u64,
    plan: &Plan,
) -> Result<Outcome, GitFailure> {
    // The ticket says nothing of the linked checkout, and its source folder's
    // generation alone would admit it.
    if target.linked.is_some() {
        return Err(GitFailure::Revoked);
    }
    let request = Box::new(Request {
        workspace: target.workspace.clone(),
        team: target.team.as_ref().map(|team| team.id.clone()),
        folder_id: target.folder_id.clone(),
        generation,
        ticket: ticket(plan).map_err(report)?,
    });
    let reply = tokio::runtime::Handle::current()
        .block_on(machine.request(|ask| Event::ManageWorktree { ask, request }));
    match reply {
        Response::Replied(Answer::Worktree { op, result }) => Ok(Outcome {
            op: Some(op.0),
            status: result.map_err(report)?,
        }),
        Response::Replied(Answer::Refused { refusal }) => Err(match refusal {
            Refusal::Busy => GitFailure::Busy,
            Refusal::LocationHeld => GitFailure::BranchReserved,
            Refusal::JournalUnavailable | Refusal::JournalStuck => GitFailure::Unavailable,
            _ => GitFailure::Revoked,
        }),
        Response::Unanswered => Ok(Outcome {
            op: None,
            status: Status::Unknown,
        }),
        _ => Err(GitFailure::Unavailable),
    }
}

// Pending locations need not exist yet. Resolve their deepest existing
// ancestor so an alias of a parent cannot hide an overlapping reservation.
pub(crate) fn resolved(dir: &Dir) -> Result<Dir, Failure> {
    let original = Path::new(dir.as_str());
    if !original.is_absolute() {
        return Err(Failure::Busy);
    }
    for parent in original.ancestors() {
        match parent.canonicalize() {
            Ok(mut full) => {
                let tail = original.strip_prefix(parent).map_err(|_| Failure::Busy)?;
                if tail
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
                {
                    return Err(Failure::Busy);
                }
                if !tail.as_os_str().is_empty() {
                    full.push(tail);
                }
                return Ok(Dir::new(&path(&full)?));
            }
            // The prefix may currently be a file. Resolve that prefix too,
            // so a failed mkdir can later retry on the same physical path.
            Err(error) if error.kind() == std::io::ErrorKind::NotADirectory => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // A dangling symlink could become live when the destination appears.
                if !parent
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                {
                    return Err(Failure::PathUnresolved);
                }
            }
            Err(_) => return Err(Failure::Busy),
        }
    }
    Err(Failure::Busy)
}

pub(crate) fn execute_worktree(
    locks: &RepoLocks,
    ticket: &Ticket,
    recovering: bool,
    protected: &[Dir],
) -> StepResult {
    let plan = restore(ticket)?;
    // Lock the approved identity. The primitive checks the actual common
    // directory and registration again under this lock before any write.
    let (device, inode) = plan.common;
    let common = locks.common.for_key(DirectoryId { device, inode });
    let _guard = common.try_write().map_err(|err| match err {
        TryLockError::WouldBlock => Failure::Busy,
        TryLockError::Poisoned(_) => Failure::Unavailable,
    })?;
    let checkout = Checkout::open(&plan.repo).map_err(|_| Failure::Stale)?;
    let result = if recovering {
        git::reconcile(&checkout, &plan)
    } else {
        // The plan pins the directory it runs from, not its registration.
        if super::registered(&checkout.layout().common, &plan.repo) != ticket.repo_link {
            return Err(Failure::Stale);
        }
        let source = Dir::new(&ticket.path);
        let destination = match &ticket.action {
            Intent::Move { path, .. } => Some(Dir::new(path)),
            _ => None,
        };
        for dir in protected {
            let at = resolved(dir)?;
            if source.overlaps(&at) || destination.as_ref().is_some_and(|dest| dest.overlaps(&at)) {
                return Err(Failure::Busy);
            }
        }
        git::run(&checkout, &plan).map_err(failure)?
    };
    Ok(match result {
        ResultState::Completed => Status::Completed,
        ResultState::Partial => Status::Partial,
        ResultState::Unknown => Status::Unknown,
    })
}

//! The app's doors for the lifecycle handler. The sessions machine's are an
//! exact stop and the start boundary's cancel; git's are worktree.rs's steps
//! under the repository locks the rest of the app takes; the stores' are
//! their own port, each store forgetting under its own lock.

use super::StoreDoors;
use crate::session_machine::SessionMachine;
use crate::worktree::{self, RepoLocks};
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::doors::{Created, Doors, Probe, Protection};
use keepdeck_lifecycle::domain::ids::AttemptId;
use keepdeck_lifecycle::domain::journal::Ticket;
use keepdeck_lifecycle::domain::machine::Clean;
use keepdeck_lifecycle_api::SessionId;
use std::path::Path;
use std::sync::Arc;

pub struct AppDoors {
    sessions: SessionMachine,
    locks: RepoLocks,
    stores: Arc<dyn StoreDoors>,
}

impl AppDoors {
    pub fn new(sessions: SessionMachine, locks: RepoLocks, stores: Arc<dyn StoreDoors>) -> AppDoors {
        AppDoors { sessions, locks, stores }
    }
}

fn path(dir: &Dir) -> &Path {
    Path::new(dir.as_str())
}

impl Doors for AppDoors {
    fn inspect_project(&self, check: &keepdeck_lifecycle::domain::doors::FolderCheck) -> keepdeck_lifecycle::domain::doors::Inspection {
        worktree::project::inspect(&self.locks, check)
    }

    fn inspect_team(
        &self,
        check: &keepdeck_lifecycle::domain::doors::FolderCheck,
        folders: &[keepdeck_lifecycle::domain::world::ProjectFolder],
    ) -> keepdeck_lifecycle::domain::doors::Inspection {
        worktree::project::inspect_team(&self.locks, check, folders)
    }

    fn manage_worktree(
        &self,
        ticket: &keepdeck_lifecycle_api::worktree::Ticket,
        recovering: bool,
        protected: &[Dir],
    ) -> keepdeck_lifecycle_api::worktree::StepResult {
        worktree::execute_worktree(&self.locks, ticket, recovering, protected)
    }

    fn probe(&self, repo: &Dir, at: &Dir, branch: &str, base: Option<&str>) -> Probe {
        worktree::creation::probe(repo, at, branch, base)
    }

    fn create_worktree(&self, ticket: &Ticket, protected: &Protection) -> Created {
        worktree::creation::create(&self.locks, ticket, protected)
    }

    fn verify_created(&self, ticket: &Ticket, protected: &Protection) -> Result<(), String> {
        worktree::creation::verify(&self.locks, ticket, protected)
    }

    fn read_branches(&self, repo: &Dir, at: &Dir) -> Result<Vec<(String, String)>, String> {
        worktree::born_branches(&self.locks, path(repo), path(at))
    }

    fn clean(&self, how: &Clean) -> Result<(), keepdeck_lifecycle::domain::doors::CleanError> {
        match how {
            Clean::Unheld { target } => worktree::unheld::apply(&self.locks, target, worktree::unheld::Action::Remove).map_err(Into::into),
            Clean::Checkout { ticket, protected } => worktree::creation::cleanup(&self.locks, ticket, protected, worktree::creation::Cleanup::Checkout),
            Clean::BranchAt { ticket, protected } => worktree::creation::cleanup(&self.locks, ticket, protected, worktree::creation::Cleanup::Branch),
            Clean::TagHead { target } => worktree::unheld::apply(&self.locks, target, worktree::unheld::Action::Tag).map_err(Into::into),
            Clean::Disarm { dir } => self.stores.disarm(dir).map_err(Into::into),
            Clean::Stores { workspace } => self.stores.forget(workspace).map_err(Into::into),
            Clean::Retain { workspaces } => self.stores.retain(workspaces).map_err(Into::into),
            Clean::Discard { plugin, paths } => self.stores.discard(plugin, paths).map_err(Into::into),
        }
    }

    fn stop(&self, session: SessionId) {
        self.sessions.stop(session);
    }

    fn cancel(&self, attempts: &[AttemptId]) -> Vec<AttemptId> {
        self.sessions.boundary.cancel(attempts)
    }
}

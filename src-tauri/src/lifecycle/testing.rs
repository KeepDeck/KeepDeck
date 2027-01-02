//! The machine as the app's tests hold it: booted behind a claim on a test
//! home, on the deck of one project, with doors that do what is asked and
//! owners a test plays.

use super::Lifecycle;
use keepdeck_fsm_runtime::request::Response;
use keepdeck_lifecycle::domain::command::{Outcome, Owner, Revision};
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::doors::Doors;
use keepdeck_lifecycle::domain::ids::{AttemptId, PaneId, TeamId, ProjectId};
use keepdeck_lifecycle::domain::journal::Ticket;
use keepdeck_lifecycle::domain::machine::snapshot::snapshot;
use keepdeck_lifecycle::domain::machine::start::StartFolder;
use keepdeck_lifecycle::domain::machine::{Clean, Event, Load};
use keepdeck_lifecycle::domain::model::Answer;
use keepdeck_lifecycle::domain::world::{DeckFacts, PaneFacts, ProjectFolder, TeamAtFacts, TeamFacts, ProjectFacts};
use keepdeck_lifecycle_api::SessionId;
use std::sync::Arc;
use std::time::Duration;

pub struct FakeDoors;

impl Doors for FakeDoors {
    fn inspect_project(&self, _: &keepdeck_lifecycle::domain::doors::FolderCheck) -> keepdeck_lifecycle::domain::doors::Inspection {
        unreachable!()
    }
    fn inspect_team(&self, _: &keepdeck_lifecycle::domain::doors::FolderCheck, _: &[ProjectFolder]) -> keepdeck_lifecycle::domain::doors::Inspection {
        unreachable!()
    }
    fn manage_worktree(
        &self,
        _ticket: &keepdeck_lifecycle_api::worktree::Ticket,
        _recovering: bool,
        _protected: &[Dir],
    ) -> keepdeck_lifecycle_api::worktree::StepResult {
        Ok(keepdeck_lifecycle_api::worktree::Status::Completed)
    }

    fn probe(&self, _repo: &Dir, _path: &Dir, _branch: &str, _: Option<&str>) -> keepdeck_lifecycle::domain::doors::Probe {
        Err(keepdeck_lifecycle::domain::doors::ProbeFailure::Unavailable)
    }
    fn create_worktree(&self, _: &Ticket, _: &keepdeck_lifecycle::domain::doors::Protection) -> keepdeck_lifecycle::domain::doors::Created {
        unreachable!()
    }
    fn verify_created(&self, _: &Ticket, _: &keepdeck_lifecycle::domain::doors::Protection) -> Result<(), String> { unreachable!() }
    fn read_branches(&self, _repo: &Dir, _path: &Dir) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }
    fn clean(&self, _how: &Clean) -> Result<(), keepdeck_lifecycle::domain::doors::CleanError> {
        Ok(())
    }
    fn stop(&self, _session: SessionId) {}
    fn cancel(&self, _attempts: &[AttemptId]) -> Vec<AttemptId> {
        Vec::new()
    }
}

/// The stores' doors, with nothing behind them to clean.
pub struct NoStores;

impl super::StoreDoors for NoStores {
    fn disarm(&self, _dir: &Dir) -> Result<(), String> {
        Ok(())
    }
    fn forget(&self, _project: &ProjectId) -> Result<(), String> {
        Ok(())
    }
    fn retain(&self, _projects: &[ProjectId]) -> Result<(), String> {
        Ok(())
    }
    fn discard(&self, _plugin: &str, _paths: &[String]) -> Result<(), String> {
        Ok(())
    }
}

pub fn test_project_id() -> ProjectId {
    ProjectId("ws-a".into())
}

/// A project folder with nothing recorded of its repository.
pub fn folder(id: &str, path: &str) -> ProjectFolder {
    ProjectFolder { id: id.into(), path: Dir::new(path), identity: None, git_identity: None, session_origins: None, common: None }
}

/// The page's fact of that folder, attached as the deck stood at `revision`.
pub fn attached(path: &str, revision: u64) -> std::collections::BTreeMap<String, StartFolder> {
    [("root".to_owned(), StartFolder { cwd: path.into(), assigned_at: Revision(revision) })].into()
}

/// The project `ws-a` on /repo, its team-r in that folder with panes 1 and 2.
pub fn deck() -> DeckFacts {
    DeckFacts {
        projects: vec![ProjectFacts {
            mark: None,
            id: test_project_id(),
            name: "app".into(),
            folders: vec![folder("root", "/repo")],
            worktree_base: Some(Dir::new("/wt")),
            archived: false,
            archiving: false,
            teams: vec![TeamFacts { common: None, id: TeamId("team-r".into()), at: TeamAtFacts::Attached { cwd: Dir::new("/repo"), branch: None } }],
            panes: vec![
                PaneFacts { start: None, id: PaneId(1), team: TeamId("team-r".into()), remote: false, suspended: false },
                PaneFacts { start: None, id: PaneId(2), team: TeamId("team-r".into()), remote: false, suspended: false },
            ],
        }],
    }
}

/// The home a copy on `home` would own.
pub fn claimed(home: &std::path::Path) -> crate::single::Owned {
    let crate::single::Admission::This(owned) = crate::single::enter(home) else { panic!("a free home") };
    owned
}

pub async fn booted(home: &std::path::Path, doors: Arc<FakeDoors>) -> Lifecycle {
    let lifecycle = Lifecycle::start(doors, claimed(home));
    let response = lifecycle.requester().request(|ask| Event::Handshake { ask, deck: deck(), load: Load::Loaded, starts: None }).await;
    assert!(matches!(response, Response::Replied(Answer::Booted { .. })), "{response:?}");
    lifecycle
}

/// Owners answer every command in the snapshot but those of `carried` —
/// someone else's to answer — the deck saves, until the machine has nothing
/// left of its own.
pub async fn owners_until_idle_but(lifecycle: &Lifecycle, carried: &[Owner]) {
    let requester = lifecycle.requester();
    let mut revision = 0;
    for _ in 0..200 {
        let state = requester.machine().state().borrow().value.clone();
        if state.ops.is_empty() {
            return;
        }
        for command in snapshot(&state).commands.into_iter().filter(|command| !carried.contains(&command.owner)) {
            let outcome = if command.cmd.owner() == Owner::Deck {
                revision += 1;
                Outcome::Applied { revision: Some(Revision(revision)) }
            } else {
                Outcome::Applied { revision: None }
            };
            requester.send(Event::Answered { id: command.id, outcome });
        }
        requester.send(Event::DeckSaved { revision: Revision(revision) });
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the machine did not finish: {:#?}", requester.machine().state().borrow().value.ops);
}

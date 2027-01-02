//! The lifecycle machine, running: started on `keepdeck-fsm-runtime` with its
//! handler, on the journal in a folder, behind its requester. Whoever
//! builds the app owns the folder's claim and the doors; this starts the
//! machine on them.

use super::handler::Handler;
use super::journal::{DiskJournal, Unreadable};
pub use super::journal::Loaded;
use super::requester::{PendingReplies, Requester};
use crate::domain::doors::Doors;
use crate::domain::ids::AskId;
use crate::domain::machine::{update, work, State};
use keepdeck_fsm_runtime::Runtime;
use std::path::Path;
use std::sync::Arc;

/// Read the journal in `root`: every readable entry, and the name of every
/// file boot goes on without. An error when the folder cannot be read, or an
/// entry that is not replayed cannot be kept: an unreadable journal is not an
/// empty one, and nothing may start as if it were. `lock` is the file of the
/// folder's claim, named by whoever holds the claim: it is no entry. Read
/// once, by whoever holds the claim, and handed to [`start`]: a second read
/// would not name what the first one set aside.
pub fn load_journal(root: &Path, lock: &str) -> std::io::Result<Loaded> {
    DiskJournal::new(root.to_path_buf(), lock).load()
}

/// Start the machine on `journal`, read from `root` by [`load_journal`]. The
/// files that read dropped are named here, where the log is up. Call where a
/// tokio runtime is entered.
pub fn start(root: &Path, lock: &str, journal: Loaded, doors: Arc<dyn Doors>) -> Requester {
    for dropped in &journal.dropped {
        let level = if matches!(dropped.why, Unreadable::StrayFile) { log::Level::Warn } else { log::Level::Error };
        log::log!(level, "lifecycle: journal file {} is not replayed ({:?}); kept: {:?}", dropped.name, dropped.why, dropped.kept);
    }
    let disk = DiskJournal::new(root.to_path_buf(), lock);
    let pending = PendingReplies::default();
    let handler = Handler::new(doors, disk, pending.clone());
    let mut state = State::start(journal.entries);
    state.receipts = journal.receipts;
    let machine = Runtime::start(state, update, work, handler);
    Requester::new(machine, pending, AskId)
}

/// The machine on its real runtime, handler, journal on disk and requester,
/// with fake doors for git, the stores and the sessions machine.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::command::{Cmd, Outcome, Owner, Revision};
    use crate::domain::dir::Dir;
    use crate::domain::ids::{AttemptId, PaneId, TeamId, ProjectId};
    use crate::domain::journal::Ticket;
    use crate::domain::machine::snapshot::snapshot;
    use crate::domain::machine::{Clean, Event, LaunchOwner, LeaseAsk, Load, PERMIT_LIFE};
    use crate::domain::model::{Answer, Consent, Draft, Intent, Place, Refusal, Site, TreeSource};
    use keepdeck_fsm_runtime::request::Response;
    use crate::domain::world::{DeckFacts, PaneFacts, ProjectFolder, TeamAtFacts, TeamFacts, ProjectFacts};
    use keepdeck_lifecycle_api::SessionId;
    use std::sync::Mutex;
    use std::time::Duration;

    /// The claim's lock file, as the app names it.
    const LOCK_FILE: &str = "lock";

    /// Doors that do what is asked, or panic where a test makes them.
    #[derive(Default)]
    struct FakeDoors {
        cleaned: Mutex<Vec<Clean>>,
        panic_on_clean: bool,
        panic_on_probe: bool,
    }

    impl Doors for FakeDoors {
        fn inspect_project(&self, _: &crate::domain::doors::FolderCheck) -> crate::domain::doors::Inspection {
            unreachable!()
        }
        fn inspect_team(&self, _: &crate::domain::doors::FolderCheck, _: &[ProjectFolder]) -> crate::domain::doors::Inspection {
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
        fn probe(&self, _repo: &Dir, _path: &Dir, _branch: &str, _: Option<&str>) -> crate::domain::doors::Probe {
            if self.panic_on_probe {
                panic!("a probe that cannot look");
            }
            Err(crate::domain::doors::ProbeFailure::Unavailable)
        }
        fn create_worktree(&self, _: &Ticket, _: &crate::domain::doors::Protection) -> crate::domain::doors::Created {
            unreachable!()
        }
        fn verify_created(&self, _: &Ticket, _: &crate::domain::doors::Protection) -> Result<(), String> { unreachable!() }
        fn read_branches(&self, _repo: &Dir, _path: &Dir) -> Result<Vec<(String, String)>, String> {
            Ok(Vec::new())
        }
        fn clean(&self, how: &Clean) -> Result<(), crate::domain::doors::CleanError> {
            if self.panic_on_clean {
                panic!("a door that panics");
            }
            self.cleaned.lock().unwrap().push(how.clone());
            Ok(())
        }
        fn stop(&self, _session: SessionId) {}
        fn cancel(&self, _attempts: &[AttemptId]) -> Vec<AttemptId> {
            Vec::new()
        }
    }

    fn test_project_id() -> ProjectId {
        ProjectId("ws-a".into())
    }

    fn deck() -> DeckFacts {
        DeckFacts {
            projects: vec![ProjectFacts {
                folders: vec![ProjectFolder {
                    id: "root".into(), path: Dir::new("/repo"), identity: None, git_identity: None, session_origins: None, common: None,
                }],
                mark: None,
                id: test_project_id(),
                name: "app".into(),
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

    async fn handshake(requester: &Requester) -> Response<Answer> {
        requester.request(|ask| Event::Handshake { ask, deck: deck(), load: Load::Loaded, starts: None }).await
    }

    async fn booted(root: &Path, doors: Arc<FakeDoors>) -> Requester {
        let requester = start(root, LOCK_FILE, load_journal(root, LOCK_FILE).expect("the journal"), doors);
        let response = handshake(&requester).await;
        assert!(matches!(response, Response::Replied(Answer::Booted { .. })), "{response:?}");
        requester
    }

    /// Owners answer every command in the snapshot, the deck saves, until the
    /// machine has nothing left of its own.
    async fn owners_until_idle(requester: &Requester) {
        let mut revision = 0;
        for _ in 0..200 {
            let state = requester.machine().state().borrow().value.clone();
            if state.ops.is_empty() {
                return;
            }
            for command in snapshot(&state).commands {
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

    fn close_agent(pane: u64) -> Intent {
        Intent::CloseAgent { project: test_project_id(), pane: PaneId(pane), consent: Consent::default() }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_close_is_answered_only_with_its_entry_on_disk_and_the_entry_goes_when_it_is_done() {
        let dir = tempfile::tempdir().unwrap();
        let requester = booted(dir.path(), Arc::new(FakeDoors::default())).await;
        let reply = requester.request(|ask| Event::Intent { ask, intent: close_agent(2) }).await;
        let Response::Replied(Answer::Accepted { op, .. }) = reply else { panic!("{reply:?}") };
        let file = dir.path().join(format!("{op}.json"));
        assert!(file.exists(), "accepted means on disk");
        owners_until_idle(&requester).await;
        assert!(!file.exists(), "removed once every step is done");
        let state = requester.machine().state().borrow().value.clone();
        assert!(!state.world.panes.contains_key(&PaneId(2)));
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_journal_the_disk_refuses_answers_journal_unavailable_and_lets_the_pane_go() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let requester = booted(dir.path(), Arc::new(FakeDoors::default())).await;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let reply = requester.request(|ask| Event::Intent { ask, intent: close_agent(2) }).await;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(reply, Response::Replied(Answer::refused(Refusal::JournalUnavailable)));
        let again = requester.request(|ask| Event::Intent { ask, intent: close_agent(2) }).await;
        assert!(matches!(again, Response::Replied(Answer::Accepted { .. })), "the capture was let go: {again:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_door_that_panics_is_an_outcome_and_the_step_stays_owed() {
        let dir = tempfile::tempdir().unwrap();
        let requester = booted(dir.path(), Arc::new(FakeDoors { panic_on_clean: true, ..FakeDoors::default() })).await;
        // The reconciliation's own cleanup panics: it is said, and done with.
        let consent = Consent { stops: vec![PaneId(1), PaneId(2)], ..Consent::default() };
        let reply = requester.request(|ask| Event::Intent { ask, intent: Intent::CloseProject { project: test_project_id(), consent } }).await;
        assert!(matches!(reply, Response::Replied(Answer::Accepted { .. })));
        for _ in 0..200 {
            let state = requester.machine().state().borrow().value.clone();
            if state.ops.values().any(|op| op.owed) {
                let on_disk = std::fs::read_dir(dir.path()).unwrap().filter_map(|entry| entry.ok()).any(|entry| entry.file_name().to_string_lossy().starts_with("op-"));
                assert!(on_disk, "a debt keeps its entry");
                return;
            }
            for command in snapshot(&state).commands {
                let outcome = match command.cmd {
                    Cmd::RemoveProject { .. } => Outcome::Applied { revision: Some(Revision(1)) },
                    _ => Outcome::Applied { revision: None },
                };
                requester.send(Event::Answered { id: command.id, outcome });
            }
            requester.send(Event::DeckSaved { revision: Revision(1) });
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no debt: {:#?}", requester.machine().state().borrow().value.ops);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_restart_reads_the_journal_and_finishes_what_it_left() {
        let dir = tempfile::tempdir().unwrap();
        {
            let requester = booted(dir.path(), Arc::new(FakeDoors::default())).await;
            let reply = requester.request(|ask| Event::Intent { ask, intent: close_agent(2) }).await;
            assert!(matches!(reply, Response::Replied(Answer::Accepted { .. })));
            // The app dies here, and its machine with it — and, as with a
            // process that has exited, nothing of it writes any more.
            let mut states = requester.machine().state();
            drop(requester);
            while states.changed().await.is_ok() {}
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let requester = booted(dir.path(), Arc::new(FakeDoors::default())).await;
        let state = requester.machine().state().borrow().value.clone();
        assert!(state.forgotten.panes.contains(&PaneId(2)), "forgotten from the journal before any door opens");
        owners_until_idle(&requester).await;
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "every entry done and removed");
    }

    /// A probe that cannot look does not hand the place out on a guess: it
    /// says the place is taken, and a place typed by hand is refused.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_probe_that_cannot_look_says_the_place_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let requester = booted(dir.path(), Arc::new(FakeDoors { panic_on_probe: true, ..FakeDoors::default() })).await;
        let source = TreeSource { instance: "app#1".into(), folder_id: "root".into(), checkout: "shown".into() };
        let site = Site::New { place: Some(Place { path: Dir::new("/wt/mine"), branch: "mine".into() }), base: None, source };
        let intent = Intent::CreateTeam { project: test_project_id(), team: TeamId("team-n".into()), site, draft: Draft::default(), members: vec![] };
        // A place taken as free would wait on its creation, which no owner
        // here carries out: the refusal is the prompt answer.
        let reply = tokio::time::timeout(Duration::from_secs(5), requester.request(|ask| Event::Intent { ask, intent })).await;
        assert_eq!(reply.ok(), Some(Response::Replied(Answer::refused(Refusal::LocationHeld))));
    }

    /// A permit lapses on the clock the machine owes it: still out just
    /// before its life is up, taken back once it is.
    #[tokio::test(start_paused = true)]
    async fn a_permit_is_taken_back_by_the_clock_once_its_life_is_up() {
        let dir = tempfile::tempdir().unwrap();
        let requester = booted(dir.path(), Arc::new(FakeDoors::default())).await;
        let lease = LeaseAsk::Launch { project: test_project_id(), owner: LaunchOwner::Pane { pane: PaneId(1) }, dir: Some(Dir::new("/repo")) };
        let reply = requester.request(|ask| Event::Lease { ask, lease }).await;
        let Response::Replied(Answer::Leased { permit }) = reply else { panic!("{reply:?}") };
        let held = || requester.machine().state().borrow().value.permits.contains_key(&permit);
        tokio::time::sleep(PERMIT_LIFE - Duration::from_millis(1)).await;
        assert!(held(), "still out just before its life is up");
        tokio::time::sleep(Duration::from_millis(2)).await;
        assert!(!held(), "taken back once it is up");
    }

    /// A journal that cannot be read is an error, never an empty journal:
    /// nothing may start as if the operations it holds were done.
    #[test]
    fn a_journal_that_cannot_be_read_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_journal(&dir.path().join("not-there"), LOCK_FILE).is_err(), "not to be read");
    }

    /// A file the journal cannot replay does not stop the start: the one read
    /// sets it aside, and `start` is told, to log it.
    #[test]
    fn the_read_drops_what_it_cannot_replay_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("op-3.json"), "not an entry").unwrap();
        let loaded = load_journal(dir.path(), LOCK_FILE).expect("the journal");
        assert_eq!(loaded.dropped.iter().map(|dropped| dropped.name.as_str()).collect::<Vec<_>>(), ["op-3.json"]);
        assert!(loaded.entries.is_empty());
        assert!(!dir.path().join("op-3.json").exists(), "set aside by the read");
    }
}

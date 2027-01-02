//! A standing team's next target in a worktree made for it: the old target
//! and the panes' own starts hold until the new one is saved.

use super::tree_source::{folder, plan, probing, project, review, shown};
use super::*;
use crate::domain::command::{TeamDestination, TeamSource};
use crate::domain::doors::{CreateError, LinkedKey};
use crate::domain::journal::{CreationIssue, MoveStop, Receipt};

const OLD: &str = "/wt/kd-app-1";

fn linked(folder: &str, checkout: &str) -> Option<TeamSource> {
    Some(TeamSource {
        folder_id: folder.into(),
        registration: Some(LinkedKey { checkout: checkout.into(), admin: "1:4".into() }),
    })
}

fn old() -> TeamDestination {
    TeamDestination { cwd: Dir::new(OLD), branch: Some("kd/app/1".into()), source: linked("root", "1:9") }
}

fn new() -> TeamDestination {
    TeamDestination { cwd: review().path, branch: Some(review().branch), source: linked("k0", "1:3") }
}

/// The project with its team at `at`. Its panes were started in the old
/// directory. `reported`: the page names the team at all.
fn opened(at: &TeamDestination, reported: bool, journal: Vec<Entry>, receipts: Vec<Receipt>) -> Sim {
    let mut deck = project();
    deck.projects[0].teams[0].at = TeamAtFacts::Attached { cwd: at.cwd.clone(), branch: at.branch.clone() };
    for pane in deck.projects[0].panes.iter_mut().filter(|pane| pane.team == team("1")) {
        pane.start = Some(Dir::new(OLD));
    }
    let mut facts = root_facts();
    let teams = &mut facts.projects.get_mut(&test_project_id()).unwrap().teams;
    let row = teams.get_mut(&team("1")).unwrap();
    row.cwd = at.cwd.as_str().into();
    row.source = at.source.clone();
    if !reported {
        teams.clear();
    }
    let mut sim = Sim::new(journal);
    sim.state.receipts.extend(receipts);
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(facts) });
    sim
}

fn to(sim: &Sim, place: Place) -> Intent {
    Intent::ChangeTeamTarget {
        project: test_project_id(), team: team("1"),
        site: Site::New { place: Some(place), base: None, source: shown(sim) },
        previous: Some(Box::new(queries::previous_target(&sim.state, &test_project_id(), &team("1")).unwrap())),
    }
}

/// The move as far as Git's own step.
fn creating(sim: &mut Sim, place: Place) -> (AskId, OpId) {
    let leads_to = place.path.clone();
    creating_at(sim, place, leads_to)
}

/// The same, where the disk says the chosen path leads to `leads_to`.
fn creating_at(sim: &mut Sim, place: Place, leads_to: Dir) -> (AskId, OpId) {
    let ask = sim.intent(to(sim, place));
    let (op, repo, path) = probing(sim);
    assert_eq!(repo, Dir::new("/src/k0"));
    sim.send(Event::Probed { op, path, result: Ok(plan(op, "/src/k0", leads_to)) });
    sim.flush_journals();
    assert!(git_runs(sim));
    (ask, op)
}

fn git_runs(sim: &Sim) -> bool {
    sim.owed().iter().any(|effect| matches!(effect, Effect::CreateWorktree { .. }))
}

fn moves(sim: &Sim) -> Vec<Due> {
    sim.pending_matching(|cmd| matches!(cmd, Cmd::MoveTeam { .. }))
}

fn cwd(sim: &Sim) -> Dir {
    sim.state.world.team_cwd(&team("1")).unwrap()
}

/// Whether the team takes a new member now.
fn takes_members(sim: &mut Sim) -> bool {
    let ask = sim.intent(seat("1"));
    sim.refusal(ask).is_none()
}

#[test]
fn a_team_keeps_its_directory_until_its_new_worktree_is_saved_and_its_panes_keep_theirs_after() {
    let mut sim = opened(&old(), true, vec![], vec![]);
    sim.drive();
    let stale = Intent::ChangeTeamTarget {
        project: test_project_id(), team: team("1"), previous: None,
        site: Site::New { place: Some(review()), base: None, source: shown(&sim) },
    };
    let ask = sim.intent(stale);
    assert_eq!(sim.refusal(ask), Some(Refusal::ProjectChanged), "the caller saw no present target");

    let (ask, op) = creating(&mut sim, review());
    assert!(!takes_members(&mut sim));
    let close = sim.close(disband("1", Consent::default()));
    assert_eq!(sim.refusal(close), Some(Refusal::Busy));
    sim.send(Event::Created { op, result: Ok(birth()) });
    sim.flush_journals();
    let sent = moves(&sim);
    assert!(matches!(&sent[..], [due] if matches!(&due.cmd, Cmd::MoveTeam { from, to, .. } if **from == old() && **to == new())));
    sim.apply(|cmd| matches!(cmd, Cmd::MoveTeam { .. }));
    sim.flush_journals();
    assert_eq!((cwd(&sim), sim.answer(ask)), (Dir::new(OLD), None), "applied, not saved");
    assert!(!takes_members(&mut sim));

    // The page is replaced before the save: the new one compares again.
    let activated = sim.next_ask();
    sim.send(Event::ActivatePage { ask: activated, page: 1 });
    assert_eq!(moves(&sim), sent);
    let revision = Revision(sim.revision + 1);
    sim.send(Event::Page { page: 1, event: PageEvent::Answered { id: sent[0].id, outcome: Outcome::Unchanged { revision: Some(revision) } } });
    sim.send(Event::Page { page: 1, event: PageEvent::DeckSaved { revision } });
    sim.flush_journals();
    assert_eq!(sim.accepted_op(ask), op);
    assert_eq!(cwd(&sim), review().path);
    assert_eq!(sim.state.world.pane_cwd(&PaneId(1)), Some(Dir::new(OLD)));
    assert!(sim.disk.is_empty() && sim.state.ops.is_empty());
    assert!(takes_members(&mut sim));
}

#[test]
fn the_directory_a_team_left_stays_live_until_its_last_pane_goes() {
    let live = |sim: &Sim| sim.state.live_roots().0[&test_project_id()].clone();
    let mut before = opened(&old(), true, vec![], vec![]);
    before.drive();
    assert!(live(&before).starts.is_empty(), "the team's own");
    let mut sim = opened(&new(), true, vec![], vec![]);
    sim.drive();
    let first = live(&sim);
    assert_eq!(first.starts.keys().collect::<Vec<_>>(), [OLD]);
    assert_eq!(first.teams[&team("1")].cwd, "/src/review");

    // The page no longer confirms one pane, then the other.
    sim.pane_facts(1, |pane| pane.cwd = None);
    assert!(std::sync::Arc::ptr_eq(&live(&sim), &first), "the second pane holds it");
    sim.pane_facts(2, |pane| pane.cwd = None);
    assert!(live(&sim).starts.is_empty());
    sim.pane_facts(2, |pane| pane.cwd = Some(Dir::new(OLD)));
    let again = live(&sim);
    assert_ne!(again.starts[OLD].generation, first.starts[OLD].generation);
    assert_eq!((&again.teams, &again.git_folders), (&first.teams, &first.git_folders));

    // A close revokes it when asked, before its entry is on disk, and
    // keeps it revoked once accepted, while the page still has the pane.
    let ask = sim.close(close_agent(2));
    assert_eq!(sim.answer(ask), None, "its entry is not on disk");
    assert!(live(&sim).starts.is_empty());
    sim.write_journals();
    sim.accepted_op(ask);
    assert!(sim.state.world.panes.contains_key(&PaneId(2)));
    assert!(live(&sim).starts.is_empty());
}

#[test]
fn a_new_worktree_inside_the_team_s_own_directory_is_refused_before_the_disk_is_asked() {
    let mut sim = opened(&old(), true, vec![], vec![]);
    sim.drive();
    let ask = sim.intent(to(&sim, Place { path: Dir::new("/wt/kd-app-1/review"), ..review() }));
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld));
    assert!(sim.state.ops.is_empty());
    assert!(takes_members(&mut sim));
}

#[test]
fn while_git_makes_the_worktree_a_pane_may_stop_or_rise_only_where_it_was() {
    // Only the disk knows that a link leads into the old directory. Git's
    // own door refuses it later; until then the pane must not rise there.
    let link = Place { path: Dir::new("/links/review"), ..review() };
    for (place, leads_to, rises) in [
        (review(), review().path, true),
        (link, Dir::new("/wt/kd-app-1/review"), false),
    ] {
        let mut sim = opened(&old(), true, vec![], vec![]);
        let slot = live(&mut sim, 1);
        sim.pane_facts(1, |pane| pane.slot = slot);
        sim.pane_facts(2, |pane| pane.idle = StartIdle::Parked);
        sim.drive();
        creating_at(&mut sim, place, leads_to);
        let running = view(&sim, 1).unwrap().actions;
        assert!(running.can_stop && running.suspend_block.is_none());
        assert!(running.restart.is_none(), "a restart may begin anew, where the team runs");
        assert_eq!(view(&sim, 2).unwrap().actions.can_wake, rises);
        let ask = sim.intent(wake(2));
        assert_eq!(sim.refusal(ask), (!rises).then_some(Refusal::Busy));
        let ask = sim.intent(Intent::Stop { project: test_project_id(), instance: "ws-a#1".into(), pane: PaneId(1) });
        sim.accepted_op(ask);
    }
}

#[test]
fn a_fresh_restart_taken_before_the_move_begins_in_the_new_worktree_once_it_is_saved() {
    let (mut sim, _, _) = resumed_and_running(WakeOrigin::Manual);
    sim.state.world.projects.get_mut(&test_project_id()).unwrap().folders.push(folder("k0", "/src/k0"));
    sim.facts(|facts| {
        facts.projects = root_facts().projects;
        facts.projects.get_mut(&test_project_id()).unwrap().teams.get_mut(&team("1")).unwrap().source = old().source;
    });
    let restart = sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
    let (ask, op) = creating(&mut sim, review());
    sim.drive_leaving(&|cmd| !matches!(cmd, Cmd::Retire { .. } | Cmd::Release { .. }));
    sim.accepted_op(restart);
    sim.pane_facts(1, |pane| {
        pane.slot = Slot::Empty;
        pane.plan = None;
    });
    assert!(sim.steps(1).is_empty(), "the old conversation is not let go of either: {:?}", sim.steps(1));

    // `drive_leaving` has Git answer like the rest of the world.
    assert!(!git_runs(&sim) && sim.state.ops.contains_key(&op));
    sim.apply(|cmd| matches!(cmd, Cmd::MoveTeam { .. }));
    sim.flush_journals();
    assert_eq!((cwd(&sim), sim.answer(ask)), (Dir::new(OLD), None));
    assert!(sim.steps(1).is_empty(), "applied, not saved");
    sim.save();
    assert_eq!(sim.accepted_op(ask), op);
    assert_eq!(cwd(&sim), review().path);
    // The move holds its team until its entry is off disk.
    assert!(sim.disk.contains_key(&op) && sim.steps(1).is_empty());
    sim.flush_journals();
    assert!(!sim.disk.contains_key(&op));
    let steps = sim.steps(1);
    assert!(matches!(&steps[..], [due] if matches!(&due.cmd, Cmd::ProbeDir { dir, .. } if *dir == review().path)), "{steps:?}");
}

#[test]
fn a_move_that_fails_leaves_the_team_at_work_in_its_old_directory() {
    let refused = CreateError::Refused("full".into());
    let uncertain = CreateError::Uncertain { issue: CreationIssue::Add, reason: "lost".into() };
    let path = || review().path.as_str().to_owned();
    for (failure, expected, held) in [
        (None, Refusal::JournalUnavailable, false),
        (Some(refused), Refusal::WorktreeNotCreated { path: path(), reason: "full".into() }, false),
        (Some(uncertain), Refusal::TeamNotMoved { path: path() }, true),
    ] {
        let mut sim = opened(&old(), true, vec![], vec![]);
        sim.drive();
        let ask = if let Some(failure) = failure {
            let (ask, op) = creating(&mut sim, review());
            sim.send(Event::Created { op, result: Err(failure) });
            ask
        } else {
            let ask = sim.intent(to(&sim, review()));
            let (op, _, path) = probing(&sim);
            sim.send(Event::Probed { op, path: path.clone(), result: Ok(plan(op, "/src/k0", path)) });
            let attempt = sim.owed().into_iter().find_map(|effect| match effect {
                Effect::WriteJournal { attempt, .. } => Some(attempt),
                _ => None,
            }).expect("the entry comes before Git");
            sim.send(Event::JournalWritten { op, attempt, result: Err("disk full".into()) });
            assert!(!git_runs(&sim));
            ask
        };
        sim.flush_journals();
        assert_eq!(sim.refusal(ask), Some(expected));
        assert!(moves(&sim).is_empty() && !git_runs(&sim));
        assert_eq!(cwd(&sim), Dir::new(OLD));
        assert_eq!(queries::check(&sim.state, &test_project_id(), "k0", &review()).is_some(), held);
        assert_eq!(!sim.disk.is_empty(), held);
        assert!(takes_members(&mut sim));
        assert!(capture::close_project_blocked(&sim.state, &test_project_id()).is_none());
    }
}

#[test]
fn after_a_crash_the_saved_target_alone_decides_and_git_never_runs_again() {
    let mut sim = opened(&old(), true, vec![], vec![]);
    sim.drive();
    let (_, op) = creating(&mut sim, review());
    sim.send(Event::Created { op, result: Ok(birth()) });
    sim.flush_journals();
    let entry = sim.disk[&op].clone();
    let receipt = sim.state.receipts.last().unwrap().clone();

    enum End { Moved { commands: usize }, Stopped(MoveStop), Waits }
    let main = TeamDestination { cwd: Dir::new("/repo"), branch: None, source: Some(TeamSource { folder_id: "root".into(), registration: None }) };
    let replaced = TeamDestination { source: linked("k0", "1:7"), ..new() };
    for (at, reported, proven, verified, end) in [
        (old(), true, true, Ok(()), End::Moved { commands: 1 }),
        (old(), true, true, Err("replaced".to_owned()), End::Stopped(MoveStop::Unproven)),
        (old(), true, false, Ok(()), End::Stopped(MoveStop::Unproven)),
        (new(), true, true, Ok(()), End::Moved { commands: 0 }),
        (main, true, true, Ok(()), End::Stopped(MoveStop::TargetChanged)),
        (replaced, true, true, Ok(()), End::Stopped(MoveStop::TargetChanged)),
        (old(), false, true, Ok(()), End::Waits),
    ] {
        let receipts = if proven { vec![receipt.clone()] } else { vec![] };
        let mut next = opened(&at, reported, vec![entry.clone()], receipts.clone());
        assert!(!git_runs(&next) && moves(&next).is_empty(), "nothing is written before the check");
        next.send(Event::Verified { op, result: verified });
        assert!(!git_runs(&next));
        next.drive();
        let commands = next.carried.iter().filter(|cmd| matches!(cmd, Cmd::MoveTeam { .. })).count();
        let Some(kept) = next.disk.get(&op).cloned() else {
            assert!(matches!(end, End::Moved { commands: expected } if commands == expected), "{at:?}");
            assert_eq!(cwd(&next), review().path);
            continue;
        };
        assert_eq!((commands, cwd(&next)), (0, at.cwd.clone()));
        let Work::MoveTeam { stop, .. } = &kept.work else { panic!("{kept:?}") };
        match end {
            End::Stopped(reason) => {
                assert_eq!(*stop, Some(reason));
                assert!(takes_members(&mut next));
                // Back at the old target later, the move is not resumed.
                let mut later = opened(&old(), true, vec![kept], receipts);
                later.send(Event::Verified { op, result: Ok(()) });
                later.drive();
                assert!(!later.carried.iter().any(|cmd| matches!(cmd, Cmd::MoveTeam { .. })));
                assert_eq!(cwd(&later), Dir::new(OLD));
            }
            End::Waits => {
                assert_eq!(*stop, None);
                assert!(!takes_members(&mut next));
            }
            End::Moved { .. } => panic!("still owed: {at:?}"),
        }
    }
}

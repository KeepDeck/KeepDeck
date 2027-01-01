//! A project owns its board whatever folders it has: none, or several in any
//! order. Only an id or an exact path tells one from another.

use super::*;
use crate::domain::doors::LinkedKey;
use std::sync::Arc;

fn opened(folders: &[(&str, &str)]) -> Sim {
    let mut deck = start_deck();
    // Checkouts of one repository: Git cannot tell them apart.
    deck.workspaces[0].folders = folders.iter().map(|(id, path)| plain(id, path, Some("/repo/.git"))).collect();
    let mut facts = root_facts();
    facts.workspaces.get_mut(&ws()).unwrap().folders = folders.iter().flat_map(|(id, path)| starts_at(id, path)).collect();
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(facts) });
    sim.drive();
    sim
}

fn write_dir(sim: &mut Sim, folder: &str) -> Option<Dir> {
    let generation = sim.state.live_roots().0[&ws()].folders[folder].generation;
    let ask = sim.next_ask();
    sim.send(Event::BeginRootWrite {
        ask, workspace: ws(), team: None, folder_id: Some(folder.into()), generation, registration: None,
        claim: Default::default(),
    });
    let Some(Answer::Leased { permit }) = sim.answer(ask) else { panic!("{folder}: {:?}", sim.answer(ask)) };
    let dir = sim.state.writers[&permit].dir.clone();
    sim.send(Event::WriteEnded { permit });
    dir
}

#[test]
fn the_order_of_folders_changes_no_access_team_place_or_pane_start() {
    let mut sim = opened(&[("a", "/a"), ("b", "/b2")]);
    let (live, plugins) = (sim.state.live_roots().0.clone(), sim.state.plugin_roots().0.clone());
    let (teams, panes) = (sim.state.world.teams.clone(), sim.state.world.panes.clone());
    let places = |sim: &Sim| ["a", "b"].map(|folder| queries::suggest(&sim.state, &ws(), folder, 1));
    let suggested = places(&sim);

    sim.state.world.workspaces.get_mut(&ws()).unwrap().folders.reverse();
    sim.facts(|_| {});
    assert!(Arc::ptr_eq(&live, &sim.state.live_roots().0));
    assert!(Arc::ptr_eq(&plugins, &sim.state.plugin_roots().0));
    assert_eq!((&sim.state.world.teams, &sim.state.world.panes), (&teams, &panes));
    assert_eq!(places(&sim), suggested);
    assert_eq!(write_dir(&mut sim, "a"), Some(Dir::new("/a")));
    assert_eq!(write_dir(&mut sim, "b"), Some(Dir::new("/b2")));
}

#[test]
fn a_project_without_folders_keeps_its_teams_and_chooses_no_directory() {
    let mut sim = opened(&[]);
    let live = sim.state.live_roots().0[&ws()].clone();
    assert!(live.folders.is_empty());
    assert_eq!(live.teams[&team("1")].cwd, "/wt/kd-app-1");
    assert!(sim.state.plugin_roots().0[&ws()].folders.is_empty());
    let new = sim.intent(Intent::CreateTeam {
        workspace: ws(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![],
    });
    assert_eq!(sim.refusal(new), Some(Refusal::WorkspaceChanged));
    let seated = sim.intent(seat("1"));
    assert_eq!(sim.refusal(seated), None, "its team takes members all the same");
    let whole = Intent::CloseWorkspace { workspace: ws(), consent: Consent::default() };
    assert!(shown(&sim, &whole).folders.iter().all(|folder| folder.path != Dir::new("/repo")));
}

#[test]
fn a_team_keeps_its_folder_binding_when_git_loses_its_registration() {
    use crate::domain::{command::TeamSource, world::GitIdentity};
    use queries::{ExistingTeamTarget, FolderUsage, FolderUser};

    let workspace = elsewhere();
    let linked = team("linked");
    let cwd = Dir::new("/worktrees/unregistered");
    let source = TeamSource { folder_id: "root".into(), registration: Some(registered()) };
    let git = GitIdentity { root: Dir::new("/b"), common: Dir::new("/b/.git"), identity: None };
    let mut deck = start_deck();
    deck.workspaces[1].folders[0].git_identity = Some(git.clone());
    deck.workspaces[1].teams.push(TeamFacts {
        id: linked.clone(),
        at: TeamAtFacts::Attached { cwd: cwd.clone(), branch: Some("review".into()) },
        common: None,
    });
    let mut facts = root_facts();
    facts.workspaces.get_mut(&workspace).unwrap().teams.insert(linked.clone(), start::StartDirectory {
        cwd: cwd.as_str().into(),
        assigned_at: Revision(0),
        source: Some(source.clone()),
    });
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(facts) });
    sim.drive();

    let original = sim.state.world.clone();
    let (read, mut disk) = sim.team_facts(&workspace, "root", &ExistingTeamTarget::Main);
    disk.inspection.as_mut().unwrap().selected[0].git = Some(git);
    // Both paths are reachable, but the inspected repo no longer lists
    // the external checkout or has a receipt for it.
    let ask = sim.intent(Intent::DetachFolder {
        workspace: workspace.clone(), page: read.page, instance: read.instance.clone(), folder_id: read.folder_id.clone(),
    });
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::DetachFolder { .. })).pop().unwrap();
    let usage = read.answer(&sim.state, &disk);
    let grant = sim.next_ask();
    sim.send(Event::BeginDetach { ask: grant, id: due.id, read: Box::new(read), usage: usage.clone() });
    assert_eq!(sim.refusal(grant), Some(Refusal::LocationHeld), "{usage:?}");
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld));
    assert_eq!(usage, FolderUsage::InUse { users: vec![FolderUser::Team { team: linked.clone(), path: cwd }] });
    assert_eq!(sim.state.world, original);
    assert_eq!(sim.state.starts.facts.as_ref().unwrap().workspaces[&workspace].teams[&linked].source, Some(source));
}

#[test]
fn a_team_outside_the_folders_writes_only_through_the_folder_its_evidence_names() {
    let linked = |folder: &str, registration: LinkedKey| Some(crate::domain::command::TeamSource {
        folder_id: folder.into(), registration: Some(registration),
    });
    let again = || LinkedKey { checkout: "1:3".into(), admin: "1:9".into() };
    let found = |sim: &mut Sim, common: &str| {
        sim.state.world.teams.get_mut(&team("1")).unwrap().common = Some(Dir::new(common));
    };
    let bind = |sim: &mut Sim, source| sim.facts(|facts| {
        facts.workspaces.get_mut(&ws()).unwrap().teams.get_mut(&team("1")).unwrap().source = source;
    });
    // What refuses a write of these branches while `registration` stands there.
    let write = |sim: &mut Sim, registration: Option<LinkedKey>, names: &[&str]| {
        let generation = sim.state.live_roots().0[&ws()].teams[&team("1")].generation;
        let claim = keepdeck_lifecycle_api::BranchClaim { names: names.iter().map(|name| name.to_string()).collect(), ..Default::default() };
        let ask = sim.next_ask();
        sim.send(Event::BeginRootWrite { ask, workspace: ws(), team: Some(team("1")), folder_id: None, generation, registration, claim });
        if let Some(Answer::Leased { permit }) = sim.answer(ask) {
            sim.send(Event::WriteEnded { permit });
        }
        sim.refusal(ask)
    };
    let branch = |sim: &mut Sim| write(sim, Some(registered()), &["topic"]);
    let nested = |sim: &mut Sim, registration: LinkedKey| {
        let generation = sim.state.live_roots().0[&ws()].teams[&team("1")].generation;
        let ask = sim.next_ask();
        sim.send(Event::BeginNestedWrite {
            ask, workspace: ws(), team: Some(team("1")), folder_id: None, generation, registration: Some(registration),
            relative: "vendor/lib".into(), resolved: None,
        });
        if let Some(Answer::NestedLease { permit, .. }) = sim.answer(ask) {
            sim.send(Event::WriteEnded { permit });
        }
        sim.refusal(ask)
    };
    // The ticket always names the checkout the door finds: `registered`.
    let managed = |sim: &mut Sim| {
        let ask = standalone_from(sim, Some(team("1")), "/old", "/new", "moved");
        sim.answer(ask)
    };
    let (held, leaving) = (Some(Refusal::LocationHeld), Some(Refusal::TargetLeaving));

    for folders in [&[("root", "/a")][..], &[("root", "/a"), ("b", "/b2")], &[("b", "/b2"), ("root", "/a")]] {
        let mut sim = opened(folders);
        found(&mut sim, "/repo/.git");
        assert_eq!(branch(&mut sim), held, "its repository alone names no folder");
        assert_eq!(managed(&mut sim), Some(Answer::refused(Refusal::TargetLeaving)));
        // Its own folder was detached. One that stays does not stand in.
        bind(&mut sim, linked("gone", registered()));
        assert_eq!(branch(&mut sim), held);

        let own = folders.last().unwrap().0;
        bind(&mut sim, linked(own, registered()));
        for other in [Some(again()), None] {
            assert_eq!(write(&mut sim, other.clone(), &["topic"]), leaving);
            assert_eq!(write(&mut sim, other, &[]), leaving, "nor its index");
        }
        assert_eq!(nested(&mut sim, again()), leaving);
        assert_eq!(nested(&mut sim, registered()), None);
        assert_eq!(branch(&mut sim), None);
        found(&mut sim, "/other/.git");
        assert_eq!(branch(&mut sim), held, "another repository is there now");
        found(&mut sim, "/repo/.git");
        bind(&mut sim, linked(own, again()));
        assert_eq!(managed(&mut sim), Some(Answer::refused(Refusal::TargetLeaving)));
        bind(&mut sim, linked(own, registered()));
        assert_eq!(managed(&mut sim), None, "admitted, and waits for the journal");
        // Chosen anew before the write: the admission is asked for again.
        bind(&mut sim, linked(own, again()));
        sim.flush_journals();
        assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::ManageWorktree { .. })));
    }

    // A receipt proves the worktree it made, not a later one at its path.
    let mut sim = Sim::starting(root_facts());
    found(&mut sim, "/repo/.git");
    sim.state.world.workspaces.get_mut(&ws()).unwrap().folders[0].common = Some(Dir::new("/repo/.git"));
    assert_eq!(branch(&mut sim), None);
    assert_eq!(write(&mut sim, Some(again()), &["topic"]), leaving);
    bind(&mut sim, linked("root", again()));
    assert_eq!(write(&mut sim, Some(again()), &["topic"]), None, "the later one was chosen since");
}

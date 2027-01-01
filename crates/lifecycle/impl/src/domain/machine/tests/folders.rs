//! A project owns its board whatever folders it has: none, or several in any
//! order. Only an id or an exact path tells one from another.

use super::*;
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
        ask, workspace: ws(), team: None, folder_id: Some(folder.into()), generation, claim: Default::default(),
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
        workspace: ws(), team: team("n"), site: Site::New { place: None, base: None, source: None }, draft: draft(), members: vec![],
    });
    assert_eq!(sim.refusal(new), Some(Refusal::DirectoryRequired));
    let seated = sim.intent(seat("1"));
    assert_eq!(sim.refusal(seated), None, "its team takes members all the same");
    let whole = Intent::CloseWorkspace { workspace: ws(), consent: Consent::default() };
    assert!(shown(&sim, &whole).folders.iter().all(|folder| folder.path != Dir::new("/repo")));
}

#[test]
fn a_team_outside_the_folders_writes_branches_only_through_the_folder_its_evidence_names() {
    let linked = |folder: &str| Some(crate::domain::command::TeamSource {
        folder_id: folder.into(),
        registration: Some(crate::domain::doors::LinkedKey { checkout: "1:3".into(), admin: "1:4".into() }),
    });
    let found = |sim: &mut Sim, common: &str| {
        sim.state.world.teams.get_mut(&team("1")).unwrap().common = Some(Dir::new(common));
    };
    let bind = |sim: &mut Sim, source| sim.facts(|facts| {
        facts.workspaces.get_mut(&ws()).unwrap().teams.get_mut(&team("1")).unwrap().source = source;
    });
    let admitted = |sim: &mut Sim| {
        let generation = sim.state.live_roots().0[&ws()].teams[&team("1")].generation;
        let claim = keepdeck_lifecycle_api::BranchClaim { names: vec!["topic".into()], ..Default::default() };
        let ask = sim.next_ask();
        sim.send(Event::BeginRootWrite { ask, workspace: ws(), team: Some(team("1")), folder_id: None, generation, claim });
        match sim.answer(ask) {
            Some(Answer::Leased { permit }) => { sim.send(Event::WriteEnded { permit }); true }
            other => { assert_eq!(other, Some(Answer::refused(Refusal::LocationHeld))); false }
        }
    };
    let managed = |sim: &mut Sim| {
        let ask = standalone_from(sim, Some(team("1")), "/old", "/new", "moved");
        sim.answer(ask)
    };

    for folders in [[("root", "/a"), ("b", "/b2")], [("b", "/b2"), ("root", "/a")]] {
        let mut sim = opened(&folders);
        found(&mut sim, "/repo/.git");
        assert!(!admitted(&mut sim), "its repository alone names neither folder");
        assert_eq!(managed(&mut sim), Some(Answer::refused(Refusal::TargetLeaving)));
        bind(&mut sim, linked("gone"));
        assert!(!admitted(&mut sim), "no folder stands in for a detached one");
        bind(&mut sim, linked("b"));
        assert!(admitted(&mut sim));
        found(&mut sim, "/other/.git");
        assert!(!admitted(&mut sim), "another repository is there now");
        found(&mut sim, "/repo/.git");
        assert_eq!(managed(&mut sim), None, "admitted, and waits for the journal");
    }

    let mut sim = opened(&[("root", "/a")]);
    found(&mut sim, "/repo/.git");
    assert!(admitted(&mut sim), "an older team keeps writing in a project of one folder");
    bind(&mut sim, linked("gone"));
    assert!(!admitted(&mut sim));
}

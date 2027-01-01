//! A new worktree of a project with several folders: made from the chosen
//! one's repository, never from the first folder in its place.

use super::*;
use crate::domain::command::{TeamBinding, TeamPlace};
use crate::domain::model::TreeSource;
use crate::domain::world::{ProjectFolder, Team};

pub(super) fn folder(id: &str, path: &str) -> ProjectFolder {
    ProjectFolder { id: id.into(), ..ProjectFolder::legacy(Dir::new(path), Some(Dir::new(&format!("{path}/.git")))) }
}

/// The fixture's project, opened on /repo, with /src/k0 beside it.
pub(super) fn project() -> DeckFacts {
    let mut facts = start_deck();
    facts.workspaces[0].worktree_base = None;
    facts.workspaces[0].folders = Some(vec![folder("root", "/repo"), folder("k0", "/src/k0")]);
    facts
}

fn opened() -> Sim {
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck: project(), load: Load::Loaded, starts: Some(root_facts()) });
    sim.drive();
    sim.log.clear();
    sim.carried.clear();
    sim
}

/// What the disk says of `path` for a repository at `at`.
pub(super) fn plan(op: OpId, at: &str, path: Dir) -> Box<CreationPlan> {
    Box::new(CreationPlan {
        attempt: op.0.to_string(), common: Dir::new(&format!("{at}/.git")), common_id: (1, 20), root_id: (1, 10),
        destination: path, commit: "b".repeat(40), base_ref: None,
    })
}

pub(super) fn shown(sim: &Sim) -> TreeSource {
    let k0 = sim.state.world.workspaces[&ws()].folder(Some("k0")).unwrap();
    queries::tree_source(&sim.state, &ws(), k0, &plan(OpId(0), "/src/k0", Dir::new("/any"))).expect("the folders are confirmed")
}

pub(super) fn review() -> Place {
    Place { path: Dir::new("/src/review"), branch: "review".into() }
}

fn create(source: Option<TreeSource>, place: Option<Place>) -> Intent {
    Intent::CreateTeam { workspace: ws(), team: team("n"), site: Site::New { place, base: None, source }, draft: draft(), members: vec![] }
}

pub(super) fn probing(sim: &Sim) -> (OpId, Dir, Dir) {
    sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Probe { op, repo, path, .. } => Some((op, repo, path)),
        _ => None,
    }).expect("the disk is asked")
}

#[test]
fn a_new_worktree_is_placed_in_the_chosen_repository_or_refused() {
    let mut sim = opened();
    let mut attached = |id: &str, common: &str| {
        let at = TeamAt::Attached { cwd: Dir::new(&format!("/wt/{id}")), branch: Some("review".into()) };
        sim.state.world.teams.insert(team(id), Team { workspace: ws(), at, common: Some(Dir::new(common)) });
    };
    // No receipt says whose checkout it is: the disk did.
    attached("uart", "/repo/.git");
    let suggested = |sim: &Sim, folder| queries::suggest(&sim.state, &ws(), folder, 1).map(|(_, place)| (place.path, place.branch));
    assert_eq!(suggested(&sim, Some("k0")), Some((Dir::new("/src/kd-k0-1"), "kd/k0/1".into())));
    assert_eq!(suggested(&sim, None), None, "no folder is chosen for the person");
    assert!(queries::check(&sim.state, &ws(), Some("root"), &review()).is_some());
    assert_eq!(queries::check(&sim.state, &ws(), Some("k0"), &review()), None);

    let source = shown(&sim);
    let refused = |sim: &mut Sim, intent| {
        let ask = sim.intent(intent);
        assert_eq!(sim.refusal(ask), Some(Refusal::WorkspaceChanged));
        assert!(sim.state.ops.is_empty());
    };
    refused(&mut sim, create(None, None));
    refused(&mut sim, create(Some(TreeSource { instance: "ws-a#0".into(), ..source.clone() }), None));
    refused(&mut sim, create(Some(TreeSource { folder_id: "gone".into(), ..source.clone() }), None));

    let ask = sim.intent(create(Some(source.clone()), Some(review())));
    let (op, repo, path) = probing(&sim);
    assert_eq!(repo, Dir::new("/src/k0"));
    let mut replaced = plan(op, "/src/k0", path.clone());
    replaced.root_id = (1, 11);
    sim.send(Event::Probed { op, path, result: Ok(replaced) });
    assert_eq!(sim.refusal(ask), Some(Refusal::WorkspaceChanged));
    sim.drive();
    assert!(sim.disk.is_empty() && sim.carried.is_empty(), "nothing was written: {:?}", sim.carried);

    let twin = TeamAt::Attached { cwd: Dir::new("/wt/k0-review"), branch: Some("review".into()) };
    sim.state.world.teams.insert(team("twin"), Team { workspace: ws(), at: twin, common: Some(Dir::new("/src/k0/.git")) });
    assert_eq!(queries::check(&sim.state, &ws(), Some("k0"), &review()), Some(queries::PlaceHeld::Team));
    let ask = sim.intent(create(Some(source), Some(review())));
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld), "another checkout of the same repository");
}

#[test]
fn a_worktree_of_a_second_folder_settles_on_it_even_after_a_crash() {
    let mut sim = opened();
    let source = shown(&sim);
    sim.intent(create(Some(source), Some(review())));
    let (op, _, path) = probing(&sim);
    sim.send(Event::Probed { op, path: path.clone(), result: Ok(plan(op, "/src/k0", path)) });
    applied_unsaved(&mut sim);
    sim.save();
    sim.flush_journals();
    let placed = sim.carried.iter().find_map(|cmd| match cmd {
        Cmd::AddTeam { place: TeamPlace::Provisioning { repo, .. }, .. } => repo.clone(),
        _ => None,
    });
    assert_eq!(placed, Some(Dir::new("/src/k0")), "the deck saves the chosen repository");
    let entry = sim.disk[&op].clone();
    sim.send(Event::Created { op, result: Ok(birth()) });
    let receipt = sim.state.receipts.last().unwrap().clone();

    let bound = Some(TeamBinding::Linked {
        folder_id: "k0".into(), path: review().path,
        registration: crate::domain::doors::LinkedKey { checkout: "1:3".into(), admin: "1:4".into() },
    });
    let settled = |sim: &Sim| sim.pending().into_iter().filter_map(|due| match due.cmd {
        Cmd::SettleTeam { target, .. } => Some(target),
        _ => None,
    }).collect::<Vec<_>>();
    assert_eq!(settled(&sim), vec![bound.clone()]);

    // Git answered, and the app ended before the deck heard.
    for (repo, expected) in [("/src/k0", vec![bound]), ("/repo", vec![])] {
        let mut deck = project();
        deck.workspaces[0].teams.push(TeamFacts { common: None, id: team("n"), at: TeamAtFacts::Provisioning {
            repo: Some(Dir::new(repo)), path: review().path, branch: Some(review().branch), base: None,
        } });
        let mut next = Sim::new(vec![entry.clone()]);
        next.state.receipts.push(receipt.clone());
        next.send(Event::Handshake { ask: AskId(1), deck, load: Load::Loaded, starts: None });
        next.send(Event::Verified { op, result: Ok(()) });
        assert_eq!(settled(&next), expected, "the deck names {repo}");
        assert!(!next.owed().iter().any(|effect| matches!(effect, Effect::CreateWorktree { .. })));
    }
}

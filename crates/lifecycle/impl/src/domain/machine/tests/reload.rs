use super::*;
use crate::domain::command::{TeamDestination, TeamSource};

fn activate(sim: &mut Sim, page: u64) -> u64 {
    let ask = sim.next_ask();
    sim.send(Event::ActivatePage { ask, page });
    let Some(Answer::PageActivated { page: active, revision }) = sim.answer(ask) else {
        panic!("activation failed");
    };
    assert_eq!(active, page);
    revision.0
}

#[test]
fn assignment_uuid_on_reload_needs_fresh_facts_and_a_receipt_for_an_unsaved_write() {
    let mut facts = start_facts();
    let mut sim = roster::loaded(facts.clone(), Roster::default(), vec![ASSIGNMENT.into()]);
    let id = sim.pending_matching(|cmd| matches!(cmd, Cmd::IdentifyAssignments { .. }))[0].id;
    sim.send(applied(0, id, 1));
    let base = activate(&mut sim, 1);
    facts.seq += 1;
    facts.deck_rev = Revision(base + 1);
    facts.panes.get_mut(&PaneId(1)).unwrap().assignment_uuid = Some(ASSIGNMENT.into());
    sim.send(Event::Page { page: 1, event: PageEvent::StartFacts { facts: facts.clone() } });
    roster::save(&mut sim, base + 1, &[roster::member(1, ASSIGNMENT)]);
    assert_eq!(sim.state.assignment_uuid(PaneId(1)), None);
    sim.send(answer(1, id, Outcome::Unchanged { revision: Some(facts.deck_rev) }));
    assert_eq!(sim.state.assignment_uuid(PaneId(1)), Some(ASSIGNMENT));
    let base = activate(&mut sim, 2);
    assert_eq!(sim.state.assignment_uuid(PaneId(1)), None);
    facts.seq += 1;
    facts.deck_rev = Revision(base + 1);
    sim.send(Event::Page { page: 2, event: PageEvent::StartFacts { facts } });
    assert_eq!(sim.state.assignment_uuid(PaneId(1)), Some(ASSIGNMENT));
}

fn saved(page: u64, revision: u64) -> Event {
    Event::Page { page, event: PageEvent::DeckSaved { revision: Revision(revision) } }
}

fn answer(page: u64, id: CommandId, outcome: Outcome) -> Event {
    Event::Page { page, event: PageEvent::Answered { id, outcome } }
}

fn applied(page: u64, id: CommandId, revision: u64) -> Event {
    answer(page, id, Outcome::Applied { revision: Some(Revision(revision)) })
}

#[test]
fn an_unsaved_project_edit_rechecks_the_replacement_and_finishes_even_on_conflict() {
    for conflict in [true, false] {
        let mut sim = Sim::starting(root_facts());
        let ask = sim.intent(edit_request(&sim, elsewhere(), model::ProjectPatch { name: Some("new".into()), ..Default::default() }));
        let id = sim.pending_matching(is_project_edit)[0].id;
        sim.send(applied(0, id, 40));
        let base = activate(&mut sim, 1);
        assert!(base >= 40);
        sim.send(saved(0, base + 10));
        assert!(sim.answer(ask).is_none());
        let replay = &sim.pending_matching(is_project_edit)[0];
        assert_eq!(replay.id, id);
        assert!(matches!(replay.cmd, Cmd::ApplyProjectEdit { instance: None, .. }));
        if conflict {
            sim.send(answer(1, id, Outcome::Rejected { why: why("failed") }));
            assert_eq!(sim.refusal(ask), Some(Refusal::Rejected { why: why("failed") }));
            assert_eq!(sim.state.world.projects[&elsewhere()].name, "b");
        } else {
            sim.send(answer(1, id, Outcome::Unchanged { revision: Some(Revision(base + 2)) }));
            sim.send(saved(1, base + 1));
            assert!(sim.answer(ask).is_none());
            sim.send(saved(1, base + 3));
            assert_eq!(sim.accepted_op(ask), id.op);
            assert_eq!(sim.state.world.projects[&elsewhere()].name, "new");
        }
        assert!(!sim.state.ops.contains_key(&id.op));
    }
}

#[test]
fn an_unsaved_conversation_clear_rechecks_the_restored_pane_instead_of_waiting_for_a_receipt() {
    for stale_first in [true, false] {
        let (mut sim, _) = restarting_bound(RestartMode::Fresh);
        let old = sim.steps(1)[0].clone();
        assert!(matches!(old.cmd, Cmd::SetWake {
            edit: WakeEdit::ClearConversation, expected: StartIdle::Ready, conversation: Some(_), ..
        }));
        let mut disk = sim.state.starts.facts.clone().unwrap();
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
        sim.pane_facts(1, |pane| pane.conversation = None);
        // The atomic write failed. The new page hydrates the old conversation
        // and parks it. Neither a late save nor an answer from page A counts.
        let base = activate(&mut sim, 1);
        sim.send(saved(0, base + 10));
        sim.send(applied(0, old.id, base + 10));
        disk.seq += 2;
        disk.deck_rev = Revision(base + 1);
        disk.panes.get_mut(&PaneId(1)).unwrap().idle = StartIdle::Parked;
        let stale = || answer(1, old.id, Outcome::Start { result: StartResult::Stale { seq: disk.seq } });
        if stale_first {
            sim.send(stale());
            assert!(sim.steps(1).iter().all(|due| !is_plan(&due.cmd)));
        }
        sim.send(Event::Page { page: 1, event: PageEvent::StartFacts { facts: disk.clone() } });
        sim.send(saved(1, base + 1));
        if !stale_first {
            sim.send(stale());
        }
        assert!(!sim.state.ops.contains_key(&old.id.op), "the old write is no longer deliverable");
        let next = sim.steps(1);
        assert!(matches!(&next[..], [due] if matches!(due.cmd, Cmd::SetWake {
            expected: StartIdle::Parked, edit: WakeEdit::BeginManual, ..
        })), "validate the current wake marker first: {next:?}");
        sim.send(applied(1, next[0].id, base + 2));
        disk.seq += 1;
        disk.deck_rev = Revision(base + 2);
        disk.panes.get_mut(&PaneId(1)).unwrap().idle = StartIdle::Waking {
            origin: WakeOrigin::Manual, from: Some(WakeFrom::Parked),
        };
        sim.send(Event::Page { page: 1, event: PageEvent::StartFacts { facts: disk.clone() } });
        let clear = sim.steps(1);
        assert!(matches!(&clear[..], [due] if matches!(due.cmd, Cmd::SetWake {
            edit: WakeEdit::ClearConversation, conversation: Some(_), ..
        })), "clear the restored conversation: {clear:?}");
        sim.send(applied(1, clear[0].id, base + 3));
        disk.seq += 1;
        disk.deck_rev = Revision(base + 3);
        disk.panes.get_mut(&PaneId(1)).unwrap().conversation = None;
        sim.send(Event::Page { page: 1, event: PageEvent::StartFacts { facts: disk } });
        assert!(sim.steps(1).iter().all(|due| !is_plan(&due.cmd)));
        sim.send(saved(1, base + 3));
        assert!(!sim.state.ops.contains_key(&clear[0].id.op));
        let probes = sim.steps(1);
        assert!(matches!(&probes[..], [due] if is_probe(&due.cmd)), "{probes:?}");
        sim.send(answer(1, probes[0].id, Outcome::Start {
            result: StartResult::Probed { result: ProbeResult::Present },
        }));
        let plans = sim.steps(1);
        assert!(matches!(&plans[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { .. }, .. })), "{plans:?}");
    }
}

#[test]
fn a_project_removal_waits_for_the_reloaded_deck_to_apply_and_save_it() {
    for answered_before_reload in [false, true] {
        let mut sim = Sim::booted();
        sim.close(close_project());
        sim.drive_leaving(&changes_rows);
        let id = sim.pending_matching(changes_rows)[0].id;
        activate(&mut sim, 1);
        sim.send(saved(1, 80));
        if answered_before_reload {
            sim.send(applied(1, id, 81));
        }
        let base = activate(&mut sim, 2);
        assert_eq!(base, if answered_before_reload { 81 } else { 80 });
        sim.send(applied(1, id, 100));
        sim.send(saved(1, 100));
        sim.send(applied(2, id, 2)); // A counter restarted without the floor.
        sim.send(saved(2, base + 1)); // Hydration alone cannot settle the debt.
        assert!(sim.pending_matching(changes_rows).iter().any(|due| due.id == id));
        sim.send(applied(2, id, base + 2));
        sim.send(saved(1, 100));
        sim.flush_journals();
        assert!(sim.pending_matching(changes_rows).iter().any(|due| due.id == id));
        assert!(sim.state.world.projects.contains_key(&test_project_id()));
        assert!(!sim.pending().iter().any(|due| due.cmd.forgets()));
        assert!(!sim.owed().iter().any(|fx| matches!(fx, Effect::Clean { .. })));
        sim.send(saved(2, base + 2));
        sim.flush_journals();
        assert!(sim.pending_matching(changes_rows).is_empty());
        assert!(sim.pending().iter().any(|due| matches!(due.cmd, Cmd::ReleasePlugins { .. })));
    }
}

#[test]
fn activation_preserves_native_work_and_only_native_answers_settle_it() {
    let mut sim = Sim::booted();
    sim.close(close_project());
    sim.drive_leaving(&|cmd| cmd.owner() == Owner::Boards);
    let id = sim.pending_matching(|cmd| cmd.owner() == Owner::Boards)[0].id;
    activate(&mut sim, 1);
    sim.send(applied(1, id, 100));
    assert!(sim.pending().iter().any(|due| due.id == id));
    sim.send(Event::Answered { id, outcome: Outcome::Applied { revision: None } });
    assert!(!sim.pending().iter().any(|due| due.id == id));
}

#[test]
fn a_repeated_seat_confirms_the_original_members_without_a_second_start() {
    let mut sim = Sim::starting(start_facts());
    activate(&mut sim, 1);
    sim.intent(seat("1"));
    let id = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddPane { .. }))[0].id;
    let seat = |rev| Outcome::Seated {
        revision: Some(Revision(rev)),
        panes: vec![PaneId(4)],
        remote: vec![PaneId(4)],
    };
    sim.send(answer(1, id, seat(81)));
    let run = sim.row(4).unwrap().run;
    assert_eq!(activate(&mut sim, 2), 81);
    sim.send(saved(2, 82));
    assert!(sim.pending().iter().any(|due| due.id == id));
    sim.send(answer(2, id, Outcome::Unchanged { revision: Some(Revision(83)) }));
    let sent = &sim.state.ops[&id.op].sent[id.index as usize];
    assert_eq!(sent.outcome, Some(seat(83)));
    assert_eq!(sim.row(4).unwrap().run, run);
    sim.send(saved(2, 83));
    assert!(!sim.pending().iter().any(|due| due.id == id));
}

#[test]
fn only_the_active_page_can_boot_or_acknowledge_the_same_sequence() {
    for (before_activation, old_first) in [(false, true), (false, false), (true, false)] {
        let mut sim = Sim::new(Vec::new());
        activate(&mut sim, 1);
        for page in [0, 1] {
            let ask = sim.next_ask();
            let mut facts = root_facts();
            facts.seq = 80;
            let event = PageEvent::Handshake { ask, bindings: None, roster: None, candidates: Vec::new(), deck: start_deck(), load: Load::Loaded, starts: Some(facts) };
            sim.send(Event::Page { page, event });
            assert_eq!(sim.state.open(), page == 1);
            if page == 0 {
                assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
            }
        }
        let old = sim.state.live_roots().0[&test_project_id()].folders["root"].generation;
        if before_activation {
            let mut last = root_facts();
            last.seq = 81;
            sim.send(Event::Page { page: 1, event: PageEvent::StartFacts { facts: last } });
        }
        let seq = if before_activation { 82 } else { 81 };
        activate(&mut sim, 2);
        for page in [1, 2, 1 << 53] {
            let ask = sim.next_ask();
            sim.send(Event::ActivatePage { ask, page });
            assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
        }
        let send = |sim: &mut Sim, page, seq| {
            let mut facts = root_facts();
            facts.seq = seq;
            facts.deck_rev = Revision(2);
            if page == 1 {
                facts.projects.clear();
            } else {
                let project = facts.projects.get_mut(&test_project_id()).unwrap();
                project.instance = "ws-a#2".into();
                project.assigned_at = Revision(2);
            }
            sim.send(Event::Page { page, event: PageEvent::StartFacts { facts } });
        };
        if old_first {
            send(&mut sim, 1, seq);
        }
        let waiting = snapshot(&sim.state);
        let starts = waiting.starts.unwrap();
        assert_eq!((waiting.page, starts.page, starts.seq), (2, 1, seq - 1));
        assert!(sim.state.live_roots().0.is_empty());
        send(&mut sim, 2, seq);
        send(&mut sim, 1, seq);
        send(&mut sim, 1, seq + 1);
        let starts = snapshot(&sim.state).starts.unwrap();
        assert_eq!((starts.page, starts.seq), (2, seq));
        let live = &sim.state.live_roots().0[&test_project_id()];
        assert_eq!(live.instance, "ws-a#2");
        assert_eq!(live.folders["root"].assigned_at, 2);
        assert_ne!(live.folders["root"].generation, old);
    }
}

use super::migration::{AmbiguousSession, BindingFacts, MissingBinding, PaneStart, RecordedStart, SessionHistory};

fn legacy_boot(sim: &mut Sim, revision: u64, incomplete: bool, base: &str) -> AskId {
    let mut deck = start_deck();
    deck.projects[0].teams.push(TeamFacts {
        common: None,
        id: team("n"), at: TeamAtFacts::Provisioning {
            repo: Some(Dir::new("/repo")), path: Dir::new("/wt/new"),
            branch: Some("new".into()), base: Some(base.into()),
        },
    });
    deck.projects[0].panes.push(pane_facts(4, "n"));
    let mut facts = root_facts();
    facts.deck_rev = Revision(revision);
    facts.panes.insert(PaneId(4), StartPane { cwd: None, ..start_pane("n", "") });
    for id in [1, 2] {
        facts.panes.get_mut(&PaneId(id)).unwrap().bound = true;
    }
    let bindings = BindingFacts {
        unverified: [team("1"), team("r"), team("n")].into(), registrations: BTreeMap::new(),
        unresolved: None,
        sessions: BTreeMap::from([(PaneId(1), "same".into()), (PaneId(2), "missing".into())]),
        history: Some(SessionHistory {
            records: BTreeMap::from([(test_project_id(), vec![
                RecordedStart { session_id: "same".into(), agent: "cli-b".into(), cwd: "/other".into(), branch: None, team_id: None, bound_at: None },
                RecordedStart { session_id: "same".into(), agent: "cli-a".into(), cwd: "/offline/old".into(), branch: Some("old".into()), team_id: None, bound_at: None },
            ])]),
            garbage: u32::from(incomplete), foreign: 0, ambiguous: vec![],
        }),
    };
    let ask = sim.next_ask();
    let event = PageEvent::Handshake {
        ask, deck, load: Load::Loaded, starts: Some(facts), candidates: vec![],
        bindings: Some(Box::new(bindings)), roster: Some(Roster::default()),
    };
    sim.send(Event::Page { page: sim.state.page, event });
    ask
}

#[test]
fn legacy_bindings_wait_for_the_native_write_on_the_page_that_received_them() {
    for memberships in [false, true] {
        let ticket = Ticket {
            plan: None, birth: None, issue: Some(crate::domain::journal::CreationIssue::Metadata),
            repo: Dir::new("/repo"), path: Dir::new("/wt/new"), branch: "new".into(), base: Some("main".into()),
        };
        let op = OpId(5);
        let entry = Entry {
            op, project: test_project_id(), work: Work::Create { team: team("n"), ticket },
            joined: vec![], commands: vec![], done: vec![],
        };
        let mut sim = Sim::new(vec![entry.clone()]);
        let bad = legacy_boot(&mut sim, 1, false, "other");
        assert_eq!(sim.refusal(bad), Some(Refusal::Changed));
        assert!(snapshot(&sim.state).migration.is_none());
        let lost = legacy_boot(&mut sim, 1, false, "main");
        let plan = snapshot(&sim.state).migration.unwrap();
        assert_eq!(plan.sources, BTreeMap::from([(team("r"), TeamSource { folder_id: "root".into(), registration: None })]));
        assert_eq!(plan.starts[&PaneId(1)], PaneStart::Fixed { cwd: "/offline/old".into(), branch: Some("old".into()) });
        assert_eq!(plan.starts[&PaneId(2)], PaneStart::Team);
        assert_eq!(plan.starts[&PaneId(4)], PaneStart::Pending);
        sim.send(Event::Page { page: 0, event: PageEvent::SameDeck { revision: plan.revision } });
        sim.send(saved(0, 3));
        assert!(sim.owed().is_empty() && sim.answer(lost).is_none());
        let floor = activate(&mut sim, 1);
        assert!(floor >= plan.revision.0);
        let ask = legacy_boot(&mut sim, floor + 1, false, "main");
        let revision = Revision(floor + 2);
        sim.send(saved(0, revision.0));
        assert!(!sim.state.open() && sim.state.ops.is_empty() && sim.answer(ask).is_none());
        let event = if memberships {
            PageEvent::MembershipsSaved { ask: sim.next_ask(), revision, write: MembershipWrite::default() }
        } else {
            PageEvent::DeckSaved { revision }
        };
        sim.send(Event::Page { page: 1, event });
        assert!(matches!(sim.answer(ask), Some(Answer::Booted { .. })));
        assert!(sim.state.open() && snapshot(&sim.state).migration.is_none());
        assert_eq!(sim.state.world.pane_cwd(&PaneId(1)), Some(Dir::new("/offline/old")));
        assert_eq!(sim.state.world.pane_cwd(&PaneId(4)), None);
        sim.drive();
        assert!(sim.state.ops[&op].owed);
        assert_eq!(sim.disk[&op], entry);
        assert!(sim.cleaned.iter().all(|step| matches!(step, Clean::Retain { .. })));
    }
}

/// A deck whose panes have their starts and whose team 1, in a worktree of
/// the project's only folder, was tied to no folder.
fn upgrading(journal: Vec<Entry>, change: impl FnOnce(&mut Sim, &mut DeckFacts, &mut BindingFacts)) -> Sim {
    let mut deck = start_deck();
    let common = Some(Dir::new("/repo/.git"));
    deck.projects[0].folders[0].common = common.clone();
    deck.projects[0].teams[0].common = common;
    let mut bindings = BindingFacts {
        unresolved: Some(BTreeMap::new()), sessions: BTreeMap::new(),
        history: Some(SessionHistory { records: BTreeMap::new(), garbage: 0, foreign: 0, ambiguous: vec![] }),
        unverified: [team("1")].into(), registrations: [(team("1"), registered())].into(),
    };
    let mut sim = Sim::new(journal);
    sim.state.receipts.push(owned(1));
    change(&mut sim, &mut deck, &mut bindings);
    let event = PageEvent::Handshake {
        ask: sim.next_ask(), deck, load: Load::Loaded, starts: Some(root_facts()), candidates: vec![],
        bindings: Some(Box::new(bindings)), roster: Some(Roster::default()),
    };
    sim.send(Event::Page { page: 0, event });
    sim
}

#[test]
fn an_upgrade_ties_a_worktree_to_a_folder_only_by_the_receipt_of_that_very_checkout() {
    let sources = |sim: &Sim| snapshot(&sim.state).migration.map(|plan| plan.sources);
    let proven = TeamSource { folder_id: "root".into(), registration: Some(registered()) };
    let sim = upgrading(vec![], |_, _, _| {});
    assert_eq!(sources(&sim), Some([(team("1"), proven)].into()));
    assert!(!sim.state.open(), "nothing runs before the source is saved");

    let unproven: [fn(&mut Sim, &mut DeckFacts, &mut BindingFacts); 4] = [
        |sim, _, _| sim.state.receipts.clear(),
        |_, _, bindings| bindings.registrations.clear(),
        |_, _, bindings| bindings.registrations.get_mut(&team("1")).unwrap().checkout = "1:9".into(),
        |_, deck, _| deck.projects[0].teams[0].common = Some(Dir::new("/other/.git")),
    ];
    for (at, change) in unproven.into_iter().enumerate() {
        let sim = upgrading(vec![], change);
        assert_eq!(sources(&sim), None, "{at}");
        assert_eq!(sim.state.world.team_cwd(&team("1")), Some(owned(1).ticket.path), "{at}: it stays where it was");
    }

    // The move compares the saved target with the one it began from.
    let Ticket { path, branch, .. } = owned(1).ticket;
    let from = TeamDestination { cwd: path, branch: Some(branch), source: None };
    let work = Work::MoveTeam { team: team("1"), ticket: owned(2).ticket, from, stop: None };
    let entry = Entry { op: OpId(5), project: test_project_id(), work, joined: vec![], commands: vec![], done: vec![] };
    assert_eq!(sources(&upgrading(vec![entry], |_, _, _| {})), None);
}

#[test]
fn a_creation_saved_without_its_repository_keeps_its_place_and_takes_none_from_the_ticket() {
    let ticket = Ticket { birth: None, ..owned(2).ticket };
    let work = Work::Create { team: team("n"), ticket: ticket.clone() };
    let entry = Entry { op: OpId(5), project: test_project_id(), work, joined: vec![], commands: vec![], done: vec![] };
    let mut sim = upgrading(vec![entry.clone()], |_, deck, bindings| {
        bindings.unresolved = None;
        let at = TeamAtFacts::Provisioning { repo: None, path: ticket.path.clone(), branch: Some(ticket.branch.clone()), base: None };
        deck.projects[0].teams.push(TeamFacts { common: None, id: team("n"), at });
    });
    let plan = snapshot(&sim.state).migration.expect("the rest of the deck still upgrades");
    sim.send(saved(0, plan.revision.0));
    sim.drive();
    assert!(sim.state.open());
    assert!(matches!(&sim.state.world.teams[&team("n")].at, TeamAt::Unplaced { path, .. } if path.as_ref() == Some(&ticket.path)));
    assert!(sim.state.ops[&entry.op].owed);
    assert_eq!(sim.disk[&entry.op], entry);
}

#[test]
fn incomplete_history_keeps_other_projects_open_without_replaying_removals_or_starting_the_pane() {
    let entry = Entry {
        op: OpId(5), project: test_project_id(),
        work: Work::RemoveUnheld { folder_id: None, selection: Some("selected".into()), path: Dir::new("/offline/old"), tag: None, repo: Some(Dir::new("/repo")), discard: true },
        joined: vec![], commands: vec![], done: vec![],
    };
    let mut sim = Sim::new(vec![entry.clone()]);
    let ask = legacy_boot(&mut sim, 1, true, "main");
    let migration = snapshot(&sim.state).migration.unwrap();
    assert_eq!(migration.starts[&PaneId(1)], PaneStart::Unresolved);
    assert_eq!(migration.starts[&PaneId(2)], PaneStart::Unresolved);
    sim.send(saved(0, 2));
    assert!(matches!(sim.answer(ask), Some(Answer::Booted { .. })));
    assert!(sim.state.open());
    let mut facts = sim.state.starts.facts.clone().unwrap();
    on_screen(&mut facts);
    facts.seq += 1;
    facts.deck_rev = Revision(2);
    sim.send(Event::Page { page: 0, event: PageEvent::StartFacts { facts } });
    assert_eq!(start::decide(&sim.state, PaneId(1)).cause, start::Cause::Placement);
    sim.intent(edit_request(&sim, elsewhere(), model::ProjectPatch { name: Some("New".into()), ..Default::default() }));
    assert_eq!(sim.pending_matching(is_project_edit).len(), 1);
    assert!(queries::suggest(&sim.state, &test_project_id(), "root", 1).is_none());
    assert!(!queries::claims(&sim.state, &Dir::new("/other")).is_empty());
    let removal = sim.intent(Intent::RemoveUnheld { folder_id: "root".into(), selection: Some("selected".into()), project: elsewhere(), path: Dir::new("/other"), tag: None, discard: true });
    assert_eq!(sim.refusal(removal), Some(Refusal::LocationHeld));
    assert!(sim.state.ops[&entry.op].owed);
    assert_eq!(sim.disk[&entry.op], entry);
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::Clean { .. } | Effect::RemoveJournal { .. })));
}

fn same_id_on_two_agents() -> StartFacts {
    let mut facts = root_facts();
    for (id, agent) in [(1, "cli-a"), (2, "cli-b")] {
        let pane = facts.panes.get_mut(&PaneId(id)).unwrap();
        pane.agent = agent.into();
        pane.bound = true;
        pane.conversation = Some(model::SessionKey { agent: agent.into(), session: "same".into() });
    }
    facts
}

#[test]
fn closing_the_pane_that_disproved_a_binding_cannot_authorize_a_cross_folder_resume() {
    let mut sim = Sim::new(Vec::new());
    let mut deck = start_deck();
    deck.projects[0].panes[0].start = Some(Dir::new("/old"));
    let mut starts = root_facts();
    starts.panes.insert(PaneId(1), StartPane {
        bound: true, conversation: Some(conversation()), ..start_pane("1", "/old")
    });
    let row = RecordedStart {
        agent: "cli-a".into(), session_id: "s-1".into(), cwd: "/old".into(), branch: None,
        team_id: Some(team("r")), bound_at: Some("first".into()),
    };
    let bindings = BindingFacts {
        unverified: BTreeSet::new(), registrations: BTreeMap::new(),
        sessions: BTreeMap::from([(PaneId(1), "s-1".into())]), unresolved: Some(BTreeMap::new()),
        history: Some(SessionHistory {
            records: BTreeMap::from([(test_project_id(), vec![row.clone()])]), garbage: 0, foreign: 0, ambiguous: vec![],
        }),
    };
    let event = PageEvent::Handshake {
        ask: sim.next_ask(), deck, load: Load::Loaded, starts: Some(starts),
        bindings: Some(Box::new(bindings)), candidates: vec![], roster: None,
    };
    sim.send(Event::Page { page: 0, event });
    sim.drive();
    let close = sim.close(close_agent(1));
    sim.drive();
    sim.accepted_op(close);
    sim.facts(|facts| { facts.panes.remove(&PaneId(1)); });

    let resume = |record| Intent::Continue {
        project: test_project_id(), source: conversation(), how: Continuation::Resume, member: draft(),
        landing: Landing::History { team: team("r"), read: Box::new(history::ResumeRead {
            project: test_project_id(), instance: "ws-a#1".into(), cwd: "/old".into(), records: vec![record],
            supports_resume: true, busy_outside: false, dir_present: true,
        }) },
    };
    let denied = sim.intent(resume(row.clone()));
    assert_eq!(sim.refusal(denied), Some(Refusal::Changed));
    let accepted = sim.intent(resume(RecordedStart { bound_at: Some("next".into()), ..row }));
    sim.drive();
    sim.accepted_op(accepted);
}

#[test]
fn ambiguous_old_events_hold_both_agents_until_a_complete_cold_read_repairs_only_their_starts() {
    let record = |agent: &str, cwd: &str| RecordedStart {
        agent: agent.into(), session_id: "same".into(), cwd: cwd.into(), branch: None, team_id: None, bound_at: None,
    };
    let facts = same_id_on_two_agents();
    let mut history = SessionHistory {
        records: BTreeMap::from([(test_project_id(), vec![record("cli-a", "/first"), record("cli-b", "/second")])]),
        garbage: 0, foreign: 0, ambiguous: vec![AmbiguousSession { project_id: test_project_id(), session_id: "same".into() }],
    };
    let open = |history| {
        let mut sim = Sim::new(Vec::new());
        let bindings = BindingFacts {
            unverified: BTreeSet::new(), registrations: BTreeMap::new(),
            sessions: BTreeMap::from([(PaneId(1), "same".into()), (PaneId(2), "same".into())]),
            unresolved: Some(BTreeMap::from([
                (PaneId(1), record("cli-a", "/original/")), (PaneId(2), record("cli-b", "/original/")),
            ])),
            history: Some(history),
        };
        let event = PageEvent::Handshake {
            ask: sim.next_ask(), deck: start_deck(), load: Load::Loaded, starts: Some(facts.clone()),
            bindings: Some(Box::new(bindings)), candidates: vec![], roster: None,
        };
        sim.send(Event::Page { page: 0, event });
        sim
    };
    let sim = open(history.clone());
    assert!(sim.state.open() && snapshot(&sim.state).migration.is_none());
    for id in [1, 2] {
        assert_eq!(start::decide(&sim.state, PaneId(id)).cause, start::Cause::Placement);
    }
    assert!(snapshot(&sim.state).missing_bindings.is_none());
    history.ambiguous.clear();
    history.records.get_mut(&test_project_id()).unwrap().pop();
    let mut sim = open(history);
    let plan = snapshot(&sim.state).migration.unwrap();
    assert_eq!(plan.starts, BTreeMap::from([
        (PaneId(1), PaneStart::Fixed { cwd: "/first".into(), branch: None }),
        (PaneId(2), PaneStart::Fixed { cwd: "/original/".into(), branch: None }),
    ]));
    assert!(!sim.state.open());
    assert!(snapshot(&sim.state).missing_bindings.is_none());
    sim.send(saved(0, plan.revision.0));
    assert!(sim.state.open());
    assert_eq!(snapshot(&sim.state).missing_bindings, Some(vec![MissingBinding {
        project: test_project_id(), pane: PaneId(2), conversation: model::SessionKey { agent: "cli-b".into(), session: "same".into() },
    }]));
}

#[test]
fn an_incomplete_read_keeps_the_only_copy_of_a_fixed_session_on_its_pane() {
    // A torn append after migration, or a legacy event elsewhere preventing
    // the missing binding from being written on the first opening itself.
    for legacy in [false, true] {
        let mut deck = start_deck();
        let mut facts = same_id_on_two_agents();
        facts.panes.get_mut(&PaneId(2)).unwrap().idle = StartIdle::Parked;
        if !legacy {
            for pane in &mut deck.projects[0].panes {
                pane.start = facts.panes[&pane.id].cwd.clone();
            }
        }
        let bindings = BindingFacts {
            unverified: BTreeSet::new(), registrations: BTreeMap::new(),
            sessions: BTreeMap::from([(PaneId(1), "same".into()), (PaneId(2), "same".into())]),
            unresolved: (!legacy).then(BTreeMap::new),
            history: Some(SessionHistory {
                records: BTreeMap::from([(test_project_id(), vec![RecordedStart {
                    agent: "cli-b".into(), session_id: "same".into(), cwd: "/wt/kd-app-1".into(), branch: None, team_id: None, bound_at: None,
                }])]),
                garbage: u32::from(!legacy), foreign: 0,
                ambiguous: if legacy { vec![AmbiguousSession { project_id: elsewhere(), session_id: "other".into() }] } else { vec![] },
            }),
        };
        let mut sim = Sim::new(Vec::new());
        let event = PageEvent::Handshake {
            ask: sim.next_ask(), deck, load: Load::Loaded, starts: Some(facts),
            bindings: Some(Box::new(bindings)), candidates: vec![], roster: None,
        };
        sim.send(Event::Page { page: 0, event });
        if legacy {
            sim.send(saved(0, 1));
        }
        assert!(sim.state.open());
        assert!(snapshot(&sim.state).missing_bindings.is_none());
        assert_eq!(sim.state.world.pane_cwd(&PaneId(1)), Some(Dir::new("/wt/kd-app-1")));
        for intent in [close_agent(1), disband("1", Consent::default()), close_project(), wake(1), relocate(1), assign(None)] {
            let ask = sim.intent(intent);
            assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld));
        }
        assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Stopped));
        assert_eq!(snapshot(&sim.state).starts.unwrap().teams[&team("1")].resume.take, [PaneId(2)]);
        let ask = sim.close(close_agent(2));
        sim.flush_journals();
        sim.accepted_op(ask);
    }
}

/// The agreed checkout goes in the launch after a crash, whether or not the
/// deck was already saved without the project: the project's own sessions
/// there do not hold it, and another project's do.
#[test]
fn a_restored_project_close_is_held_by_another_projects_history_but_not_by_its_own() {
    let tree = Dir::new("/wt/kd-app-1");
    let record = || RecordedStart {
        agent: "cli-a".into(), session_id: "s-1".into(), cwd: tree.as_str().into(), branch: None, team_id: Some(team("1")), bound_at: None,
    };
    for (gone, shared) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut deck = start_deck();
        let mut starts = root_facts();
        let mut removals = vec![];
        let mut commands = vec![];
        if gone {
            deck.projects.remove(0);
            starts.projects.remove(&test_project_id());
            starts.panes.clear();
            removals.push(crate::domain::journal::Removal {
                repo: Dir::new("/repo"), path: tree.clone(), branches: vec!["kd/app/1".into()], owner: Some(Box::new(owned(1))),
                observations: BTreeMap::from([("kd/app/1".into(), BRANCH_OBSERVATION.into())]),
            });
            commands.push(crate::domain::journal::Sent {
                command: crate::domain::command::Command { id: CommandId { op: OpId(7), index: 0 }, cmd: Cmd::RemoveProject { project: test_project_id() } },
                settled: true, rejected: None,
            });
        }
        let close = Entry {
            op: OpId(7), project: test_project_id(), joined: vec![], commands, done: vec![],
            work: Work::Close {
                progress: Default::default(),
                target: Target::Project, teams: vec![team("1"), team("r")], panes: vec![PaneId(1), PaneId(2), PaneId(3)],
                consent: consent_for_team_1(), removals, space: Some(Dir::new("/repo/.git")),
            },
        };
        let mut records = BTreeMap::from([(test_project_id(), vec![record()])]);
        if shared {
            records.insert(elsewhere(), vec![record()]);
        }
        let mut sim = Sim::new(vec![close]);
        sim.state.receipts.push(owned(1));
        let bindings = BindingFacts {
            unverified: BTreeSet::new(), registrations: BTreeMap::new(),
            sessions: BTreeMap::new(), unresolved: Some(BTreeMap::new()),
            history: Some(SessionHistory { records, garbage: 0, foreign: 0, ambiguous: vec![] }),
        };
        let event = PageEvent::Handshake {
            ask: sim.next_ask(), deck, load: Load::Loaded, starts: Some(starts),
            bindings: Some(Box::new(bindings)), candidates: vec![], roster: None,
        };
        sim.send(Event::Page { page: 0, event });
        sim.drive();
        assert!(!sim.state.world.projects.contains_key(&test_project_id()), "gone {gone}, shared {shared}");
        let removed = sim.cleaned.iter().find_map(|how| match how {
            Clean::Checkout { ticket, protected } if ticket.path == tree => Some(protected),
            _ => None,
        });
        let branch = sim.cleaned.iter().any(|how| matches!(how, Clean::BranchAt { .. }));
        assert_eq!((removed.is_some(), branch), (!shared, !shared), "gone {gone}, shared {shared}: {:?}", sim.cleaned);
        assert!(removed.is_none_or(|protected| !protected.paths.contains(&tree)), "Git's own check would refuse it");
        assert_eq!(sim.disk.contains_key(&OpId(7)), shared, "gone {gone}, shared {shared}");
    }
}

#[test]
fn folder_usage_keeps_the_leads_original_start_after_close_and_reload() {
    use crate::domain::doors::{Observations, Selected};
    use crate::domain::world::GitIdentity;
    use queries::{folder_usage, FolderUsage, FolderUsageFacts, FolderUser};

    let mut deck = start_deck();
    let project = &mut deck.projects[0];
    project.folders = ["kernel", "k0", "notes"].map(|id| plain(id, &format!("/{id}"), None)).to_vec();
    project.teams.truncate(1);
    project.teams[0].at = TeamAtFacts::Attached { cwd: Dir::new("/k0"), branch: None };
    project.panes.truncate(2);
    project.panes[0].start = Some(Dir::new("/kernel"));
    project.panes[1].start = Some(Dir::new("/k0"));
    let mut starts = start_facts();
    starts.panes = BTreeMap::from([
        (PaneId(1), StartPane { bound: true, conversation: Some(conversation()), ..start_pane("1", "/kernel") }),
        (PaneId(2), start_pane("1", "/k0")),
    ]);
    let record = |agent: &str, cwd: &str| RecordedStart {
        agent: agent.into(), session_id: "s-1".into(), cwd: cwd.into(), branch: Some("review".into()), team_id: None, bound_at: None,
    };
    let mut history = SessionHistory {
        records: BTreeMap::from([
            (test_project_id(), vec![record("cli-a", "/kernel"), record("audit", "/notes")]),
            (elsewhere(), vec![record("cli-a", "/notes")]),
        ]),
        garbage: 0, foreign: 0, ambiguous: vec![],
    };
    let open = |deck: &DeckFacts, starts: &StartFacts, history: &SessionHistory| {
        let mut sim = Sim::new(Vec::new());
        let bindings = BindingFacts {
            unverified: BTreeSet::new(), registrations: BTreeMap::new(),
            sessions: starts.panes.iter().filter_map(|(&id, p)| Some((id, p.conversation.as_ref()?.session.clone()))).collect(),
            unresolved: Some(BTreeMap::new()), history: Some(history.clone()),
        };
        let event = PageEvent::Handshake {
            ask: sim.next_ask(), deck: deck.clone(), load: Load::Loaded, starts: Some(starts.clone()),
            bindings: Some(Box::new(bindings)), candidates: vec![], roster: None,
        };
        sim.send(Event::Page { page: 0, event });
        sim.drive();
        sim
    };
    let read = |sim: &Sim, id: &str, history: &SessionHistory, linked: &str| {
        let path = Dir::new(&format!("/{id}"));
        let selected = Selected {
            path: path.clone(), resolved: path.clone(), key: (1, 2), id: "unused".into(), identity: None, linked: false,
            git: (id != "notes").then(|| GitIdentity { root: path, common: Dir::new(&format!("/{id}/.git")), identity: None }),
        };
        folder_usage(&sim.state, &test_project_id(), id, None, FolderUsageFacts {
            inspection: Some(&Observations { selected: vec![selected], linked: vec![Dir::new(linked)], ..Default::default() }),
            history: Some(history), supports_resume: &BTreeMap::from([("audit".into(), false)]),
            resolved: &BTreeMap::from([
                (Dir::new("/kernel"), Dir::new("/kernel")), (Dir::new("/k0"), Dir::new("/k0")),
                (Dir::new("/alias"), Dir::new("/trees/review")),
            ]),
        })
    };
    let mut sim = open(&deck, &starts, &history);
    let kernel = |sim: &Sim, history: &SessionHistory| read(sim, "kernel", history, "/trees/review");
    assert_eq!(kernel(&sim, &history), FolderUsage::InUse { users: vec![FolderUser::Pane {
        pane: PaneId(1), team: team("1"), path: Dir::new("/kernel"), conversation: Some(conversation()),
    }] });
    let close = sim.close(close_agent(1));
    sim.drive();
    sim.accepted_op(close);
    let lead = FolderUser::Session { conversation: conversation(), path: Dir::new("/kernel") };
    assert_eq!(kernel(&sim, &history), FolderUsage::InUse { users: vec![lead.clone()] });

    // Same session id in another agent's store, bound after the first read.
    history.records.get_mut(&test_project_id()).unwrap().push(record("cli-b", "/alias"));
    let users = vec![lead, FolderUser::Session {
        conversation: SessionKey { agent: "cli-b".into(), session: "s-1".into() }, path: Dir::new("/alias"),
    }];
    assert_eq!(kernel(&sim, &history), FolderUsage::InUse { users: users.clone() });
    deck.projects[0].panes.remove(0);
    starts.panes.remove(&PaneId(1));
    deck.projects[0].archived = true;
    let sim = open(&deck, &starts, &history);
    assert_eq!(kernel(&sim, &history), FolderUsage::InUse { users: users.clone() });
    assert!(matches!(read(&sim, "k0", &history, "/other/review"), FolderUsage::InUse { users }
        if matches!(users.as_slice(), [FolderUser::Team { .. }, FolderUser::Pane { pane: PaneId(2), .. }])));
    assert_eq!(read(&sim, "notes", &history, "/trees/review"), FolderUsage::Free);
    assert_eq!(read(&sim, "notes", &history, "/notes"), FolderUsage::Unknown { users: vec![] });
    history.ambiguous.push(AmbiguousSession { project_id: test_project_id(), session_id: "s-1".into() });
    assert_eq!(kernel(&sim, &history), FolderUsage::Unknown { users });
    assert_eq!(read(&sim, "notes", &history, "/trees/review"), FolderUsage::Unknown { users: vec![] });
}

#[test]
fn change_folder_preserves_closed_starts_and_refuses_a_lost_or_replaced_checkout() {
    use crate::domain::doors::{LinkedIdentity, Observations, Selected};
    use crate::domain::world::GitIdentity;
    use queries::{FolderChange, FolderChangeAction, FolderUsage, FolderUsageDisk, FolderUsageRead, FolderUser};

    let mut sim = Sim::starting(root_facts());
    let git = |path: &str| GitIdentity {
        root: Dir::new(path), common: Dir::new(&format!("{path}/.git")), identity: Some("common".into()),
    };
    let folder = &mut sim.state.world.projects.get_mut(&elsewhere()).unwrap().folders[0];
    folder.identity = Some("original".into());
    folder.git_identity = Some(git("/b"));
    let from = folder.clone();
    let mut read = FolderUsageRead {
        page: 0, seq: sim.state.starts.facts.as_ref().unwrap().seq, project: elsewhere(),
        instance: "ws-b#1".into(), folder_id: from.id.clone(), journal_lines: Some(0),
        history: SessionHistory { records: BTreeMap::new(), garbage: 0, foreign: 0, ambiguous: vec![] },
        supports_resume: BTreeMap::new(),
    };
    let observed = |path: &str, identity: &str| Observations {
        selected: vec![Selected {
            path: Dir::new(path), resolved: Dir::new(path), key: (2, 1), id: "fresh".into(),
            identity: Some(identity.into()), git: Some(git(path)), linked: false,
        }],
        bases: vec![Dir::new("/wt")], ..Default::default()
    };
    let mut disk = FolderUsageDisk {
        inspection: Some(observed("/b", "original")), resolved: BTreeMap::new(), journal_confirmed: true,
        missing: BTreeMap::new(),
    };
    let preview = |sim: &Sim, read: &FolderUsageRead, disk: &FolderUsageDisk, candidate: Observations| {
        read.change_check(&sim.state, from.clone(), candidate.selected[0].path.as_str().into())?
            .answer(&sim.state, disk, Ok(candidate), &BTreeMap::new())
    };
    let other = observed("/other", "different");
    assert_eq!(preview(&sim, &read, &disk, observed("/b", "original")), Ok(FolderChange::Same));
    let Ok(FolderChange::Plan { plan }) = preview(&sim, &read, &disk, other.clone()) else { panic!("free") };
    assert_eq!(plan.action, FolderChangeAction::Replace);
    assert_ne!(plan.selected.id, from.id);
    disk.journal_confirmed = false;
    assert!(matches!(preview(&sim, &read, &disk, other.clone()), Ok(FolderChange::UsageUnknown { .. })));
    disk.journal_confirmed = true;
    read.history.records.insert(elsewhere(), vec![RecordedStart {
        agent: "cli".into(), session_id: "s".into(), cwd: "/b".into(), branch: None, team_id: None, bound_at: None,
    }]);
    let Ok(FolderChange::Plan { plan }) = preview(&sim, &read, &disk, other) else { panic!("occupied") };
    assert_eq!(plan.action, FolderChangeAction::Add);
    assert!(matches!(plan.users.as_slice(), [FolderUser::Session { .. }]));

    disk.inspection = None;
    let mut receipt = owned(2);
    receipt.project = elsewhere();
    // The creation still names the checkout before its first move.
    // The planned root id is the one now observed at /moved.
    receipt.ticket.repo = Dir::new("/original");
    let plan = receipt.ticket.plan.as_mut().unwrap();
    plan.common = Dir::new("/original/.git");
    plan.root_id = (2, 1);
    let destination = receipt.ticket.path.clone();
    let birth = receipt.ticket.birth.as_mut().unwrap();
    birth.checkout.created = Some((1, 0));
    birth.admin.created = Some((2, 0));
    let id = LinkedIdentity { checkout: birth.checkout.clone(), admin: birth.admin.clone() };
    sim.state.receipts.push(receipt);
    let mut moved = observed("/moved", "original");
    assert!(preview(&sim, &read, &disk, moved.clone()).is_err());
    moved.linked.push(destination.clone());
    moved.linked_ids.insert(destination.clone(), id);
    let child = plain("kernel", "/b/kernel", None);
    sim.state.world.projects.get_mut(&elsewhere()).unwrap().folders.push(child.clone());
    read.history.records.get_mut(&elsewhere()).unwrap()[0].cwd = child.path.as_str().into();
    let Ok(FolderChange::Plan { plan }) = preview(&sim, &read, &disk, moved.clone()) else { panic!("verified move") };
    assert_eq!(plan.action, FolderChangeAction::Relink);
    assert_eq!(plan.selected.id, from.id);
    assert!(matches!(plan.users.as_slice(), [FolderUser::Session { path, .. }] if path == &child.path));
    // The old path now resolves to an unrelated checkout. Only the original
    // conversation follows this binding, even if a different team resumes it.
    let mut restarted = Sim::starting(root_facts());
    let project = restarted.state.world.projects.get_mut(&elsewhere()).unwrap();
    project.folders = vec![plan.selected, child.clone()];
    let mut current = disk.clone();
    current.resolved.insert(child.path.clone(), child.path.clone());
    // The parent's proof cannot cancel a nested repository's own match.
    let mut nested = read.clone();
    nested.folder_id = child.id;
    current.inspection = Some(observed(child.path.as_str(), "kernel"));
    assert_eq!(nested.answer(&restarted.state, &current), FolderUsage::InUse { users: plan.users.clone() });
    current.inspection = Some(moved.clone());
    let mut resumed = read.clone();
    let record = &mut resumed.history.records.get_mut(&elsewhere()).unwrap()[0];
    record.team_id = Some(team("other"));
    record.bound_at = Some("later".into());
    assert_eq!(resumed.answer(&restarted.state, &current), FolderUsage::InUse { users: plan.users });
    resumed.history.records.get_mut(&elsewhere()).unwrap()[0].agent = "another".into();
    assert_eq!(resumed.answer(&restarted.state, &current), FolderUsage::Free);
    current.journal_confirmed = false;
    assert!(matches!(resumed.answer(&restarted.state, &current), FolderUsage::Unknown { .. }));

    moved.linked_ids.get_mut(&destination).unwrap().admin.inode += 1;
    assert!(preview(&sim, &read, &disk, moved).is_err());

    // An external checkout used only by a closed session has no receipt.
    // Its gitfile still names this repository after Git loses the admin dir.
    sim.state.receipts.clear();
    read.history.records.get_mut(&elsewhere()).unwrap()[0].cwd = destination.as_str().into();
    disk.resolved.insert(destination.clone(), destination.clone());
    let links = BTreeMap::from([(destination, git("/moved").common)]);
    let check = read.change_check(&sim.state, from.clone(), "/moved".into()).unwrap();
    assert_eq!(
        check.answer(&sim.state, &disk, Ok(observed("/moved", "original")), &links),
        Err(Refusal::FolderUnavailable { path: "/moved".into() }),
    );
    let pending = read.change_check(&sim.state, from, "/other".into()).unwrap();
    sim.facts(|_| {});
    assert_eq!(
        pending.answer(&sim.state, &disk, Ok(observed("/other", "different")), &links),
        Err(Refusal::ProjectChanged),
    );
}

#[test]
fn relinking_a_folder_withdraws_only_the_teams_verified_in_it_until_saved() {
    use crate::domain::doors::{Observations, Selected};
    use queries::{FolderChange, FolderChangeDisk, FolderUsageDisk, FolderUsageRead};

    let mut deck = start_deck();
    let mut from = plain("second", "/old", None);
    from.identity = Some("same".into());
    deck.projects[1].folders = vec![plain("root", "/b", None), from.clone()];
    let mut facts = root_facts();
    let verified = crate::domain::command::TeamSource { folder_id: from.id.clone(), registration: None };
    for (id, source) in [(team("main"), Some(verified)), (team("legacy"), None)] {
        deck.projects[1].teams.push(TeamFacts {
            common: None,
            id: id.clone(), at: TeamAtFacts::Attached { cwd: from.path.clone(), branch: None },
        });
        facts.projects.get_mut(&elsewhere()).unwrap().teams.insert(id, start::StartDirectory {
            cwd: "/old".into(), assigned_at: Revision(0), source,
        });
    }
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(facts) });
    sim.drive();
    let read = FolderUsageRead {
        page: 0, seq: sim.state.starts.facts.as_ref().unwrap().seq, project: elsewhere(),
        instance: "ws-b#1".into(), folder_id: from.id.clone(), journal_lines: Some(0),
        history: SessionHistory { records: BTreeMap::new(), garbage: 0, foreign: 0, ambiguous: vec![] },
        supports_resume: BTreeMap::new(),
    };
    let disk = FolderChangeDisk {
        usage: FolderUsageDisk { inspection: None, resolved: BTreeMap::new(), missing: BTreeMap::new(), journal_confirmed: true },
        candidate: Ok(Observations {
            selected: vec![Selected {
                path: Dir::new("/new"), resolved: Dir::new("/new"), key: (2, 1),
                id: "inspection".into(), identity: from.identity.clone(), git: None, linked: false,
            }],
            bases: vec![Dir::new("/wt")], ..Default::default()
        }),
        worktree_links: BTreeMap::new(),
    };
    let check = read.change_check(&sim.state, from.clone(), "/new".into()).unwrap();
    let FolderChange::Plan { mut plan } = check.answer(&sim.state, &disk.usage, disk.candidate.clone(), &disk.worktree_links).unwrap()
        else { panic!("verified move") };
    plan.selected.id = "from-page".into();
    let intent = Intent::ChangeFolder { plan };
    let before = sim.state.live_roots().0[&elsewhere()].clone();
    let generation = before.teams[&team("main")].generation;
    let write = sim.next_ask();
    sim.send(Event::BeginRootWrite { ask: write, project: elsewhere(), team: Some(team("main")), folder_id: None, generation, registration: None, claim: Default::default() });
    let Some(Answer::Leased { permit }) = sim.answer(write) else { panic!("writer") };
    let busy = sim.intent(intent.clone());
    assert_eq!(sim.refusal(busy), Some(Refusal::Busy));
    sim.send(Event::WriteEnded { permit });

    let change = sim.intent(intent);
    let held = &sim.state.live_roots().0[&elsewhere()];
    assert_eq!(held.folders, before.folders);
    assert_eq!(held.teams[&team("legacy")], before.teams[&team("legacy")]);
    assert!(!held.teams.contains_key(&team("main")));
    let id = sim.pending().pop().unwrap().id;
    let grant = sim.next_ask();
    sim.send(Event::BeginChange { ask: grant, id, read: Box::new(read), disk: Box::new(disk) });
    sim.apply(|_| true);
    sim.facts(|facts| facts.projects.get_mut(&elsewhere()).unwrap().teams.get_mut(&team("main")).unwrap().cwd = "/new".into());
    assert!(!sim.state.live_roots().0[&elsewhere()].teams.contains_key(&team("main")));
    assert_eq!(sim.state.world.team_cwd(&team("main")), Some(from.path.clone()));
    sim.save();
    sim.accepted_op(change);
    let folder = &sim.state.world.projects[&elsewhere()].folders[1];
    assert_eq!(folder.id, from.id);
    assert_eq!(folder.path, Dir::new("/new"));
    assert_eq!(sim.state.world.team_cwd(&team("legacy")), Some(from.path));
    let live = &sim.state.live_roots().0[&elsewhere()].teams[&team("main")];
    assert_eq!(live.cwd, "/new");
    assert_ne!(live.generation, generation);
}

use super::*;

pub(super) fn loaded(facts: StartFacts, roster: Roster, candidates: Vec<String>) -> Sim {
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    let event = PageEvent::Handshake {
        bindings: None,
        ask,
        deck: start_deck(),
        load: Load::Loaded,
        starts: Some(facts),
        candidates,
        roster: Some(roster),
    };
    sim.send(Event::Page { page: 0, event });
    sim
}

pub(super) fn member(id: u64, uuid: &str) -> SavedSeat {
    SavedSeat {
        pane: PaneId(id),
        project: test_project_id(),
        team: team("1"),
        uuid: Some(uuid.into()),
    }
}

pub(super) fn save(sim: &mut Sim, revision: u64, rows: &[SavedSeat]) {
    let revision = Revision(revision);
    let Some(write) = sim.state.prepare_memberships(rows) else {
        sim.send(Event::Page {
            page: sim.state.page,
            event: PageEvent::DeckSaved { revision },
        });
        return;
    };
    let ask = sim.next_ask();
    let event = PageEvent::MembershipsSaved {
        ask,
        revision,
        write,
    };
    sim.send(Event::Page {
        page: sim.state.page,
        event,
    });
}

fn with_owner() -> StartFacts {
    let mut facts = start_facts();
    let owner = facts.panes.get_mut(&PaneId(1)).unwrap();
    owner.assignment_uuid = Some(ASSIGNMENT.into());
    owner.idle = StartIdle::Parked;
    facts
}

#[test]
fn roster_remembers_an_ambiguous_boot_even_when_the_extra_copy_disappears() {
    let facts = with_owner();
    let deck = start_deck();
    let first = Roster::restore(None, &deck, Some(&facts), Load::Loaded, true);
    let mut corrupt = facts.clone();
    corrupt.panes.get_mut(&PaneId(2)).unwrap().assignment_uuid = Some(ASSIGNMENT.into());
    let denied = Roster::restore(Some(first), &deck, Some(&corrupt), Load::Loaded, true);
    let next = Roster::restore(Some(denied), &deck, Some(&facts), Load::Loaded, true);
    let sim = loaded(facts, next, vec![]);
    assert_eq!(sim.state.assignment_uuid(PaneId(1)), None);
}

#[test]
fn roster_rejects_a_restored_deck_after_retirement_but_retains_an_archived_seat() {
    let facts = with_owner();
    let mut deck = start_deck();
    let first = Roster::restore(None, &deck, Some(&facts), Load::Loaded, true);
    deck.projects[0].archived = true;
    let mut partial = facts.clone();
    partial.panes.remove(&PaneId(1));
    let archive = Roster::restore(
        Some(first.clone()),
        &deck,
        Some(&partial),
        Load::Loaded,
        true,
    );
    assert_eq!(archive, first);
    partial.panes.get_mut(&PaneId(2)).unwrap().assignment_uuid = Some(ASSIGNMENT.into());
    assert_eq!(
        Roster::restore(Some(archive), &deck, Some(&partial), Load::Loaded, true),
        Roster::default()
    );
    assert_eq!(
        Roster::restore(
            Some(first.clone()),
            &DeckFacts::default(),
            None,
            Load::Quarantined,
            false
        ),
        first.clone().unseen()
    );
    let mut sim = loaded(facts.clone(), first, vec![]);
    assert_eq!(sim.state.assignment_uuid(PaneId(1)), Some(ASSIGNMENT));
    save(&mut sim, 1, &[]);
    assert_eq!(sim.state.assignment_uuid(PaneId(1)), None);
    save(&mut sim, 2, &[member(1, ASSIGNMENT)]);
    let restored = Roster::restore(
        sim.state.roster().cloned(),
        &start_deck(),
        Some(&facts),
        Load::Loaded,
        true,
    );
    let reboot = loaded(facts, restored, vec![]);
    assert_eq!(reboot.state.assignment_uuid(PaneId(1)), None);
}

#[test]
fn roster_consumes_a_duplicate_even_if_the_host_receipt_lands_after_cleanup() {
    for second in [
        member(2, ASSIGNMENT),
        member(1, "b58230e2-459b-4f4a-b8a0-c5e60738d451"),
    ] {
        let mut sim = loaded(start_facts(), Roster::default(), vec![ASSIGNMENT.into()]);
        let id = sim.pending_matching(|cmd| matches!(cmd, Cmd::IdentifyAssignments { .. }))[0].id;
        save(&mut sim, 1, &[member(1, ASSIGNMENT), second]);
        save(&mut sim, 2, &[member(1, ASSIGNMENT)]);
        sim.send(Event::Answered {
            id,
            outcome: Outcome::Applied {
                revision: Some(Revision(1)),
            },
        });
        sim.revision = 2;
        sim.pane_facts(1, |row| row.assignment_uuid = Some(ASSIGNMENT.into()));
        assert_eq!(sim.state.assignment_uuid(PaneId(1)), None);
        assert!(sim
            .state
            .prepare_memberships(&[member(1, ASSIGNMENT)])
            .is_none());
    }
}

#[test]
fn roster_allows_a_host_issued_reassignment_in_both_save_orders() {
    let next = "b58230e2-459b-4f4a-b8a0-c5e60738d451";
    for save_first in [true, false] {
        let facts = with_owner();
        let roster = Roster::restore(None, &start_deck(), Some(&facts), Load::Loaded, true);
        let mut sim = loaded(facts.clone(), roster, vec![]);
        sim.drive();
        let ask = sim.next_ask();
        sim.send(Event::Assigning {
            ask,
            intent: assign(None),
            candidates: vec![next.into()],
            numbers: Vec::new(),
            resolved: None,
        });
        sim.drive_leaving(&assigning);
        if save_first {
            let revision = sim.revision + 1;
            save(&mut sim, revision, &[member(1, next)]);
        }
        sim.apply(assigning);
        if !save_first {
            let revision = sim.revision;
            save(&mut sim, revision, &[member(1, next)]);
        }
        sim.pane_facts(1, |row| row.assignment_uuid = Some(next.into()));
        assert_eq!(sim.state.assignment_uuid(PaneId(1)), Some(next));
        let old = Roster::restore(
            sim.state.roster().cloned(),
            &start_deck(),
            Some(&facts),
            Load::Loaded,
            true,
        );
        assert_eq!(
            loaded(facts, old, vec![]).state.assignment_uuid(PaneId(1)),
            None
        );
    }
}

#[test]
fn roster_forgets_a_seat_added_and_removed_after_quarantine_but_not_the_seats_never_shown() {
    let known = Roster::unique(&[member(7, "b58230e2-459b-4f4a-b8a0-c5e60738d451")]).unseen();
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    let event = PageEvent::Handshake {
        bindings: None,
        ask,
        deck: start_deck(),
        load: Load::Quarantined,
        starts: Some(start_facts()),
        candidates: vec![],
        roster: Some(known.clone()),
    };
    sim.send(Event::Page { page: 0, event });
    let ask = sim.next_ask();
    sim.send(Event::Assigning {
        ask,
        intent: assign(None),
        candidates: vec![ASSIGNMENT.into()],
        numbers: Vec::new(),
        resolved: None,
    });
    sim.drive_leaving(&assigning);
    save(&mut sim, 1, &[member(1, ASSIGNMENT)]);
    assert_ne!(sim.state.roster(), Some(&known), "the new seat is granted");
    save(&mut sim, 2, &[]);
    assert_eq!(sim.state.roster(), Some(&known));
    assert_eq!(
        seated_with(&mut sim, vec![7, 4]),
        Ok(PaneId(4)),
        "a new pane does not take the number of a seat never shown"
    );
}

//! Old usage gets its teams: when, how often, and what stands in the way.

use super::*;
use crate::domain::model::{InferredBy, TeamPlace};
use crate::domain::places::teams::fixtures::{binding, known};
use crate::domain::places::teams::DeckRead;

/// A store that sessions `a` and `b` booked into before teams were recorded,
/// and no machine on it yet.
fn old_store() -> Disk {
    let (mut run, mut disk) = bound("a");
    run.send(Event::Bound { session: session("b"), at: MADE });
    run.send(batch("a", AT, vec![call("a", AT, 100.0)]));
    run.send(batch("b", AT, vec![call("b", AT, 10.0)]));
    run.settle(&mut disk);
    disk
}

/// The app starts on `disk`, and its deck tells what it knows.
fn started(disk: &mut Disk, knows: KnownTeams) -> Run {
    let mut run = Run::started();
    run.settle(disk);
    run.send(Event::TeamsKnown(Box::new(knows)));
    run.settle(disk);
    run.matches(disk);
    run
}

fn a_is_bound() -> KnownTeams {
    known(vec![binding("a", MADE, Some("statistics"))])
}

/// The team of the session's only bucket.
fn team(disk: &Disk, id: &str) -> Option<TeamPlace> {
    let mut of_it = disk.buckets.iter().filter(|((of, _), _)| *of == session(id));
    let (_, bucket) = of_it.next().expect("it has a bucket");
    assert!(of_it.next().is_none());
    bucket.place.team.clone()
}

fn statistics() -> Option<TeamPlace> {
    Some(TeamPlace::Member { id: String::new(), name: "statistics".into(), role: String::new(), inferred: Some(InferredBy::Journal) })
}

/// All of the buckets, but for the teams.
fn figures(disk: &Disk) -> BTreeMap<(Session, Slot), Bucket> {
    let bare = |bucket: &Bucket| Bucket { place: Place { team: None, ..bucket.place.clone() }, ..bucket.clone() };
    disk.buckets.iter().map(|(at, bucket)| (at.clone(), bare(bucket))).collect()
}

#[test]
fn old_usage_gets_its_teams_once_with_a_copy_beside_it_and_no_figure_moves() {
    let mut disk = old_store();
    let before = disk.clone();
    let mut run = started(&mut disk, a_is_bound());
    assert_eq!((team(&disk, "a"), team(&disk, "b"), disk.teams_filled, run.copies), (statistics(), None, true, 1));
    assert_eq!((figures(&disk), disk.count_sum, disk.revision), (figures(&before), before.count_sum, before.revision + 1));
    // Told again, now that it knows of the other one too.
    let both = || known(vec![binding("a", MADE, Some("another")), binding("b", MADE, Some("another"))]);
    run.send(Event::TeamsKnown(Box::new(both())));
    run.settle(&mut disk);
    let again = started(&mut disk, both());
    assert_eq!((team(&disk, "a"), team(&disk, "b"), run.copies, again.copies), (statistics(), None, 1, 0));
    assert_eq!(disk.revision, before.revision + 1, "not a write more");
    assert!(!again.state.recount, "and no recount follows");
}

#[test]
fn what_the_deck_tells_ahead_of_the_first_load_is_not_lost() {
    let mut disk = old_store();
    let mut run = Run::started();
    run.send(Event::TeamsKnown(Box::new(a_is_bound())));
    run.settle(&mut disk);
    assert_eq!((team(&disk, "a"), disk.teams_filled), (statistics(), true));
}

#[test]
fn a_new_user_has_nothing_to_fill_and_no_copy_is_made() {
    let mut disk = Disk::default();
    let run = started(&mut disk, known(vec![]));
    assert_eq!((disk.teams_filled, run.copies), (true, 0));
}

#[test]
fn a_deck_that_could_not_be_read_marks_nothing() {
    for deck in [DeckRead::Newer, DeckRead::ReadFailed, DeckRead::QuarantineFailed] {
        let mut disk = old_store();
        let revision = disk.revision;
        let run = started(&mut disk, KnownTeams { deck, ..a_is_bound() });
        assert_eq!((team(&disk, "a"), disk.revision, run.copies), (None, revision, 0), "{deck:?}");
        started(&mut disk, a_is_bound());
        assert_eq!((team(&disk, "a"), disk.teams_filled), (statistics(), true), "the next start");
    }
    let mut disk = old_store();
    started(&mut disk, KnownTeams { deck: DeckRead::Quarantined, ..a_is_bound() });
    assert_eq!((team(&disk, "a"), disk.teams_filled), (statistics(), false), "the last chance is taken");
}

#[test]
fn a_journal_that_could_not_be_read_whole_is_asked_again() {
    let mut disk = old_store();
    let run = started(&mut disk, KnownTeams { journal: None, ..a_is_bound() });
    assert_eq!((team(&disk, "a"), disk.teams_filled, run.copies), (None, false, 0), "not read at all");
    started(&mut disk, known(vec![]));
    assert!(!disk.teams_filled, "empty");

    let foreign = |mut knows: KnownTeams| {
        knows.journal.as_mut().unwrap().foreign = true;
        knows
    };
    let run = started(&mut disk, foreign(a_is_bound()));
    assert_eq!((team(&disk, "a"), disk.teams_filled, run.copies), (statistics(), false, 1), "a newer build's lines");
    let revision = disk.revision;
    let run = started(&mut disk, foreign(a_is_bound()));
    assert_eq!((disk.revision, run.copies), (revision, 0), "nothing new: neither a write nor a copy");
    started(&mut disk, known(vec![binding("b", MADE, Some("statistics"))]));
    assert_eq!((team(&disk, "b"), disk.teams_filled), (statistics(), true), "the rest, once all can be read");
}

#[test]
fn without_a_good_copy_nothing_is_filled_and_bookings_go_on() {
    let mut disk = old_store();
    let mut run = Run { no_copy: Some(NoBackup::Unsound), ..Run::started() };
    run.settle(&mut disk);
    run.send(Event::TeamsKnown(Box::new(a_is_bound())));
    run.send(batch("b", AT + 1.0, vec![call("c", AT + 1.0, 1.0)]));
    run.settle(&mut disk);
    assert_eq!((team(&disk, "a"), disk.teams_filled, disk.output("b"), run.copies), (None, false, 11.0, 1), "asked for once");
    run.matches(&disk);
    started(&mut disk, a_is_bound());
    assert_eq!((team(&disk, "a"), disk.teams_filled), (statistics(), true), "the next start");

    let mut disk = old_store();
    let mut run = limited(&mut disk);
    run.send(Event::TeamsKnown(Box::new(a_is_bound())));
    run.send(batch("b", AT + 1.0, vec![call("c", AT + 1.0, 1.0)]));
    run.settle(&mut disk);
    assert_eq!((team(&disk, "a"), disk.teams_filled, disk.output("b"), run.copies), (None, false, 11.0, 0), "limited");
}

/// An older build adds to a bucket after it was read and before it is
/// written: what it added stays, and the teams come after all.
#[test]
fn what_another_build_books_meanwhile_stays() {
    let mut disk = old_store();
    let mut run = Run::started();
    run.settle(&mut disk);
    run.send(Event::TeamsKnown(Box::new(a_is_bound())));
    let copied = run.carry_out(&mut disk).unwrap();
    assert!(matches!(copied, Event::Copied { .. }), "{copied:?}");
    run.send(copied);
    disk.older_build_books("a", &call("more", AT + 1.0, 7.0));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("a"), team(&disk, "a"), disk.teams_filled, run.copies), (107.0, statistics(), true, 1));
}

/// Usage booked on a team while the filling waits is that team's.
#[test]
fn a_team_recorded_meanwhile_stays() {
    let mut disk = old_store();
    let mut run = Run::started();
    run.settle(&mut disk);
    let recorded = TeamPlace::Member { id: "team-1".into(), name: "own".into(), role: "lead".into(), inferred: None };
    let place = Place { team: Some(recorded.clone()), ..place() };
    let calls = vec![call("more", AT + 1.0, 7.0)];
    run.send(Event::Arrived(Box::new(Batch { agent: "claude".into(), session: "a".into(), place, captured_at: AT + 1.0, calls })));
    assert!(matches!(run.todo.front(), Some(Effect::ReadFacts { .. })), "it is on its way: {:?}", run.todo);
    run.send(Event::TeamsKnown(Box::new(a_is_bound())));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((team(&disk, "a"), disk.output("a"), disk.teams_filled), (Some(recorded), 107.0, true));
}

#[test]
fn a_filling_that_landed_unheard_is_not_done_again() {
    let mut disk = old_store();
    let mut run = Run::started();
    run.settle(&mut disk);
    run.send(Event::TeamsKnown(Box::new(a_is_bound())));
    let copied = run.carry_out(&mut disk).unwrap();
    run.send(copied);
    let written = run.todo.front();
    assert!(matches!(written, Some(Effect::Write { write, count_sum: CountSum::Leave, .. }) if matches!(**write, Write::Teams(_))), "it says nothing of the counts: {written:?}");
    run.carry_out(&mut disk).expect("it is written, and its answer lost");
    let revision = disk.revision;
    run.send(Event::NoAnswer(run.ticket()));
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((team(&disk, "a"), disk.revision, run.rests()), (statistics(), revision, vec![]));
}

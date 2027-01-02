//! The deck writer and the boot handshake share one lock. Keep assignment
//! authority outside the deck's backup lane, under the same home lock.
use crate::domain::machine::{start::StartFacts, starts_empty, Limit, Load, MembershipWrite, Roster, SavedSeat, StoredLimit};
use crate::domain::world::DeckFacts;
use serde::{de::DeserializeOwned, Serialize};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

mod workspace_keys;

#[derive(Default)]
pub struct Memberships {
    store: Store,
}

#[derive(Default)]
enum Store {
    #[default]
    Closed,
    Active {
        directory: PathBuf,
        current: Roster,
        pending: Pending,
    },
    Unreadable {
        limit: PathBuf,
        /// How the launch began, until its first save tells.
        empty: bool,
        boot: Option<Box<(DeckFacts, StartFacts)>>,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Pending {
    None,
    Opening,
    Rollback,
}

fn read_file<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(io::Error::other),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn read_limit(path: &Path) -> io::Result<Option<Limit>> {
    Ok(read_file::<StoredLimit>(path)?.map(Limit::from))
}

fn read(directory: &Path) -> io::Result<Option<Roster>> {
    // Creating the directory is the migration marker. Once present,
    // losing just the file never turns a restored deck into an import.
    match read_file(&directory.join("active.json"))? {
        Some(roster) => Ok(Some(roster)),
        None => Ok(directory.try_exists()?.then(Roster::default)),
    }
}

fn sync(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(directory)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

fn write_file(path: &Path, content: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(content).map_err(io::Error::other)?;
    keepdeck_fs::write_atomic_mode(path, &bytes, Some(0o600))?;
    sync(path.parent().expect("roster file has a parent"))
}

const LIMIT: &str = "assignment-roster-retain.json";

fn clear_limit(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => sync(path.parent().expect("limit file has a parent")),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn write(directory: &Path, roster: &Roster) -> io::Result<()> {
    write_file(&directory.join("active.json"), roster)
}

fn limit_beside(directory: &Path) -> PathBuf {
    directory.parent().expect("roster has a home").join(LIMIT)
}

/// Applying a limit changes the seats it is decided by, so it cannot be
/// applied twice. Its result can: it goes into the limit's place first, and
/// leaves the same of the registry before and after the write.
fn settle(directory: &Path, roster: &Roster) -> io::Result<()> {
    let limit = limit_beside(directory);
    if limit.try_exists()? {
        write_file(&limit, roster)?;
    }
    write(directory, roster)
}

fn publish(directory: &Path, roster: &Roster) -> io::Result<()> {
    settle(directory, roster)?;
    clear_limit(&limit_beside(directory))
}

impl Memberships {
    /// Called only on the accepted first handshake. A bad registry keeps
    /// its evidence and disables assignment grants, not ordinary deck I/O.
    pub fn open(
        &mut self,
        home: &Path,
        deck: &DeckFacts,
        facts: Option<&StartFacts>,
        load: Load,
        document: bool,
    ) -> Roster {
        let directory = home.join("assignment-roster");
        let limit = home.join(LIMIT);
        let complete = document && load == Load::Loaded && facts.is_some();
        let (previous, limited) = match workspace_keys::carry_over(&directory.join("active.json"), &limit)
            .and_then(|()| Ok((read(&directory)?, read_limit(&limit)?)))
        {
            Ok(pair) => pair,
            Err(err) => {
                log::error!("assignment roster unavailable: {err}");
                self.store = Store::Unreadable {
                    limit,
                    empty: starts_empty(load, document),
                    boot: facts
                        .filter(|_| complete)
                        .map(|facts| Box::new((deck.clone(), facts.clone()))),
                };
                return Roster::default();
            }
        };
        let known = match &limited {
            Some(limit) => Some(limit.narrow(previous.clone().unwrap_or_default())),
            None => previous.clone(),
        };
        let current = Roster::restore(known, deck, facts, load, document);
        let mut pending = Pending::None;
        if limited.is_some() || previous.as_ref().map_or(complete, |known| known != &current) {
            if let Err(err) = publish(&directory, &current) {
                log::error!("assignment roster write failed: {err}");
                pending = Pending::Opening;
            }
        }
        let granted = if pending == Pending::Opening {
            Roster::default()
        } else {
            current.clone()
        };
        self.store = Store::Active {
            directory,
            current,
            pending,
        };
        granted
    }

    /// Retire old ids before publishing a deck that no longer contains
    /// them. A crash in between can only withhold a changed seat. An
    /// ordinary failed rename leaves the old deck intact, so restore its
    /// exact grants before allowing another write.
    pub fn save(
        &mut self,
        seats: &[SavedSeat],
        change: Option<MembershipWrite>,
        save_deck: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<Option<MembershipWrite>> {
        let (directory, current, pending) = match &mut self.store {
            Store::Closed => return save_deck().map(|()| None),
            Store::Unreadable { limit, empty, boot } => {
                // No authority to replace active.json. Publish only a limit
                // on what it may grant, even when the machine saw no change.
                let previous = read_limit(limit)?;
                let next = previous.clone().unwrap_or_default().after_save(seats, *empty, boot.as_deref());
                write_file(limit, &next)?;
                if let Err(err) = save_deck() {
                    match previous {
                        Some(prior) => write_file(limit, &prior)?,
                        None => clear_limit(limit)?,
                    }
                    return Err(err);
                }
                *empty = false;
                *boot = None;
                return Ok(None);
            }
            Store::Active { directory, current, pending } => (directory, current, pending),
        };
        let change = match pending {
            Pending::Opening => Some(current.after_retry(seats, change)),
            Pending::Rollback => {
                write(directory, current)?;
                *pending = Pending::None;
                change
            }
            Pending::None => change,
        };
        let Some(change) = change else {
            return save_deck().map(|()| None);
        };
        let persist = if *pending == Pending::Opening { publish } else { write };
        if let Err(err) = persist(directory, &change.roster).and_then(|()| save_deck()) {
            if *pending == Pending::Opening {
                settle(directory, current)?;
            } else {
                *pending = Pending::Rollback;
                write(directory, current)?;
                *pending = Pending::None;
            }
            return Err(err);
        }
        *pending = Pending::None;
        *current = change.roster.clone();
        Ok(Some(change))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ids::{PaneId, TeamId, ProjectId};
    use serde_json::json;
    use std::collections::BTreeSet;

    const A: &str = "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f";
    const B: &str = "b58230e2-459b-4f4a-b8a0-c5e60738d451";
    const C: &str = "0d3c7a52-6e0f-4c56-9a43-7f1f0f3f7c11";

    fn seat(n: u64, uuid: &str) -> SavedSeat {
        SavedSeat {
            pane: PaneId(n),
            project: ProjectId("ws-a".into()),
            team: TeamId("team-1".into()),
            uuid: Some(uuid.into()),
        }
    }

    /// A seat of a page that started empty: its project is a new one, so its
    /// pane number may repeat a seat saved in another project. Pane numbers
    /// are drawn at random now, where earlier builds numbered them in sequence.
    fn seat_elsewhere(n: u64, uuid: &str) -> SavedSeat {
        SavedSeat { project: ProjectId("ws-b".into()), team: TeamId("team-2".into()), ..seat(n, uuid) }
    }

    fn open(file: &mut Memberships, home: &Path, seats: &[SavedSeat]) -> Roster {
        let (deck, facts) = booted(seats);
        file.open(home, &deck, Some(&facts), Load::Loaded, true)
    }

    fn booted(seats: &[SavedSeat]) -> (DeckFacts, StartFacts) {
        let mut projects = std::collections::BTreeMap::<_, Vec<_>>::new();
        let mut facts = json!({
            "seq": 1, "deckRev": 0, "catalogReady": true, "contextReady": true, "panes": {}
        });
        for seat in seats {
            projects.entry(&seat.project).or_default().push(json!({
                "id": seat.pane, "team": seat.team, "remote": false, "suspended": false
            }));
            facts["panes"][seat.pane.to_string()] = json!({
                "assignmentUuid": seat.uuid, "project": seat.project, "instance": "ws-a#1",
                "team": seat.team, "agent": "cli-a", "available": true, "supportsResume": true,
                "remote": false, "idle": {"kind":"ready"}, "input": 1, "sizeEpoch": 1,
                "slot": {"kind":"empty"}
            });
        }
        let projects: Vec<_> = projects.into_iter().map(|(id, panes)| json!({
            "id": id, "name": "a", "folders": [], "archived": false, "teams": [], "panes": panes
        })).collect();
        let deck = serde_json::from_value(json!({ "projects": projects })).unwrap();
        (deck, serde_json::from_value(facts).unwrap())
    }

    /// Rosters written by the last build that called a project a workspace.
    #[test]
    fn roster_files_that_name_a_workspace_are_rewritten_and_keep_their_grants() {
        const D: &str = "9e2f6b0a-4d1c-4a7e-8f35-2c9b1e7a5d42";
        let at = |n, team: &str, uuid| SavedSeat {
            project: ProjectId("ws-1".into()),
            team: TeamId(team.into()),
            ..seat(n, uuid)
        };
        let all = [at(1, "team-1", A), at(2, "team-1", B), at(3, "team-2", C), at(4, "team-wip", D)];
        let active = include_str!("../../tests/roster/active.json");
        // Each limit takes pane 1, and says whether the others are unseen.
        let kept = Roster::unique(&all[1..]);
        let cases = [
            (None, Roster::unique(&all), None),
            (Some(include_str!("../../tests/roster/retain-bare.json")), kept.clone(), Some(kept.clone().unseen())),
            (Some(include_str!("../../tests/roster/retain-loaded.json")), kept.clone(), Some(kept.clone())),
            (Some(include_str!("../../tests/roster/retain-quarantined.json")), kept.clone(), Some(kept.clone().unseen())),
        ];
        for (limit, granted, narrowed) in cases {
            let home = tempfile::tempdir().unwrap();
            let directory = home.path().join("assignment-roster");
            let path = directory.join("active.json");
            fs::create_dir(&directory).unwrap();
            fs::write(&path, active).unwrap();
            if let Some(limit) = limit {
                fs::write(home.path().join(LIMIT), limit).unwrap();
            }
            // The registry cannot be rewritten: nothing is granted, and the
            // next start finishes what this one began.
            let blocked = directory.join("active.json.tmp");
            fs::create_dir(&blocked).unwrap();
            assert_eq!(open(&mut Memberships::default(), home.path(), &all), Roster::default());
            assert_eq!(fs::read_to_string(&path).unwrap(), active);
            fs::remove_dir(blocked).unwrap();
            if let Some(narrowed) = narrowed {
                let limit = read_limit(&home.path().join(LIMIT)).unwrap().unwrap();
                assert_eq!(limit.narrow(Roster::unique(&all)), narrowed);
            }
            for _start in 0..2 {
                assert_eq!(open(&mut Memberships::default(), home.path(), &all), granted);
            }
        }

        // What would not read once renamed is not rewritten.
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("active.json");
        let damaged = r#"{"a":{"workspace":"ws-1"}}"#;
        fs::write(&path, damaged).unwrap();
        workspace_keys::carry_over(&path, &home.path().join(LIMIT)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
    }

    #[test]
    fn roster_failed_boot_write_retries_before_saving_a_deck_without_the_duplicate() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let directory = home.join("assignment-roster");
        let original = [seat(1, A), seat(2, B)];
        let remaining = Roster::unique(&original[1..]);
        write(&directory, &Roster::unique(&original)).unwrap();
        let blocked = directory.join("active.json.tmp");
        fs::create_dir(&blocked).unwrap();
        let mut file = Memberships::default();
        let duplicate = [seat(1, A), seat(2, B), seat(3, A)];
        assert_eq!(open(&mut file, home, &duplicate), Roster::default());
        assert!(file.save(&original, None, || panic!("unsafe save")).is_err());
        fs::remove_dir(blocked).unwrap();
        let result = file.save(&original, None, || {
            assert_eq!(read(&directory).unwrap(), Some(remaining.clone()));
            Ok(())
        }).unwrap().unwrap();
        assert_eq!(result.roster, remaining);
        assert_eq!(open(&mut Memberships::default(), home, &original), remaining);
    }

    #[test]
    fn roster_failed_boot_write_after_quarantine_keeps_seats_the_empty_deck_does_not_mention() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let directory = home.join("assignment-roster");
        let original = [seat(1, A), seat(2, B)];
        let remaining = Roster::unique(&original[1..]);
        write(&directory, &Roster::unique(&original)).unwrap();
        write_file(&home.join(LIMIT), &remaining).unwrap();
        let blocked = directory.join("active.json.tmp");
        fs::create_dir(&blocked).unwrap();
        let mut file = Memberships::default();
        let granted = file.open(home, &DeckFacts::default(), None, Load::Quarantined, true);
        assert_eq!(granted, Roster::default());
        fs::remove_dir(blocked).unwrap();
        file.save(&[], None, || Ok(())).unwrap();
        assert_eq!(read(&directory).unwrap(), Some(remaining.clone().unseen()));
        // The backup deck returns. Only the seat that was still allowed does.
        let mut file = Memberships::default();
        assert_eq!(open(&mut file, home, &original), remaining);
        file.save(&[], Some(retire()), || Ok(())).unwrap();
        assert_eq!(open(&mut Memberships::default(), home, &original), Roster::default());
    }

    #[test]
    fn roster_unreadable_during_removal_restricts_recovered_authority_across_interruptions() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let directory = home.join("assignment-roster");
        let original = [seat(1, A), seat(2, B)];
        let remaining = Roster::unique(&original[1..]);
        write(&directory, &Roster::unique(&original)).unwrap();
        let active = directory.join("active.json");
        let backup = directory.join("saved");
        fs::rename(&active, &backup).unwrap();
        fs::create_dir(&active).unwrap();
        let mut file = Memberships::default();
        assert_eq!(open(&mut file, home, &original), Roster::default());
        let limit = home.join(LIMIT);
        file.save(&original[1..], None, || {
            assert_eq!(left(&limit, &original), remaining);
            Ok(())
        }).unwrap();
        assert!(file.save(&[], None, || Err(io::Error::other("rename"))).is_err());
        file.save(&original, None, || Ok(())).unwrap();
        assert_eq!(left(&limit, &original), remaining);
        fs::remove_dir(&active).unwrap();
        fs::rename(backup, active).unwrap();
        let blocked = directory.join("active.json.tmp");
        fs::create_dir(&blocked).unwrap();
        assert_eq!(open(&mut Memberships::default(), home, &original), Roster::default());
        assert!(limit.exists());
        fs::remove_dir(blocked).unwrap();
        assert_eq!(open(&mut Memberships::default(), home, &original), remaining);
        assert_eq!(read(&directory).unwrap(), Some(remaining));
        assert!(!limit.exists());
    }

    /// What the limit on disk leaves of a registry with these seats.
    fn left(limit: &Path, seats: &[SavedSeat]) -> Roster {
        read_limit(limit).unwrap().unwrap().narrow(Roster::unique(seats))
    }

    #[test]
    fn roster_after_quarantine_loses_only_seats_that_a_later_deck_took_or_removed() {
        enum Start<'a> {
            Deck(&'a [SavedSeat]),
            SetAside,
            /// The deck was set aside before, and nothing was saved since.
            NoFile,
        }
        use Start::{Deck, NoFile, SetAside};
        let original = [seat(1, A), seat(2, B)];
        let both = Roster::unique(&original);
        let second = Roster::unique(&original[1..]);
        let none = Roster::default();
        let new = [seat_elsewhere(1, C)];
        let taken = [seat(1, C)];
        let moved = [seat(3, A)];
        // Launches in order: how each began, and its saves.
        type Launch<'a> = (Start<'a>, &'a [&'a [SavedSeat]]);
        let cases: [(&str, Option<&Roster>, &[Launch], &Roster); 11] = [
            ("a new seat, then removed", None, &[(SetAside, &[&new, &[]])], &both),
            ("an earlier limit in its first form", Some(&second), &[(SetAside, &[&new]), (Deck(&new), &[&[]])], &second),
            ("a restart before the first save", None, &[(SetAside, &[]), (NoFile, &[&new])], &both),
            ("the incomplete deck loads, then the backup", None, &[(SetAside, &[&new]), (Deck(&new), &[&new]), (Deck(&original), &[&original])], &both),
            ("a pane taken, then let go", None, &[(SetAside, &[&taken]), (Deck(&taken), &[&[]])], &second),
            ("an id at another pane", None, &[(SetAside, &[&moved])], &second),
            ("an old seat shown, then removed", None, &[(SetAside, &[&original, &original[1..], &original[1..]])], &second),
            ("the backup loads and a seat is removed", None, &[(SetAside, &[&new]), (Deck(&original), &[&original[1..]]), (Deck(&original), &[&original])], &second),
            ("a removal, then a quarantine", None, &[(Deck(&original), &[&original[1..]]), (SetAside, &[&new])], &second),
            ("a removal of all but a new seat", None, &[(Deck(&original), &[&new]), (Deck(&original), &[&original])], &none),
            ("a removal between two quarantines", None, &[(SetAside, &[&new]), (Deck(&original), &[&original[1..]]), (SetAside, &[&new])], &second),
        ];
        for (name, limit, launches, expected) in cases {
            // Whichever launches could not read the registry, it ends the same.
            for unreadable in 0..1 << launches.len() {
                let temp = tempfile::tempdir().unwrap();
                let home = temp.path();
                let directory = home.join("assignment-roster");
                write(&directory, &both).unwrap();
                if let Some(limit) = limit {
                    write_file(&home.join(LIMIT), limit).unwrap();
                }
                let active = directory.join("active.json");
                let hidden = directory.join("saved");
                for (n, (start, saves)) in launches.iter().enumerate() {
                    let unreadable = unreadable >> n & 1 == 1;
                    if unreadable {
                        fs::rename(&active, &hidden).unwrap();
                        fs::create_dir(&active).unwrap();
                    }
                    let mut file = Memberships::default();
                    let empty = DeckFacts::default();
                    let mut current = match start {
                        Deck(deck) => open(&mut file, home, deck),
                        SetAside => file.open(home, &empty, None, Load::Quarantined, true),
                        NoFile => file.open(home, &empty, None, Load::Loaded, false),
                    };
                    if unreadable {
                        assert_eq!(current, none, "{name}");
                    }
                    for rows in *saves {
                        // A save that fails says nothing.
                        assert!(file.save(&[], Some(retire()), || Err(io::Error::other("rename"))).is_err());
                        let change = current.after_retry(rows, None);
                        let written = file.save(rows, Some(change), || Ok(())).unwrap();
                        assert_eq!(written.is_none(), unreadable, "{name}");
                        current = written.map_or(current, |write| write.roster);
                    }
                    if unreadable {
                        fs::remove_dir(&active).unwrap();
                        fs::rename(&hidden, &active).unwrap();
                    }
                }
                let limit = home.join(LIMIT);
                let limited = limit.exists();
                if limited {
                    // This start stops before it writes the registry.
                    let blocked = directory.join("active.json.tmp");
                    fs::create_dir(&blocked).unwrap();
                    assert_eq!(open(&mut Memberships::default(), home, &original), none, "{name}");
                    fs::remove_dir(blocked).unwrap();
                }
                let applied = limited.then(|| fs::read(&limit).unwrap());
                let restored = open(&mut Memberships::default(), home, &original);
                assert_eq!(&restored, expected, "{name}, unreadable: {unreadable:b}");
                if let Some(applied) = applied {
                    // And this one after it, before it removes the limit.
                    fs::write(&limit, applied).unwrap();
                    let again = open(&mut Memberships::default(), home, &original);
                    assert_eq!(&again, expected, "{name}, unreadable: {unreadable:b}, again");
                }
            }
        }
    }

    fn known() -> Roster {
        Roster::unique(&[seat(1, A)])
    }

    fn retire() -> MembershipWrite {
        MembershipWrite {
            roster: Roster::default(),
            consumed: BTreeSet::new(),
        }
    }

    #[test]
    fn roster_rollback_restores_the_original_grant_or_retries_before_an_unrelated_save() {
        let home = tempfile::tempdir().unwrap();
        let directory = home.path().join("assignment-roster");
        let mut file = Memberships::default();
        write(&directory, &known()).unwrap();
        file.open(
            home.path(),
            &DeckFacts::default(),
            None,
            Load::Quarantined,
            false,
        );
        for block_rollback in [false, true] {
            let failure = file.save(&[], Some(retire()), || {
                assert_eq!(read(&directory).unwrap(), Some(Roster::default()));
                if block_rollback {
                    fs::create_dir(directory.join("active.json.tmp")).unwrap();
                }
                Err(io::Error::other("deck rename"))
            });
            assert!(failure.is_err());
            if block_rollback {
                fs::remove_dir(directory.join("active.json.tmp")).unwrap();
                file.save(&[], None, || Ok(())).unwrap();
            }
            assert_eq!(read(&directory).unwrap(), Some(known().unseen()));
        }
        file.save(&[], Some(retire()), || Ok(())).unwrap();
        assert_eq!(read(&directory).unwrap(), Some(Roster::default()));
        fs::remove_file(directory.join("active.json")).unwrap();
        assert_eq!(read(&directory).unwrap(), Some(Roster::default()));
    }

    #[test]
    fn roster_unreadable_authority_never_imports_the_deck_or_overwrites_evidence() {
        let home = tempfile::tempdir().unwrap();
        let mut file = Memberships::default();
        let directory = home.path().join("assignment-roster");
        file.open(
            home.path(),
            &DeckFacts::default(),
            None,
            Load::ReadFailed,
            false,
        );
        assert!(read(&directory).unwrap().is_none());
        fs::create_dir(&directory).unwrap();
        let path = directory.join("active.json");
        fs::write(&path, "broken").unwrap();
        assert_eq!(
            file.open(home.path(), &DeckFacts::default(), None, Load::Loaded, true),
            Roster::default()
        );
        let next = MembershipWrite {
            roster: known(),
            consumed: BTreeSet::new(),
        };
        assert_eq!(file.save(&[], Some(next), || Ok(())).unwrap(), None);
        assert_eq!(fs::read_to_string(&path).unwrap(), "broken");
        // Nor does a damaged limit pass for no limit, or for its first form.
        write(&directory, &known()).unwrap();
        let limit = home.path().join(LIMIT);
        for damaged in ["broken", r#"{"seen":{"kept":{},"others":"seen"}}"#] {
            fs::write(&limit, damaged).unwrap();
            assert_eq!(open(&mut file, home.path(), &[seat(1, A)]), Roster::default());
            assert!(file.save(&[], None, || panic!("unsafe save")).is_err());
            assert_eq!(fs::read_to_string(&limit).unwrap(), damaged);
            assert_eq!(read(&directory).unwrap(), Some(known()));
        }
    }
}

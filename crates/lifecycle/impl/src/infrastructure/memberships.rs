//! The deck writer and the boot handshake share one lock. Keep assignment
//! authority outside the deck's backup lane, under the same home lock.
use crate::domain::machine::{start::StartFacts, Load, MembershipWrite, Roster, SavedSeat};
use crate::domain::world::DeckFacts;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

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
        loaded: bool,
    },
    Unreadable {
        limit: PathBuf,
        loaded: bool,
        boot: Option<Box<(DeckFacts, StartFacts)>>,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Pending {
    None,
    Opening,
    Rollback,
}

fn read_file(path: &Path) -> io::Result<Option<Roster>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(io::Error::other),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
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

fn write_file(path: &Path, roster: &Roster) -> io::Result<()> {
    let bytes = serde_json::to_vec(roster).map_err(io::Error::other)?;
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

fn publish(directory: &Path, roster: &Roster) -> io::Result<()> {
    write(directory, roster)?;
    // A restart before unlinking can only apply the same restriction twice.
    clear_limit(&directory.parent().expect("roster has a home").join(LIMIT))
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
        let (previous, retained) = match read(&directory)
            .and_then(|previous| Ok((previous, read_file(&limit)?)))
        {
            Ok(pair) => pair,
            Err(err) => {
                log::error!("assignment roster unavailable: {err}");
                self.store = Store::Unreadable {
                    limit,
                    loaded: load == Load::Loaded,
                    boot: facts
                        .filter(|_| complete)
                        .map(|facts| Box::new((deck.clone(), facts.clone()))),
                };
                return Roster::default();
            }
        };
        let known = match &retained {
            Some(allowed) => Some(previous.clone().unwrap_or_default().restricted(allowed)),
            None => previous.clone(),
        };
        let current = Roster::restore(known, deck, facts, load, document);
        let mut pending = Pending::None;
        if retained.is_some() || (complete && previous.as_ref() != Some(&current)) {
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
            loaded: load == Load::Loaded,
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
        let (directory, current, pending, loaded) = match &mut self.store {
            Store::Closed => return save_deck().map(|()| None),
            Store::Unreadable { limit, loaded, boot } => {
                // No authority to replace active.json. Publish only a ceiling
                // on what it may grant, even when the machine saw no change.
                let previous = read_file(limit)?;
                let Some(allowed) =
                    Roster::retained(seats, boot.as_deref(), *loaded, previous.as_ref())
                else {
                    return save_deck().map(|()| None);
                };
                write_file(limit, &allowed)?;
                if let Err(err) = save_deck() {
                    match previous {
                        Some(prior) => write_file(limit, &prior)?,
                        None => clear_limit(limit)?,
                    }
                    return Err(err);
                }
                return Ok(None);
            }
            Store::Active { directory, current, pending, loaded } => (directory, current, pending, *loaded),
        };
        let change = match pending {
            Pending::Opening => Some(current.after_retry(seats, loaded, change)),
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
            if *pending != Pending::Opening {
                *pending = Pending::Rollback;
            }
            write(directory, current)?;
            if *pending == Pending::Rollback {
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
    use crate::domain::ids::{PaneId, TeamId, WorkspaceId};
    use serde_json::json;
    use std::collections::BTreeSet;

    const A: &str = "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f";
    const B: &str = "b58230e2-459b-4f4a-b8a0-c5e60738d451";

    fn seat(n: u64, uuid: &str) -> SavedSeat {
        SavedSeat {
            pane: PaneId(n),
            workspace: WorkspaceId("ws-a".into()),
            team: TeamId("team-1".into()),
            uuid: Some(uuid.into()),
        }
    }

    fn open(file: &mut Memberships, home: &Path, seats: &[SavedSeat]) -> Roster {
        let mut panes = Vec::new();
        let mut facts = json!({
            "seq": 1, "deckRev": 0, "catalogReady": true, "contextReady": true, "panes": {}
        });
        for seat in seats {
            panes.push(json!({
                "id": seat.pane, "team": seat.team, "remote": false, "suspended": false
            }));
            facts["panes"][seat.pane.to_string()] = json!({
                "assignmentUuid": seat.uuid, "workspace": seat.workspace, "instance": "ws-a#1",
                "team": seat.team, "agent": "cli-a", "available": true, "supportsResume": true,
                "remote": false, "idle": {"kind":"ready"}, "input": 1, "sizeEpoch": 1,
                "slot": {"kind":"empty"}
            });
        }
        let deck = serde_json::from_value(json!({"workspaces": [{
            "id": "ws-a", "name": "a", "cwd": "/repo", "archived": false,
            "teams": [], "panes": panes
        }]})).unwrap();
        let facts = serde_json::from_value(facts).unwrap();
        file.open(home, &deck, Some(&facts), Load::Loaded, true)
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
        assert_eq!(read(&directory).unwrap(), Some(remaining.clone()));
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
            assert_eq!(read_file(&limit).unwrap(), Some(remaining.clone()));
            Ok(())
        }).unwrap();
        assert!(file.save(&[], None, || Err(io::Error::other("rename"))).is_err());
        file.save(&original, None, || Ok(())).unwrap();
        assert_eq!(read_file(&limit).unwrap(), Some(remaining.clone()));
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
            assert_eq!(read(&directory).unwrap(), Some(known()));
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
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }
}

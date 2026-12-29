//! The deck writer and the boot handshake share one lock. Keep assignment
//! authority outside the deck's backup lane, under the same home lock.
use crate::domain::machine::{start::StartFacts, Load, MembershipWrite, Roster};
use crate::domain::world::DeckFacts;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Memberships {
    current: Option<(PathBuf, Roster)>,
    needs_restore: bool,
}

fn read(directory: &Path) -> io::Result<Option<Roster>> {
    match fs::read(directory.join("active.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(io::Error::other),
        // Creating the directory is the migration marker. Once present,
        // losing just the file never turns a restored deck into an import.
        Err(err) if err.kind() == ErrorKind::NotFound => {
            Ok(directory.try_exists()?.then(Roster::default))
        }
        Err(err) => Err(err),
    }
}

fn write(directory: &Path, roster: &Roster) -> io::Result<()> {
    let bytes = serde_json::to_vec(roster).map_err(io::Error::other)?;
    keepdeck_fs::write_atomic_mode(&directory.join("active.json"), &bytes, Some(0o600))?;
    #[cfg(unix)]
    fs::File::open(directory)?.sync_all()?;
    Ok(())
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
        let result = read(&directory).and_then(|previous| {
            let current = Roster::restore(previous.clone(), deck, facts, load, document);
            if document
                && load == Load::Loaded
                && facts.is_some()
                && previous.as_ref() != Some(&current)
            {
                write(&directory, &current)?;
            }
            Ok(current)
        });
        match result {
            Ok(current) => {
                self.current = Some((directory, current.clone()));
                current
            }
            Err(err) => {
                log::error!("assignment roster unavailable: {err}");
                self.current = None;
                Roster::default()
            }
        }
    }

    /// Retire old ids before publishing a deck that no longer contains
    /// them. A crash in between can only withhold a changed seat. An
    /// ordinary failed rename leaves the old deck intact, so restore its
    /// exact grants before allowing another write.
    pub fn save(
        &mut self,
        change: Option<MembershipWrite>,
        save_deck: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<Option<MembershipWrite>> {
        let Some((directory, current)) = &mut self.current else {
            return save_deck().map(|()| None);
        };
        if self.needs_restore {
            write(directory, current)?;
            self.needs_restore = false;
        }
        let Some(change) = change else {
            return save_deck().map(|()| None);
        };
        self.needs_restore = true;
        if let Err(err) = write(directory, &change.roster).and_then(|()| save_deck()) {
            write(directory, current)?;
            self.needs_restore = false;
            return Err(err);
        }
        self.needs_restore = false;
        *current = change.roster.clone();
        Ok(Some(change))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn known() -> Roster {
        serde_json::from_value(serde_json::json!({
            "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f": {
                "workspace": "ws-a", "team": "team-1", "pane": "pane-1"
            }
        }))
        .unwrap()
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
            let failure = file.save(Some(retire()), || {
                assert_eq!(read(&directory).unwrap(), Some(Roster::default()));
                if block_rollback {
                    fs::create_dir(directory.join("active.json.tmp")).unwrap();
                }
                Err(io::Error::other("deck rename"))
            });
            assert!(failure.is_err());
            if block_rollback {
                fs::remove_dir(directory.join("active.json.tmp")).unwrap();
                file.save(None, || Ok(())).unwrap();
            }
            assert_eq!(read(&directory).unwrap(), Some(known()));
        }
        file.save(Some(retire()), || Ok(())).unwrap();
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
        assert_eq!(file.save(Some(next), || Ok(())).unwrap(), None);
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }
}

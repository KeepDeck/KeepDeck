//! What the teams were last briefed with, on disk behind [`BriefedStore`]:
//! one fingerprint in a file of its own, beside the role files but never
//! one — the folder reads `<id>.json` alone.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use keepdeck_fs::write_atomic;

use crate::domain::catalog::Fingerprint;
use crate::domain::machine::BriefedStore;

/// The fingerprint's file in a role folder.
pub const BRIEFED_FILE: &str = ".briefed";

/// The fingerprint stored at `path`.
pub struct BriefedFile {
    path: PathBuf,
}

impl BriefedFile {
    pub fn new(path: impl Into<PathBuf>) -> BriefedFile {
        BriefedFile { path: path.into() }
    }
}

impl BriefedStore for BriefedFile {
    /// A file that cannot be read, or holds no fingerprint, is none stored:
    /// the catalog at boot is then taken as briefed, which costs at most one
    /// brief the teams miss — said in the log.
    fn load(&self) -> Option<Fingerprint> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return None,
            Err(e) => {
                log::warn!("roles: the briefed fingerprint could not be read, so none is taken as stored: {e}");
                return None;
            }
        };
        let fingerprint = Fingerprint::parse(&text);
        if fingerprint.is_none() {
            log::warn!("roles: {} holds no fingerprint, so none is taken as stored", self.path.display());
        }
        fingerprint
    }

    fn save(&self, fingerprint: &Fingerprint) -> Result<(), String> {
        write_atomic(&self.path, fingerprint.as_str().as_bytes()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::catalog::merge;
    use std::collections::BTreeMap;

    #[test]
    fn a_saved_fingerprint_loads_back_and_none_is_stored_at_first() {
        let tmp = tempfile::tempdir().unwrap();
        let store = BriefedFile::new(tmp.path().join("roles").join(BRIEFED_FILE));
        assert_eq!(store.load(), None);
        let fingerprint = Fingerprint::of(&merge(&BTreeMap::new()).roles);
        store.save(&fingerprint).unwrap();
        assert_eq!(store.load(), Some(fingerprint));
    }

    #[test]
    fn a_file_that_holds_no_fingerprint_is_none_stored() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(BRIEFED_FILE);
        fs::write(&path, "[{\"id\":\"lead\"}]").unwrap();
        assert_eq!(BriefedFile::new(&path).load(), None);
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert_eq!(BriefedFile::new(&path).load(), None);
    }
}

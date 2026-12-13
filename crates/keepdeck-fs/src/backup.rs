//! The kept generations of a document, beside it: the quarantine of one its
//! reader rejected, and the copy taken before an app update. Each lane has
//! its own file name and its own count, and only this module names and
//! prunes them — every document that keeps generations keeps them by the
//! same rule.

use std::cmp::Reverse;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// The two kinds of kept generation, each with its OWN filename lane and its
/// own count. They must not share: a quarantine is rare forensic evidence the
/// user may need months later, while a pre-update copy is taken on every
/// update and is therefore always newer. Pruning by age across one shared lane
/// deletes the quarantine first — guaranteed, not merely likely — which is the
/// opposite of what either lane is for.
#[derive(Clone, Copy)]
pub struct BackupLane {
    /// Inserted between the file name and the stamp: `settings.json.bak.<ms>`.
    pub suffix: &'static str,
    pub keep: usize,
}

/// Rejected documents. One slot proved too few: the second quarantine silently
/// destroyed the evidence of the first.
pub const QUARANTINE: BackupLane = BackupLane {
    suffix: "bak",
    keep: 5,
};

/// Copies taken before an app update. Two is enough to answer "did the update
/// change my settings" for the current and the previous update; more would only
/// crowd the directory the user is meant to be able to read.
pub const PRE_UPDATE: BackupLane = BackupLane {
    suffix: "pre-update",
    keep: 2,
};

/// An unused `<file>.<suffix>.<millis>` sibling of `path`. `None` only for a
/// path with no file name at all. Bumps the stamp on the (theoretical) same-
/// millisecond collision rather than clobbering an older generation.
fn free_backup_target(path: &Path, lane: BackupLane) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let mut stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut target = path.with_file_name(format!("{name}.{}.{stamp}", lane.suffix));
    while target.exists() {
        stamp += 1;
        target = path.with_file_name(format!("{name}.{}.{stamp}", lane.suffix));
    }
    Some(target)
}

/// Move a document its reader rejected aside, into the quarantine lane, so
/// the next save cannot silently destroy the evidence. A missing document is
/// not an error — there is nothing to keep.
pub fn quarantine(path: &Path) -> io::Result<()> {
    let Some(target) = free_backup_target(path, QUARANTINE) else {
        return Ok(());
    };
    match fs::rename(path, &target) {
        // Nothing on disk to quarantine is fine (e.g. the file vanished).
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        other => other?,
    }
    prune_backups(path, QUARANTINE);
    Ok(())
}

/// Keep a COPY of `path` beside it, in the pre-update lane — the original stays
/// exactly where it is, and no quarantined generation is ever touched.
///
/// Taken before something that has historically been followed by "my settings
/// reset": an app update. Without a copy from before, a document that comes
/// back changed can neither be proved nor restored, and the file itself carries
/// no history. A missing source is not an error — there is simply nothing to
/// keep.
pub fn snapshot(path: &Path) -> io::Result<()> {
    let Some(target) = free_backup_target(path, PRE_UPDATE) else {
        return Ok(());
    };
    if let Err(e) = fs::copy(path, &target) {
        if e.kind() == ErrorKind::NotFound {
            return Ok(());
        }
        return Err(e);
    }
    prune_backups(path, PRE_UPDATE);
    Ok(())
}

/// Best-effort: keep the newest `lane.keep` generations of `path` IN THAT LANE
/// — `<file>.<suffix>*`, and for the quarantine the legacy un-suffixed `.bak`
/// too — and delete the rest. Scoped to one lane so a routine pre-update copy
/// can never evict a quarantine. The operation itself already succeeded; a
/// failing prune only logs.
fn prune_backups(path: &Path, lane: BackupLane) {
    let (Some(dir), Some(name)) = (
        path.parent(),
        path.file_name().map(|n| n.to_string_lossy().into_owned()),
    ) else {
        return;
    };
    let prefix = format!("{name}.{}", lane.suffix);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut backups: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    backups.sort_by_key(|(modified, _)| Reverse(*modified)); // newest first
    for (_, old) in backups.into_iter().skip(lane.keep) {
        if let Err(e) = fs::remove_file(&old) {
            log::warn!("backup prune failed for {}: {e}", old.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{quarantine, snapshot, PRE_UPDATE, QUARANTINE};
    use crate::write_atomic;
    use std::path::{Path, PathBuf};
    use tempfile::TempDir;

    /// A document path in a fresh temp home that does not exist yet — the
    /// directory is held by the returned guard and goes with it.
    fn temp_deck() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("home").join("deck.json");
        (dir, path)
    }

    fn save(path: &Path, text: &str) {
        write_atomic(path, text.as_bytes()).unwrap();
    }

    /// The document's text, or `None` when it is not there.
    fn load(path: &Path) -> Option<String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => panic!("reading {}: {e}", path.display()),
        }
    }

    /// Every kept generation of `path` in ONE lane — the lanes are separate on
    /// disk, so a test that conflates them cannot see the eviction that
    /// separating them prevents.
    fn generations_of(path: &Path, suffix: &str) -> Vec<PathBuf> {
        let prefix = format!("{}.{suffix}", path.file_name().unwrap().to_string_lossy());
        std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
            .map(|e| e.path())
            .collect()
    }

    fn quarantines_of(path: &Path) -> Vec<PathBuf> {
        generations_of(path, QUARANTINE.suffix)
    }

    fn snapshots_of(path: &Path) -> Vec<PathBuf> {
        generations_of(path, PRE_UPDATE.suffix)
    }

    fn contents_of(paths: &[PathBuf]) -> Vec<String> {
        paths
            .iter()
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect()
    }

    #[test]
    fn quarantine_preserves_the_rejected_document() {
        let (_home, path) = temp_deck();
        save(&path, "not json");
        quarantine(&path).unwrap();

        assert_eq!(load(&path), None);
        let backups = quarantines_of(&path);
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), "not json");
    }

    #[test]
    fn repeated_quarantines_keep_distinct_evidence() {
        // One slot proved too few: the second quarantine used to destroy the
        // first one's evidence by renaming over it.
        let (_home, path) = temp_deck();
        save(&path, "first");
        quarantine(&path).unwrap();
        save(&path, "second");
        quarantine(&path).unwrap();

        let mut contents = contents_of(&quarantines_of(&path));
        contents.sort();
        assert_eq!(contents, vec!["first".to_string(), "second".to_string()]);
    }

    #[test]
    fn snapshot_copies_and_leaves_the_original_in_place() {
        let (_home, path) = temp_deck();
        save(&path, "live");
        snapshot(&path).unwrap();

        // Unlike the quarantine, the document the app is using stays put.
        assert_eq!(load(&path).as_deref(), Some("live"));
        let backups = snapshots_of(&path);
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), "live");
        // And it lands in its OWN lane, never among the quarantines.
        assert!(quarantines_of(&path).is_empty());
    }

    #[test]
    fn snapshot_of_a_missing_document_is_a_no_op() {
        // The real shape of this case: the home exists, the document does not
        // (a first run). Nothing to keep is not a failure — it must never block
        // the update the user asked for.
        let (_home, path) = temp_deck();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        snapshot(&path).unwrap();
        assert!(snapshots_of(&path).is_empty());
    }

    #[test]
    fn a_quarantine_survives_any_number_of_snapshots() {
        // The two lanes used to share one 5-slot rotation pruned by age, so a
        // user who took five updates after a corrupt settings file lost the
        // evidence — the very thing the quarantine exists to keep, deleted by
        // the very feature added to preserve their settings.
        let (_home, path) = temp_deck();
        save(&path, "REJECTED");
        quarantine(&path).unwrap();

        for i in 0..(QUARANTINE.keep + PRE_UPDATE.keep + 3) {
            save(&path, &format!("update-{i}"));
            snapshot(&path).unwrap();
        }

        assert_eq!(
            contents_of(&quarantines_of(&path)),
            vec!["REJECTED".to_string()]
        );
    }

    #[test]
    fn snapshots_rotate_within_their_own_lane() {
        let (_home, path) = temp_deck();
        for i in 0..(PRE_UPDATE.keep + 2) {
            save(&path, &format!("gen-{i}"));
            snapshot(&path).unwrap();
        }
        let kept = snapshots_of(&path);
        assert_eq!(kept.len(), PRE_UPDATE.keep);
        // The newest copy always survives — it is the one a restore wants.
        assert!(contents_of(&kept).contains(&format!("gen-{}", PRE_UPDATE.keep + 1)));
    }

    #[test]
    fn prune_keeps_only_the_newest_generations() {
        let (_home, path) = temp_deck();
        for i in 0..(QUARANTINE.keep + 2) {
            save(&path, &format!("gen-{i}"));
            quarantine(&path).unwrap();
        }
        let backups = quarantines_of(&path);
        assert_eq!(backups.len(), QUARANTINE.keep);
        // The newest generation always survives.
        assert!(contents_of(&backups).contains(&format!("gen-{}", QUARANTINE.keep + 1)));
    }

    #[test]
    fn legacy_unsuffixed_bak_counts_toward_the_limit() {
        let (_home, path) = temp_deck();
        save(&path.with_extension("json.bak"), "legacy");
        for i in 0..QUARANTINE.keep {
            save(&path, &format!("gen-{i}"));
            quarantine(&path).unwrap();
        }
        // legacy + QUARANTINE.keep new ones → pruned back to the limit, and the
        // legacy file (oldest by mtime) is what went.
        let backups = quarantines_of(&path);
        assert_eq!(backups.len(), QUARANTINE.keep);
        assert!(!path.with_extension("json.bak").exists());
    }

    #[test]
    fn quarantine_of_a_missing_file_is_a_no_op() {
        let (_home, path) = temp_deck();
        assert!(quarantine(&path).is_ok());
    }
}

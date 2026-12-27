//! The role folder on disk, behind [`RoleFolder`]: `<root>/<id>.json`, one
//! file per role. It moves bytes and refuses unsafe path segments, nothing
//! more — what the bytes mean is the domain's.
//!
//! The extension is read in any spelling. A hand-named `docs.JSON` is the
//! file of `docs`: on a volume that does not tell spellings apart, a write of
//! `docs.json` lands in it and keeps its name, so a folder that did not list
//! it would have the machine write over bytes it never saw.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use keepdeck_fs::{is_safe_segment, require_safe, write_atomic};
use tempfile::NamedTempFile;

use crate::domain::file::RoleFile;
use crate::domain::machine::{PutMode, RoleFolder, WriteStatus};

/// The role folder at `root`.
pub struct RoleDir {
    root: PathBuf,
}

impl RoleDir {
    pub fn new(root: impl Into<PathBuf>) -> RoleDir {
        RoleDir { root: root.into() }
    }

    fn file(&self, id: &str) -> Result<PathBuf, String> {
        require_safe(id, "role id").map_err(|refused| refused.to_string())?;
        Ok(self.root.join(format!("{id}.json")))
    }
}

impl RoleFolder for RoleDir {
    fn read(&self) -> Result<Vec<RoleFile>, String> {
        list(&self.root).map_err(|e| e.to_string())
    }

    fn put(&self, id: &str, content: &str, mode: PutMode) -> Result<WriteStatus, String> {
        let path = self.file(id)?;
        match mode {
            PutMode::Create => create(&self.root, id, &path, content.as_bytes()),
            PutMode::Edit => write_atomic(&path, content.as_bytes()).map(|()| WriteStatus::Applied),
        }
        .map_err(|e| e.to_string())
    }

    /// Every file of `id`, in whatever spelling of the extension: a removal
    /// that left one behind would answer done for a file still listed.
    fn delete(&self, id: &str) -> Result<(), String> {
        require_safe(id, "role id").map_err(|refused| refused.to_string())?;
        remove_all(&self.root, id).map_err(|e| e.to_string())
    }
}

/// The catalog's last read cannot reserve the name. Publish a complete
/// file in one no-replace operation, even if another writer got there first.
fn create(root: &Path, id: &str, path: &Path, bytes: &[u8]) -> io::Result<WriteStatus> {
    fs::create_dir_all(root)?;
    let mut pending = NamedTempFile::new_in(root)?;
    pending.write_all(bytes)?;
    pending.as_file().sync_all()?;
    // On a case-sensitive disk a late docs.JSON would be shadowed by
    // docs.json. The exact destination still needs the atomic check below.
    if role_files(root)?.iter().any(|(other, found)| other != path && found.id.eq_ignore_ascii_case(id)) {
        return Ok(WriteStatus::AlreadyExists);
    }
    match pending.persist_noclobber(path) {
        Ok(_) => Ok(WriteStatus::Applied),
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => Ok(WriteStatus::AlreadyExists),
        Err(e) => Err(e.error),
    }
}

fn remove_all(root: &Path, id: &str) -> io::Result<()> {
    for path in files_of(role_files(root)?, id) {
        if let Err(e) = fs::remove_file(path) {
            if e.kind() != ErrorKind::NotFound {
                return Err(e);
            }
        }
    }
    Ok(())
}

/// One file of the folder that is a role's.
struct Found {
    id: String,
    /// The extension is spelled `json` exactly.
    plain: bool,
}

/// Every role file of the folder, by path. Only `<id>.json` FILES with a
/// path-safe stem are role files, the extension in any spelling; the rest —
/// an editor's backup, a write's `.tmp`, a directory that happens to end in
/// .json — is not a role, and could never be written or removed as one. No
/// folder yet holds no files — it appears with the first write.
fn role_files(root: &Path) -> io::Result<Vec<(PathBuf, Found)>> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(extension) = path.extension().and_then(|ext| ext.to_str()).filter(|ext| ext.eq_ignore_ascii_case("json")) else {
            continue;
        };
        let plain = extension == "json";
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()).filter(|stem| is_safe_segment(stem)).map(str::to_string) else {
            continue;
        };
        if path.is_file() {
            files.push((path, Found { id, plain }));
        }
    }
    Ok(files)
}

/// The files of `id`, every spelling of the extension.
fn files_of(files: Vec<(PathBuf, Found)>, id: &str) -> Vec<PathBuf> {
    files.into_iter().filter(|(_, found)| found.id == id).map(|(path, _)| path).collect()
}

/// The file that stands for each id, by id. Where a volume tells spellings
/// apart and two files give one id, the one spelled `.json` stands: it is
/// the file a write puts down.
fn standing(files: Vec<(PathBuf, Found)>) -> BTreeMap<String, PathBuf> {
    let mut kept: BTreeMap<String, (bool, PathBuf)> = BTreeMap::new();
    for (path, found) in files {
        if kept.get(&found.id).is_none_or(|(plain, _)| !plain && found.plain) {
            kept.insert(found.id, (found.plain, path));
        }
    }
    kept.into_iter().map(|(id, (_, path))| (id, path)).collect()
}

fn list(root: &Path) -> io::Result<Vec<RoleFile>> {
    // The bytes as they are: a hand edit in the wrong encoding is a file the
    // domain names and offers to delete, not one that is silently absent
    // while its built-in stand-in invites an overwrite. A file that cannot be
    // read at all fails the read — the machine writes nothing over what it
    // could not see.
    standing(role_files(root)?).into_iter().map(|(id, path)| Ok(RoleFile { id, bytes: fs::read(&path)? })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> (tempfile::TempDir, RoleDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("roles");
        (tmp, RoleDir::new(&root), root)
    }

    fn ids(folder: &RoleDir) -> Vec<String> {
        folder.read().unwrap().into_iter().map(|file| file.id).collect()
    }

    #[test]
    fn a_folder_not_made_yet_holds_no_files() {
        let (_tmp, folder, _) = folder();
        assert_eq!(folder.read().unwrap(), Vec::new());
    }

    #[test]
    fn puts_reads_and_deletes_one_role_by_its_file() {
        let (_tmp, folder, root) = folder();
        folder.put("docs", "{}", PutMode::Create).unwrap();
        folder.put("docs", "{\"label\":\"Docs\"}", PutMode::Edit).unwrap();
        folder.put("buddy", "{}", PutMode::Create).unwrap();
        assert_eq!(ids(&folder), ["buddy", "docs"], "by id, the id from the file's name");
        assert_eq!(fs::read_to_string(root.join("docs.json")).unwrap(), "{\"label\":\"Docs\"}");
        folder.delete("docs").unwrap();
        assert_eq!(ids(&folder), ["buddy"]);
        folder.delete("docs").unwrap();
    }

    #[test]
    fn refuses_an_unsafe_id_before_touching_the_disk() {
        let (_tmp, folder, root) = folder();
        assert_eq!(folder.put("../escape", "{}", PutMode::Create), Err(r#"unsafe role id: "../escape""#.into()));
        assert!(folder.delete("a/b").is_err());
        assert!(!root.exists());
    }

    #[test]
    fn reads_only_json_files_with_a_safe_name() {
        let (_tmp, folder, root) = folder();
        folder.put("docs", "{}", PutMode::Create).unwrap();
        fs::write(root.join("notes.txt"), "not a role").unwrap();
        fs::write(root.join("dotted.name.json"), "{}").unwrap();
        fs::write(root.join(".briefed"), "0").unwrap();
        fs::create_dir(root.join("stray.json")).unwrap();
        assert_eq!(ids(&folder), ["docs"]);
    }

    #[test]
    fn bytes_that_are_not_text_are_read_as_they_are() {
        let (_tmp, folder, root) = folder();
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("binary.json"), [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(folder.read().unwrap(), [RoleFile { id: "binary".into(), bytes: vec![0xff, 0xfe, 0x00] }]);
    }

    #[test]
    fn a_role_file_s_extension_is_read_in_any_spelling() {
        let (_tmp, folder, root) = folder();
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("docs.JSON"), "{}").unwrap();
        assert_eq!(folder.read().unwrap(), [RoleFile { id: "docs".into(), bytes: b"{}".to_vec() }]);
        folder.delete("docs").unwrap();
        assert_eq!(folder.read().unwrap(), [], "a removal leaves no spelling of the file behind");
    }

    /// Two files of one id stand side by side only on a volume that tells
    /// spellings apart, which the machine these tests run on may not be —
    /// so the choice is held on the listing itself.
    fn two_spellings(plain_first: bool) -> Vec<(PathBuf, Found)> {
        let upper = (PathBuf::from("docs.JSON"), Found { id: "docs".into(), plain: false });
        let plain = (PathBuf::from("docs.json"), Found { id: "docs".into(), plain: true });
        let other = (PathBuf::from("zeta.Json"), Found { id: "zeta".into(), plain: false });
        if plain_first {
            vec![plain, upper, other]
        } else {
            vec![upper, plain, other]
        }
    }

    #[test]
    fn of_two_files_that_give_one_id_the_one_spelled_json_stands() {
        for plain_first in [true, false] {
            let kept = standing(two_spellings(plain_first));
            assert_eq!(kept.get("docs"), Some(&PathBuf::from("docs.json")), "listed plain first: {plain_first}");
            assert_eq!(kept.get("zeta"), Some(&PathBuf::from("zeta.Json")));
        }
    }

    #[test]
    fn the_files_of_an_id_are_every_spelling_of_it() {
        assert_eq!(files_of(two_spellings(false), "docs"), [PathBuf::from("docs.JSON"), PathBuf::from("docs.json")]);
    }

    #[test]
    fn a_folder_that_cannot_be_read_fails_the_read() {
        let (_tmp, folder, root) = folder();
        fs::write(&root, "a file where the folder should be").unwrap();
        assert!(folder.read().is_err());
    }
}

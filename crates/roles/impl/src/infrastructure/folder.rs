//! The role folder on disk, behind [`RoleFolder`]: `<root>/<id>.json`, one
//! file per role. It moves bytes and refuses unsafe path segments, nothing
//! more — what the bytes mean is the domain's.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use keepdeck_fs::{is_safe_segment, require_safe, write_atomic};

use crate::domain::file::RoleFile;
use crate::domain::machine::RoleFolder;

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

    fn put(&self, id: &str, content: &str) -> Result<(), String> {
        write_atomic(&self.file(id)?, content.as_bytes()).map_err(|e| e.to_string())
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        match fs::remove_file(self.file(id)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn list(root: &Path) -> io::Result<Vec<RoleFile>> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        // No folder yet holds no files — it appears with the first write.
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        // Only `<id>.json` FILES with a path-safe stem are role files; the
        // rest — an editor's backup, a write's `.tmp`, a directory that
        // happens to end in .json, the stored fingerprint — is not a role,
        // and could never be written or removed as one.
        if !path.is_file() || path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()).filter(|stem| is_safe_segment(stem)) else {
            continue;
        };
        // The bytes as they are: a hand edit in the wrong encoding is a file
        // the domain names and offers to delete, not one that is silently
        // absent while its built-in stand-in invites an overwrite. A file
        // that cannot be read at all fails the read — the machine writes
        // nothing over what it could not see.
        files.push(RoleFile { id: id.to_string(), bytes: fs::read(&path)? });
    }
    files.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(files)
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
        folder.put("docs", "{\"label\":\"Docs\"}").unwrap();
        folder.put("buddy", "{}").unwrap();
        assert_eq!(ids(&folder), ["buddy", "docs"], "by id, the id from the file's name");
        assert_eq!(fs::read_to_string(root.join("docs.json")).unwrap(), "{\"label\":\"Docs\"}");
        folder.delete("docs").unwrap();
        assert_eq!(ids(&folder), ["buddy"]);
        folder.delete("docs").unwrap();
    }

    #[test]
    fn refuses_an_unsafe_id_before_touching_the_disk() {
        let (_tmp, folder, root) = folder();
        assert_eq!(folder.put("../escape", "{}"), Err(r#"unsafe role id: "../escape""#.into()));
        assert!(folder.delete("a/b").is_err());
        assert!(!root.exists());
    }

    #[test]
    fn reads_only_json_files_with_a_safe_name() {
        let (_tmp, folder, root) = folder();
        folder.put("docs", "{}").unwrap();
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
    fn a_folder_that_cannot_be_read_fails_the_read() {
        let (_tmp, folder, root) = folder();
        fs::write(&root, "a file where the folder should be").unwrap();
        assert!(folder.read().is_err());
    }
}

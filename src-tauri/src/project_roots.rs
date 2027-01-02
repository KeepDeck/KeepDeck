//! One-time move of the project directories that earlier builds named for
//! workspaces. Each tree is renamed whole where it stands, so what the MCP
//! accounts prove by device and inode stays true and no file in it is
//! rewritten. Where both names are there, nothing is merged or replaced.
//!
//! Runs in setup before anything uses these trees: the first write would make
//! the new name beside the old one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The former name of [`crate::plugin_projects`]' root.
const FORMER_PLUGIN_ROOT: &str = "plugin-workspaces";

pub(crate) fn run() -> io::Result<()> {
    match crate::paths::keepdeck_home() {
        Some(home) => migrate(&home),
        None => Ok(()),
    }
}

/// Where `plugin_id`'s directory for `project_id` was. Links planted into it
/// keep pointing there until they are planted again, and are still ours.
pub(crate) fn former_plugin_dir(home: &Path, plugin_id: &str, project_id: &str) -> PathBuf {
    home.join(FORMER_PLUGIN_ROOT).join(plugin_id).join(project_id)
}

fn migrate(home: &Path) -> io::Result<()> {
    for (old, new) in [
        ("skills/library/ws", "skills/library/project"),
        ("mcp/library/ws", "mcp/library/project"),
        ("artifacts/ws", "artifacts/project"),
        (FORMER_PLUGIN_ROOT, "plugin-projects"),
    ] {
        move_tree(&home.join(old), &home.join(new))?;
    }
    Ok(())
}

/// `old` becomes `new`; done already when `old` is not there.
fn move_tree(old: &Path, new: &Path) -> io::Result<()> {
    let both = || format!("moving {} to {}", old.display(), new.display());
    let failed = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", both()));
    let there = |path: &Path| match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(failed(e)),
    };
    if !there(old)? {
        return Ok(());
    }
    // A rename would silently replace an empty directory.
    if there(new)? {
        let why = format!("{}: both are there, neither was changed", both());
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, why));
    }
    fs::rename(old, new).map_err(failed)?;
    let parent = new.parent().expect("a tree under the home has a parent");
    fs::File::open(parent).and_then(|dir| dir.sync_all()).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn every_tree_moves_whole_with_its_files_as_they_were() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let files = [
            ("skills/library/ws/ws-1/review/SKILL.md", "skills/library/project/ws-1/review/SKILL.md"),
            ("mcp/library/ws/ws-1/.oauth/grant", "mcp/library/project/ws-1/.oauth/grant"),
            ("artifacts/ws/ws-2/page/manifest.json", "artifacts/project/ws-2/page/manifest.json"),
            ("plugin-workspaces/p.agent/ws-2/conf", "plugin-projects/p.agent/ws-2/conf"),
        ];
        // What the accounts prove a sign-in by.
        let inodes: Vec<u64> = files
            .iter()
            .map(|(old, _)| {
                write(&home.join(old), old);
                fs::metadata(home.join(old)).unwrap().ino()
            })
            .collect();
        let scope = fs::metadata(home.join("mcp/library/ws/ws-1")).unwrap().ino();

        migrate(home).unwrap();
        migrate(home).expect("a second launch finds nothing to move");

        for ((old, new), inode) in files.iter().zip(inodes) {
            assert_eq!(fs::read_to_string(home.join(new)).unwrap(), *old);
            assert_eq!(fs::metadata(home.join(new)).unwrap().ino(), inode, "{new}");
            assert!(!home.join(old).exists(), "{old}");
        }
        assert_eq!(fs::metadata(home.join("mcp/library/project/ws-1")).unwrap().ino(), scope);
    }

    #[test]
    fn where_both_names_are_there_both_stay_and_a_later_launch_finishes() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        write(&home.join("skills/library/ws/ws-1/kept"), "skill");
        write(&home.join("mcp/library/ws/ws-1/old.json"), "old");
        // Even an empty directory, which a bare rename would replace.
        fs::create_dir_all(home.join("mcp/library/project")).unwrap();

        let refused = migrate(home).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert!(home.join("mcp/library/ws/ws-1/old.json").exists());
        assert_eq!(fs::read_dir(home.join("mcp/library/project")).unwrap().count(), 0);

        fs::remove_dir(home.join("mcp/library/project")).unwrap();
        migrate(home).unwrap();
        assert!(home.join("mcp/library/project/ws-1/old.json").exists());
        assert!(home.join("skills/library/project/ws-1/kept").exists());
    }
}

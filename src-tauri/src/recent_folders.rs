//! Recent folders for the welcome screen, grouped by the main checkout.
//! A folder outside a repository stands on its own. Exclude missing paths,
//! the filesystem root and the home directory.
use std::path::Path;

use keepdeck_index::FolderActivity;
use serde::Serialize;
use tauri::State;

use crate::history::{with_index, HistoryIndex};

/// One entry in the recent folders list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentFolder {
    /// The resolved folder — the main checkout, for a repository.
    pub root: String,
    /// Sessions in it and in every folder that is part of it.
    pub sessions: i64,
    /// The newest of those sessions' last activity (the index's `mtime`).
    pub last_at: i64,
}

/// Group activity by the root returned by `root_of`, which returns
/// `None` for one no longer there. Roots in `excluded`
/// (`/`, the home folder) are dropped. Newest first, then by folder.
pub fn fold_folders(
    folders: &[FolderActivity],
    root_of: impl Fn(&str) -> Option<String>,
    excluded: &[String],
) -> Vec<RecentFolder> {
    let mut recent: Vec<RecentFolder> = Vec::new();
    for folder in folders {
        let Some(root) = root_of(&folder.cwd) else {
            continue;
        };
        if excluded.contains(&root) {
            continue;
        }
        match recent.iter_mut().find(|entry| entry.root == root) {
            Some(entry) => {
                entry.sessions += folder.sessions;
                entry.last_at = entry.last_at.max(folder.last_mtime);
            }
            None => recent.push(RecentFolder {
                root,
                sessions: folder.sessions,
                last_at: folder.last_mtime,
            }),
        }
    }
    recent.sort_by(|a, b| b.last_at.cmp(&a.last_at).then_with(|| a.root.cmp(&b.root)));
    recent
}

/// The list, and the home folder its paths may be shown under.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentFolders {
    pub home: Option<String>,
    pub folders: Vec<RecentFolder>,
}

/// Every folder agents have worked in, newest first ([`fold_folders`]).
/// `(async)`: it reads the index and a `.git` per folder — off the main
/// thread.
#[tauri::command(async)]
pub fn recent_folders(state: State<'_, HistoryIndex>) -> Result<RecentFolders, String> {
    let folders = with_index(&state, |index| index.folder_activity())?;
    // Resolved like every other folder, so the two compare.
    let home = std::env::var_os("HOME")
        .map(|home| std::fs::canonicalize(&home).unwrap_or_else(|_| home.into()))
        .map(|home| home.to_string_lossy().trim_end_matches('/').to_string());
    let mut excluded = vec!["/".to_string()];
    excluded.extend(home.clone());
    Ok(RecentFolders {
        folders: fold_folders(&folders, root_of, &excluded),
        home,
    })
}

/// A folder's root, or `None` when it is no longer a folder on disk —
/// `folder_root` cannot resolve what is not there, nor look for a
/// repository below a file.
fn root_of(cwd: &str) -> Option<String> {
    let root = keepdeck_git::folder::folder_root(Path::new(cwd)).ok()?;
    Some(root.to_string_lossy().into_owned())
}

#[cfg(test)]
mod root_of_tests {
    use super::root_of;

    #[test]
    fn a_folder_on_disk_is_its_root_and_one_gone_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let here = std::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(
            root_of(&here.to_string_lossy()),
            Some(here.to_string_lossy().into_owned())
        );
        let file = here.join("a-file");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(root_of(&file.to_string_lossy()), None);
        assert_eq!(root_of(&here.join("gone").to_string_lossy()), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(cwd: &str, sessions: i64, last_mtime: i64) -> FolderActivity {
        FolderActivity {
            cwd: cwd.into(),
            sessions,
            last_mtime,
        }
    }

    fn recent_folder(root: &str, sessions: i64, last_at: i64) -> RecentFolder {
        RecentFolder {
            root: root.into(),
            sessions,
            last_at,
        }
    }

    /// The roots as a test lays them out: a worktree and a subfolder of
    /// `/repo`, a folder gone from disk, and folders that are their own.
    fn root_of(cwd: &str) -> Option<String> {
        match cwd {
            "/wt/repo-1" | "/repo/src" | "/repo" => Some("/repo".into()),
            "/wt/gone" => None,
            other => Some(other.into()),
        }
    }

    #[test]
    fn gathers_every_folder_of_a_root_its_sessions_summed_its_newest_kept() {
        // In no particular order: the newest of a root's folders is
        // not necessarily the first one met.
        let folders = [
            folder("/repo", 3, 10),
            folder("/notes", 2, 50),
            folder("/wt/repo-1", 5, 90),
            folder("/repo/src", 1, 40),
        ];
        assert_eq!(
            fold_folders(&folders, root_of, &[]),
            vec![recent_folder("/repo", 9, 90), recent_folder("/notes", 2, 50)]
        );
    }

    #[test]
    fn drops_a_folder_gone_from_disk_and_what_is_no_recent_folder() {
        let folders = [
            folder("/wt/gone", 7, 99),
            folder("/Users/me", 4, 80),
            folder("/", 1, 70),
            folder("/notes", 1, 10),
        ];
        assert_eq!(
            fold_folders(&folders, root_of, &["/".into(), "/Users/me".into()]),
            vec![recent_folder("/notes", 1, 10)]
        );
    }

    #[test]
    fn orders_newest_first_and_a_tie_by_folder() {
        let folders = [
            folder("/b", 1, 10),
            folder("/a", 1, 10),
            folder("/c", 1, 20),
        ];
        assert_eq!(
            fold_folders(&folders, root_of, &[]),
            vec![
                recent_folder("/c", 1, 20),
                recent_folder("/a", 1, 10),
                recent_folder("/b", 1, 10)
            ]
        );
    }
}

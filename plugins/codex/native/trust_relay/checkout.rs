//! Which saved decisions the Codex server consults for a folder, found the
//! way it finds them: a port of `codex-rs/git-utils/src/trust.rs`
//! (`resolve_root_git_project_for_trust`, rust-v0.179.0). It reads files and
//! never runs git, so neither git's environment nor a layout git would accept
//! but Codex would not can lead the relay to trust more than the server.
//! KeepDeck's own `keepdeck_git::project::project_root` answers a nearby
//! question by its own rules (a bare repository named `.git`, for one); only
//! the server's rules may decide what the relay saves.
use std::fs;
use std::path::{Path, PathBuf};

/// The size Codex reads a git pointer file up to.
const MAX_METADATA_FILE: u64 = 64 * 1024;

/// The folders whose saved decision the server applies to a folder, in its
/// order, spelled as it spells them.
#[derive(Debug, PartialEq)]
pub(super) struct Lineage {
    /// The folder as asked, without `.` or `..`.
    pub cwd: PathBuf,
    /// Its checkout: the folder or an ancestor of it. None outside git.
    pub checkout: Option<PathBuf>,
    /// The main checkout, as a worktree's registration names it. None for a
    /// layout Codex does not accept: only the checkout's own decision counts.
    pub root: Option<PathBuf>,
}

impl Lineage {
    /// The project keys the server looks up, in its order (config loader
    /// decision_for_dir): each folder's canonical path, then its spelling.
    /// A key matches only as written.
    pub fn keys(&self) -> Vec<String> {
        std::iter::once(&self.cwd)
            .chain(&self.checkout)
            .chain(&self.root)
            .flat_map(|path| {
                let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
                let spelled = (&canonical != path).then(|| path.clone());
                [Some(canonical), spelled]
            })
            .flatten()
            .filter_map(|path| path.to_str().map(str::to_owned))
            .collect()
    }
}

/// The lineage of a folder. None for a relative path or a file.
pub(super) fn lineage(cwd: &Path) -> Option<Lineage> {
    if !cwd.is_absolute() {
        return None;
    }
    let cwd = lexical(cwd);
    if !fs::metadata(&cwd).ok()?.is_dir() {
        return None;
    }
    let checkout = find_checkout(&cwd);
    let root = checkout.as_deref().and_then(validate_checkout);
    Some(Lineage {
        cwd,
        checkout,
        root,
    })
}

/// An absolute path without `.` and `..`, resolved by name as Codex's
/// AbsolutePathBuf does, not through the file system.
fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other.as_os_str()),
        }
    }
    normal
}

/// A path's metadata through links, and whether the path is a link itself.
fn metadata(path: &Path) -> Option<(fs::Metadata, bool)> {
    let link = fs::symlink_metadata(path).ok()?.file_type().is_symlink();
    Some((fs::metadata(path).ok()?, link))
}

/// The nearest folder at or above `cwd` that holds a `.git` file, or a
/// `.git` folder with a HEAD.
fn find_checkout(cwd: &Path) -> Option<PathBuf> {
    cwd.ancestors()
        .find(|candidate| match metadata(&candidate.join(".git")) {
            Some((git, _)) => !git.is_dir() || candidate.join(".git/HEAD").exists(),
            None => false,
        })
        .map(Path::to_path_buf)
}

/// The main checkout a checkout belongs to: itself when its `.git` is a
/// folder, else the main checkout of the linked worktree it is registered as.
fn validate_checkout(checkout: &Path) -> Option<PathBuf> {
    let dot_git = checkout.join(".git");
    let (meta, link) = metadata(&dot_git)?;
    if meta.is_dir() {
        return Some(checkout.to_path_buf());
    }
    if !meta.is_file() || link || meta.len() > MAX_METADATA_FILE {
        return None;
    }
    let git_dir = read_gitdir_file(&dot_git)?;
    let (meta, link) = metadata(&git_dir)?;
    if !meta.is_dir() || link {
        return None;
    }
    let canonical_git_dir = git_dir.canonicalize().ok()?;
    let worktrees = canonical_git_dir.parent()?;
    if worktrees.file_name()? != "worktrees" {
        return None;
    }
    let common_dir = worktrees.parent()?;
    let back = read_metadata_file(&canonical_git_dir.join("gitdir"))?;
    let back = canonical_git_dir.join(non_empty(&back)?);
    if back.file_name()? != ".git" {
        return None;
    }
    let commondir = read_metadata_file(&canonical_git_dir.join("commondir"))?;
    let linked_common_dir = canonical_git_dir.join(non_empty(&commondir)?);
    // Compare checkout folders, not the .git entries: a swapped .git link
    // must never make an unrelated checkout the registered one.
    if back.parent()?.canonicalize().ok()? != checkout.canonicalize().ok()?
        || linked_common_dir.canonicalize().ok()? != common_dir
    {
        return None;
    }
    // The main checkout must own the common folder. One made with
    // --separate-git-dir has a .git pointer of its own.
    let main_root = git_dir.parent()?.parent()?.parent()?;
    let main_dot_git = main_root.join(".git");
    let (meta, _) = metadata(&main_dot_git)?;
    let main_git_dir = if meta.is_dir() {
        main_dot_git
    } else {
        read_gitdir_file(&main_dot_git)?
    };
    (main_git_dir.canonicalize().ok()? == common_dir).then(|| main_root.to_path_buf())
}

fn read_gitdir_file(path: &Path) -> Option<PathBuf> {
    let contents = read_metadata_file(path)?;
    let target = contents.trim_ascii().strip_prefix(b"gitdir:")?;
    Some(path.parent()?.join(non_empty(target)?))
}

fn read_metadata_file(path: &Path) -> Option<Vec<u8>> {
    let (meta, link) = metadata(path)?;
    if !meta.is_file() || link || meta.len() > MAX_METADATA_FILE {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    (bytes.len() as u64 <= MAX_METADATA_FILE).then_some(bytes)
}

fn non_empty(bytes: &[u8]) -> Option<&Path> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = bytes.trim_ascii();
    (!bytes.is_empty()).then(|| Path::new(std::ffi::OsStr::from_bytes(bytes)))
}

#[cfg(test)]
pub(in super::super) mod tests {
    use super::*;
    use std::process::Command;

    pub(in super::super::super) struct Repo {
        _dir: tempfile::TempDir,
        /// A link to `parent`: the same folders by another spelling.
        pub linked: PathBuf,
        pub parent: PathBuf,
        pub root: PathBuf,
        pub worktree: PathBuf,
    }

    pub(in super::super::super) fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args([
                "-c",
                "user.name=KeepDeck",
                "-c",
                "user.email=test@keepdeck.invalid",
            ])
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    /// `<parent>/repo` with one commit, `<parent>/worktree` linked to it, and
    /// a `sub` folder in each. All paths canonical but `linked`.
    pub(in super::super::super) fn repo() -> Repo {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let parent = dir.path().canonicalize().unwrap().join("real");
        fs::create_dir(&parent).unwrap();
        let linked = dir.path().join("linked");
        std::os::unix::fs::symlink(&parent, &linked).unwrap();
        let root = parent.join("repo");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["commit", "-q", "--allow-empty", "-m", "init"]);
        git(
            &root,
            &["worktree", "add", "-q", "../worktree", "-b", "worktree"],
        );
        let worktree = parent.join("worktree");
        fs::create_dir(root.join("sub")).unwrap();
        fs::create_dir(worktree.join("sub")).unwrap();
        Repo {
            _dir: dir,
            linked,
            parent,
            root,
            worktree,
        }
    }

    fn of(cwd: &Path, checkout: &Path, root: &Path) -> Option<Lineage> {
        Some(Lineage {
            cwd: cwd.into(),
            checkout: Some(checkout.into()),
            root: Some(root.into()),
        })
    }

    /// The lineage of a checkout Codex finds no main checkout for.
    fn alone(cwd: &Path) -> Option<Lineage> {
        Some(Lineage {
            cwd: cwd.into(),
            checkout: Some(cwd.into()),
            root: None,
        })
    }

    #[test]
    fn a_worktree_or_a_subfolder_inherits_from_its_main_checkout() {
        let Repo {
            _dir,
            linked,
            parent,
            root,
            worktree,
        } = repo();
        assert_eq!(lineage(&worktree), of(&worktree, &worktree, &root));
        let sub = worktree.join("sub");
        assert_eq!(lineage(&sub), of(&sub, &worktree, &root));
        assert_eq!(lineage(&sub.join("../sub/.")), of(&sub, &worktree, &root));
        assert_eq!(
            lineage(&root.join("sub")),
            of(&root.join("sub"), &root, &root)
        );
        assert_eq!(lineage(&root), of(&root, &root, &root));
        assert_eq!(lineage(&root.join("sub/..")), of(&root, &root, &root));
        assert_eq!(
            lineage(&parent),
            Some(Lineage {
                cwd: parent.clone(),
                checkout: None,
                root: None
            })
        );
        assert_eq!(lineage(&parent.join("missing")), None);
        assert_eq!(lineage(Path::new("worktree")), None);
        fs::write(worktree.join("file"), "").unwrap();
        assert_eq!(lineage(&worktree.join("file")), None);
        // Through a link the folder and its checkout keep the asked
        // spelling; the main checkout is the registration's.
        let spelled = linked.join("worktree/sub");
        assert_eq!(
            lineage(&spelled),
            of(&spelled, &linked.join("worktree"), &root)
        );
    }

    #[test]
    fn the_server_looks_each_folder_up_canonical_first_then_as_spelled() {
        let Repo {
            _dir,
            linked,
            root,
            worktree,
            ..
        } = repo();
        let spelled = linked.join("worktree");
        let found = lineage(&spelled).unwrap();
        // Git registers the main checkout by its real path: one key.
        let expected = [&worktree, &spelled, &worktree, &spelled, &root].map(|path| text(path));
        assert_eq!(found.keys(), expected);
    }

    fn text(path: &Path) -> String {
        path.to_str().unwrap().to_owned()
    }

    #[test]
    fn a_worktree_of_a_checkout_with_its_git_dir_elsewhere_inherits_nothing_as_in_codex() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let root = parent.join("repo");
        fs::create_dir(&root).unwrap();
        git(
            &root,
            &[
                "init",
                "-q",
                "--separate-git-dir",
                parent.join("store.git").to_str().unwrap(),
            ],
        );
        git(&root, &["commit", "-q", "--allow-empty", "-m", "init"]);
        git(
            &root,
            &["worktree", "add", "-q", "../worktree", "-b", "worktree"],
        );
        // Codex takes the common folder's parent for the main checkout: here
        // a folder with no .git, so it saves nothing for this worktree.
        let worktree = parent.join("worktree");
        assert_eq!(lineage(&worktree), alone(&worktree));
    }

    #[test]
    fn layouts_git_accepts_but_codex_does_not_inherit_nothing() {
        let Repo {
            _dir,
            parent,
            root,
            worktree,
            ..
        } = repo();
        // A folder pointing into the trusted repository with a .git file of
        // its own making.
        let crafted = parent.join("crafted");
        fs::create_dir_all(crafted.join(".gd")).unwrap();
        fs::write(crafted.join(".gd/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            crafted.join(".gd/commondir"),
            root.join(".git").to_str().unwrap(),
        )
        .unwrap();
        fs::write(crafted.join(".git"), "gitdir: ./.gd\n").unwrap();
        assert_eq!(lineage(&crafted), alone(&crafted));
        // A worktree moved by hand: its registration names another folder.
        let moved = parent.join("moved");
        fs::rename(&worktree, &moved).unwrap();
        assert_eq!(lineage(&moved), alone(&moved));
        // A .git link in place of the pointer file.
        let linked = parent.join("linked");
        fs::create_dir(&linked).unwrap();
        std::os::unix::fs::symlink(moved.join(".git"), linked.join(".git")).unwrap();
        assert_eq!(lineage(&linked), alone(&linked));
    }

    #[test]
    fn a_bare_repository_or_a_submodule_inherits_nothing() {
        let Repo {
            _dir,
            parent,
            root,
            ..
        } = repo();
        let bare = parent.join("bare.git");
        git(
            &parent,
            &["clone", "-q", "--bare", root.to_str().unwrap(), "bare.git"],
        );
        git(
            &bare,
            &["worktree", "add", "-q", "../from-bare", "-b", "from-bare"],
        );
        let from_bare = parent.join("from-bare");
        assert_eq!(lineage(&from_bare), alone(&from_bare));
        let host = parent.join("host");
        fs::create_dir(&host).unwrap();
        git(&host, &["init", "-q"]);
        git(
            &host,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                root.to_str().unwrap(),
                "module",
            ],
        );
        // The submodule's own decision is its checkout's, not the host's.
        let module = host.join("module");
        assert_eq!(lineage(&module), alone(&module));
    }
}

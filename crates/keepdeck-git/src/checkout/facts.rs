use super::{Checkout, Directory};
use crate::layout::{discover, Layout};
use crate::operation::worktree::{self, Registration};
use crate::GitError;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Main,
    Linked,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Facts {
    pub selected: PathBuf,
    pub layout: Layout,
    pub kind: Kind,
    pub registrations: Vec<Registration>,
}

#[derive(Debug)]
pub enum FactsError {
    DirectoryUnavailable,
    Git(GitError),
    Incomplete(worktree::Error),
}

/// Read a verified checkout and its complete worktree inventory. An available
/// directory outside Git returns `None`. Results describe one observation of
/// disk state. The caller must recheck before acting on them.
pub fn read_facts(requested: &Path) -> Result<Option<Facts>, FactsError> {
    let Some(checkout) = capture_if_present(requested)? else {
        return Ok(None);
    };
    let registrations =
        worktree::verified_registrations(&checkout).map_err(FactsError::Incomplete)?;
    let layout = checkout.layout();
    let selected = registrations
        .iter()
        .find(|row| row.path == layout.root && row.private == layout.private && !row.bare)
        .ok_or(FactsError::Incomplete(worktree::Error::Changed))?;
    let kind = if selected.main {
        Kind::Main
    } else {
        Kind::Linked
    };
    checkout.verify().map_err(FactsError::Git)?;
    Ok(Some(Facts {
        selected: checkout.selected().to_owned(),
        layout: layout.clone(),
        kind,
        registrations,
    }))
}

/// Open a verified checkout if Git is present, leaving registration reads
/// to the caller. A reachable directory outside Git returns `None`.
pub fn open_if_present(requested: &Path) -> Result<Option<Checkout>, FactsError> {
    let checkout = capture_if_present(requested)?;
    if let Some(checkout) = &checkout {
        checkout.verify().map_err(FactsError::Git)?;
    }
    Ok(checkout)
}

fn capture_if_present(requested: &Path) -> Result<Option<Checkout>, FactsError> {
    if !requested.is_absolute() {
        return Err(FactsError::DirectoryUnavailable);
    }
    let selected = Directory::open(requested).map_err(|_| FactsError::DirectoryUnavailable)?;
    // Git uses the same exit status outside a repository and when discovery
    // fails. Establish absence on disk before asking Git to resolve a layout.
    if !selected.path.ancestors().any(has_git_markers) {
        if !selected.selected_at(requested) {
            return Err(FactsError::DirectoryUnavailable);
        }
        return Ok(None);
    }
    let layout = discover(&selected.path).map_err(FactsError::Git)?;
    // Git can skip a broken .git directory and find a checkout above it.
    if selected
        .path
        .ancestors()
        .take_while(|dir| *dir != layout.root)
        .any(|dir| has_entry(dir, ".git"))
    {
        return Err(FactsError::Incomplete(worktree::Error::Changed));
    }
    Checkout::with_layout(requested, selected, layout)
        .map(Some)
        .map_err(FactsError::Git)
}

// Inspect names only. A dangling symlink or an inaccessible marker also
// prevents us from proving that there is no repository here.
fn has_entry(dir: &Path, name: &str) -> bool {
    !fs::symlink_metadata(dir.join(name)).is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

fn has_git_markers(dir: &Path) -> bool {
    if has_entry(dir, ".git") || has_entry(dir, "commondir") {
        return true;
    }
    let objects = has_entry(dir, "objects");
    let refs = has_entry(dir, "refs");
    // Bare repositories and Git administrative directories can lack .git.
    // Keep an incomplete one with a missing HEAD in the Git probe as well.
    (objects && refs) || (has_entry(dir, "HEAD") && (objects || refs || has_entry(dir, "config")))
}

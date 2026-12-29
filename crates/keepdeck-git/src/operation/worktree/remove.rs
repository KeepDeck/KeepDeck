use super::{Checkout, Error, Plan};
use crate::{head, operation::plan, refs};

/// Removing the registration also drops its private HEAD and reflog.
/// Only a direct shared ref can keep that history independently.
pub(super) fn check_head(checkout: &Checkout, removal: &Plan) -> Result<(), Error> {
    if !head::is_commit_sha(&removal.head) {
        return Err(Error::Changed);
    }
    let root = checkout.selected();
    let refs = refs::read(root)?;
    if let Some(branch) = &removal.branch {
        plan::direct(&refs, &format!("refs/heads/{branch}"), &removal.head)?;
        return Ok(());
    }
    plan::check_history(checkout)?;
    let tips = refs
        .iter()
        .filter(|r| r.symbolic.is_none())
        .filter(|r| r.name.starts_with(b"refs/heads/") || r.name.starts_with(b"refs/tags/"))
        .filter_map(|r| r.commit.as_deref());
    if !plan::reachable(root, &removal.head, tips)? {
        return Err(Error::Unsupported);
    }
    Ok(())
}

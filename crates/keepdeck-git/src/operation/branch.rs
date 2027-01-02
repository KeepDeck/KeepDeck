//! Local branch changes under the caller's repository lock. A preview is
//! process-local evidence, never authority to run an arbitrary Git command.
pub(crate) mod worktrees;

use super::control::{self, Outcome};
use super::{exists, fingerprint, git, oid, plan, Operation};
use crate::checkout::Checkout;
use crate::refs::{self, transaction, Reference};
use crate::{cmd, compare, guard, head, reflog, snapshot, status, GitError};
use keepdeck_fs::beneath::{open_dir, stat_beneath, Kind};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum Action {
    Create { name: String },
    Restore { name: String },
    Rename { name: String },
    Delete,
    Switch,
    Detach,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Busy,
    Unsupported,
    ExternalFilter,
    Unavailable,
    Dirty,
    InvalidName,
    Exists,
    Active,
    Unmerged,
    /// Only a unique registration can identify a worktree to visit.
    Occupied(Option<Occupant>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Occupant {
    path: PathBuf,
    listing: u64,
}

impl Occupant {
    /// Resolve only for a user-facing preview. Ordinary ref guards never
    /// inspect another worktree. A changed listing loses the shortcut.
    pub fn worktree_id(&self, checkout: &Checkout) -> Option<String> {
        let (rows, listing) = super::worktree::read(checkout).ok()?;
        if self.listing != listing {
            return None;
        }
        rows.into_iter()
            .find(|row| row.path == self.path && !row.bare && !row.prunable)
            .map(|row| row.id)
    }
}

use Error::*;

impl From<GitError> for Error {
    fn from(_: GitError) -> Self {
        Unavailable
    }
}

impl From<transaction::Error> for Error {
    fn from(error: transaction::Error) -> Self {
        match error {
            transaction::Error::Refused => Changed,
            transaction::Error::Unsupported => Unsupported,
            _ => Unavailable,
        }
    }
}

impl From<control::Error> for Error {
    fn from(value: control::Error) -> Self {
        match value {
            control::Error::Changed => Changed,
            control::Error::Unavailable => Unavailable,
            control::Error::Busy | control::Error::Unresolved => Busy,
            control::Error::Unsupported => Unsupported,
            control::Error::ExternalFilter => ExternalFilter,
            control::Error::Dirty => Dirty,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub head: Option<String>,
    pub branch: Option<String>,
    pub target: String,
    source: Option<String>,
    recovery: Option<u64>,
    settings: Option<u64>,
    evidence: u64,
}

impl Plan {
    pub fn evidence(&self) -> String {
        format!("{:016x}", self.evidence)
    }
}

fn local(reference: Option<&str>) -> Result<&str, Error> {
    reference
        .and_then(|r| r.strip_prefix("refs/heads/"))
        .ok_or(InvalidName)
}

pub fn check_name(root: &Path, name: &str) -> Result<(), Error> {
    if name.is_empty()
        || name.len() > 4096
        || name.contains('\0')
        || name.starts_with('-')
        || name == "@"
        || name.eq_ignore_ascii_case("HEAD")
        || head::is_commit_sha(name)
    {
        return Err(InvalidName);
    }
    // --branch can expand the previous checkout shorthand. Validate only
    // the exact fully qualified name that the command will address.
    match git(root, &["check-ref-format", &format!("refs/heads/{name}")]) {
        Ok(_) => Ok(()),
        Err(_) => Err(InvalidName),
    }
}

// Comparison only. Never pass a folded spelling to Git or the file system.
pub(super) fn folded(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    name.nfd()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .nfd()
        .collect()
}

pub(super) fn conflicts(existing: &[u8], name: &[u8]) -> bool {
    let components = |b: &u8| *b == b'/';
    for (a, b) in existing.split(components).zip(name.split(components)) {
        if a == b {
            continue;
        }
        // Even when the leaves differ, a directory cannot safely have
        // two spellings. Unrelated subtrees are independent.
        return if a.is_ascii() && b.is_ascii() {
            a.eq_ignore_ascii_case(b)
        } else if let (Ok(a), Ok(b)) = (std::str::from_utf8(a), std::str::from_utf8(b)) {
            folded(a) == folded(b)
        } else {
            a.eq_ignore_ascii_case(b)
        };
    }
    // Equal names or a file occupying a required directory.
    true
}

// Git omits empty directories and dangling symrefs from for-each-ref.
// Check the actual spelling of each existing directory, including those
// Git created while preparing its locks.
pub(super) fn exact_parents(common: &std::fs::File, full: &str) -> bool {
    exact_parent_set(common, [full])
}

// Each existing parent is listed once even when many tracking refs share
// it. Only keep spellings requested by the batch, never the whole listing.
pub(super) fn exact_parent_set<'a>(
    common: &std::fs::File,
    names: impl IntoIterator<Item = &'a str>,
) -> bool {
    use keepdeck_fs::beneath::open_beneath;
    use std::collections::BTreeMap;
    use std::io::ErrorKind;
    use std::rc::Rc;
    let Ok(root) = common.try_clone() else { return false };
    let mut pending = vec![(Rc::new(root), "", names.into_iter().collect::<Vec<_>>())];
    let mut remaining = crate::status::MAX_ENTRIES;
    while let Some((parent, name, paths)) = pending.pop() {
        let dir = if name.is_empty() {
            parent
        } else {
            let Ok(child) = open_beneath(&parent, Path::new(name)) else { return false };
            Rc::new(child)
        };
        let mut children = BTreeMap::new();
        for path in paths {
            let Some((part, tail)) = path.split_once('/') else { continue };
            let (expected, _, group) = children.entry(folded(part)).or_insert((part, false, Vec::new()));
            if *expected != part {
                return false;
            }
            group.push(tail);
        }
        if children.is_empty() {
            continue;
        }
        let Ok(entries) = rustix::fs::Dir::read_from(&*dir) else { return false };
        for entry in entries {
            if remaining == 0 {
                return false;
            }
            remaining -= 1;
            let Ok(entry) = entry else { return false };
            let Ok(name) = std::str::from_utf8(entry.file_name().to_bytes()) else { continue };
            if let Some((expected, found, _)) = children.get_mut(&folded(name)) {
                if name != *expected {
                    return false;
                }
                *found = true;
            }
        }
        for (part, found, group) in children.into_values() {
            if found {
                pending.push((Rc::clone(&dir), part, group));
            } else if !matches!(
                open_beneath(&dir, Path::new(part)),
                Err(error) if error.kind() == ErrorKind::NotFound
            ) {
                return false;
            }
        }
    }
    true
}

// Git on macOS can recompose a decomposed name both when listing
// loose refs and when parsing a branch argument, even for packed refs.
pub(super) fn representable(root: &Path, full: &str) -> bool {
    !cfg!(target_os = "macos")
        || unicode_normalization::is_nfc(full)
        || git(root, &[
            "config", "--includes", "--type=bool", "--default=false", "--get",
            "core.precomposeunicode",
        ]).is_ok_and(|value| value == b"false\n")
}

fn vacant(checkout: &Checkout, full: &str, refs: &[Reference]) -> Result<(), Error> {
    let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    if refs.iter().any(|r| conflicts(&r.name, full.as_bytes())) || !exact_parents(&common, full) {
        return Err(Exists);
    }
    if !representable(checkout.selected(), full) {
        return Err(InvalidName);
    }
    match stat_beneath(&common, Path::new(full)) {
        Ok(_) => Err(Exists),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Unavailable),
    }
}

pub(super) fn config(root: &Path) -> Result<Vec<u8>, Error> {
    let (cmd, shown) = guard::command(
        root,
        &["config", "--includes", "-z", "--get-regexp", r"^branch\."],
    );
    let Some(list) = cmd::lookup(cmd, shown, 256 * 1024, &AtomicBool::new(false), "")? else {
        return Ok(Vec::new());
    };
    if list.truncated || !list.bytes.ends_with(&[0]) {
        return Err(Unsupported);
    }
    Ok(list.bytes)
}

// Compare the values and keys relative to the branch section. A rename
// changes the section name, while the upstream and description must survive.
pub(super) fn section(settings: &[u8], name: &str) -> Option<u64> {
    let prefix = format!("branch.{name}.");
    let rows: Vec<_> = settings
        .split(|b| *b == 0)
        .filter_map(|row| row.strip_prefix(prefix.as_bytes()))
        .filter(|row| {
            !row.split(|b| *b == b'\n')
                .next()
                .unwrap_or_default()
                .contains(&b'.')
        })
        .collect();
    (!rows.is_empty()).then(|| fingerprint(rows))
}

fn source<'a>(
    refs: &'a [Reference],
    reference: Option<&str>,
    target: Option<&str>,
) -> Result<Option<&'a Reference>, Error> {
    let Some(name) = reference else {
        return Ok(None);
    };
    let entry = refs
        .iter()
        .find(|r| r.name == name.as_bytes())
        .ok_or(Changed)?;
    if entry.symbolic.is_some() {
        return Err(Unsupported);
    }
    if target.is_some_and(|id| entry.commit.as_deref() != Some(id)) {
        return Err(Changed);
    }
    Ok(Some(entry))
}

// A reset can be the sole surviving record. Its old side is just as
// useful as a new side, even when no current ref reaches the commit.
fn recovery(checkout: &Checkout, reference: Option<&str>, target: &str) -> Result<u64, Error> {
    let log =
        reflog::read(checkout, reference, &AtomicBool::new(false)).map_err(
            |error| match error {
                reflog::Error::Changed => Changed,
                reflog::Error::Invalid | reflog::Error::Unsupported => Unsupported,
                reflog::Error::Unavailable | reflog::Error::Cancelled => Unavailable,
            },
        )?;
    let entry = log
        .entries
        .iter()
        .find(|row| {
            (row.available && row.oid == target)
                || (row.previous_available && row.previous.as_deref() == Some(target))
        })
        .ok_or(Changed)?;
    Ok(fingerprint(entry))
}

fn clean_switch(root: &Path, snapshot: &snapshot::Snapshot, target: &str) -> Result<(), Error> {
    if !snapshot.status.entries.is_empty() {
        return Err(Dirty);
    }
    if snapshot.status.submodules_unchecked {
        return Err(Unsupported);
    }
    control::protect_untracked(root, Some(target), &[])?;
    check_tree(root, target)
}

pub(super) fn check_tree(root: &Path, target: &str) -> Result<(), Error> {
    let listing = guard::read(
        root,
        &["ls-tree", "-r", "-z", target, "--"],
        compare::MAX_BYTES,
    )?;
    if listing.truncated {
        return Err(Unsupported);
    }
    check_tree_modes(&listing.bytes)
}

pub(super) fn check_tree_modes(listing: &[u8]) -> Result<(), Error> {
    if listing.split_inclusive(|b| *b == 0).any(|line| {
        !line.ends_with(&[0])
            || !matches!(line.get(..7), Some(b"100644 " | b"100755 " | b"120000 "))
    }) {
        return Err(Unsupported);
    }
    Ok(())
}

/// The reference, when present, is fully qualified. Restore selects that
/// branch's reflog or the private HEAD log when absent. The target is always
/// the exact commit, including for annotated tags. A name in Action is short.
pub fn preview(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    target: &str,
    reference: Option<&str>,
) -> Result<Plan, Error> {
    inspect(checkout, version, action, target, reference, false)
}

fn inspect(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    target: &str,
    reference: Option<&str>,
    pinned_gitlink: bool,
) -> Result<Plan, Error> {
    let root = checkout.selected();
    if root != checkout.layout().root {
        return Err(Unsupported);
    }
    checkout.verify().map_err(|_| Changed)?;
    let private = open_dir(&checkout.layout().private).map_err(|_| Changed)?;
    for lock in ["index.lock", "HEAD.lock", "BISECT_START"] {
        if exists(&private, lock, Kind::File)? {
            return Err(Busy);
        }
    }
    let snapshot = control::current(checkout, version)?;
    if snapshot.operation != Some(Operation::None) {
        return Err(Busy);
    }
    let refs = snapshot.refs.as_deref().ok_or(Unsupported)?;
    let head = snapshot.status.oid.as_deref();
    let branch = snapshot
        .status
        .branch
        .as_deref()
        .map(std::str::from_utf8)
        .transpose()
        .map_err(|_| Unsupported)?;
    if let Some(branch) = branch {
        if git(root, &["symbolic-ref", "--no-recurse", "HEAD"])?
            != format!("refs/heads/{branch}\n").as_bytes()
        {
            return Err(Unsupported);
        }
    } else if !snapshot.status.detached || head.is_none() {
        return Err(Unsupported);
    }

    let (table, width) = super::format(&git(
        root,
        &[
            "rev-parse",
            "--show-ref-format",
            "--show-object-format=storage",
        ],
    )?)?;
    if table
        || oid(target.as_bytes(), width).is_none()
        || target.bytes().any(|b| b.is_ascii_uppercase())
    {
        return Err(Unsupported);
    }
    let new = match action {
        Action::Create { name } | Action::Restore { name } | Action::Rename { name } => {
            Some(name.as_str())
        }
        _ => None,
    };
    if let Some(name) = new {
        check_name(root, name)?;
        if branch.is_some_and(|b| conflicts(b.as_bytes(), name.as_bytes())) {
            return Err(Exists);
        }
    }
    let mut held = Vec::new();
    if matches!(
        action,
        Action::Switch | Action::Rename { .. } | Action::Delete
    ) {
        let name = local(reference)?;
        check_name(root, name)?;
        if !representable(root, name) {
            return Err(InvalidName);
        }
        if Some(name) == branch && !matches!(action, Action::Rename { .. }) {
            return Err(Active);
        }
        held.push(reference.ok_or(InvalidName)?);
    }
    let destination = new.map(|n| format!("refs/heads/{n}"));
    // for-each-ref omits dangling symbolic refs. Older Git will replace
    // such a ref even in a no-deref create transaction.
    if let Some(full) = &destination {
        vacant(checkout, full, refs)?;
    }
    held.extend(destination.as_deref());
    let (source, recovery) = if matches!(action, Action::Restore { .. }) {
        // Verify the live branch at its current tip, not its historical one.
        (
            source(refs, reference, None)?,
            Some(recovery(checkout, reference, target)?),
        )
    } else {
        (source(refs, reference, Some(target))?, None)
    };
    let worktrees = if pinned_gitlink {
        worktrees::check_gitlink(checkout)?
    } else {
        worktrees::check(checkout, &held)?
    };
    let settings = config(root)?;
    if new.is_some_and(|name| section(&settings, name).is_some()) {
        return Err(Exists);
    }
    let prior = local(reference)
        .ok()
        .and_then(|name| section(&settings, name));
    plan::check_history(checkout)?;
    if git(root, &["cat-file", "-t", target])? != b"commit\n" {
        return Err(Unsupported);
    }
    if !pinned_gitlink
        && source.is_none()
        && recovery.is_none()
        && !plan::reachable(
            root,
            target,
            refs.iter().filter_map(|r| r.commit.as_deref()).chain(head),
        )?
    {
        return Err(Unsupported);
    }
    if *action == Action::Delete {
        if head.is_none() || !plan::reachable(root, target, head.into_iter())? {
            return Err(Unmerged);
        }
        if let Some(upstream) = source.and_then(|entry| entry.upstream.as_ref()) {
            let tip = refs
                .iter()
                .find(|r| &r.name == upstream)
                .and_then(|r| r.commit.as_deref())
                .ok_or(Unmerged)?;
            if !plan::reachable(root, target, std::iter::once(tip))? {
                return Err(Unmerged);
            }
        }
    }
    if matches!(action, Action::Switch | Action::Detach) {
        control::check_config(checkout)?;
        clean_switch(root, &snapshot, target)?;
    } else {
        control::check_access(checkout, control::Access::Metadata)?;
    }
    checkout.verify().map_err(|_| Changed)?;
    let evidence = fingerprint((
        version, action, target, reference, source, recovery, settings, worktrees,
    ));
    Ok(Plan {
        head: head.map(str::to_owned),
        branch: branch.map(str::to_owned),
        target: target.to_owned(),
        source: source.map(|r| r.oid.clone()),
        recovery,
        settings: prior,
        evidence,
    })
}

fn confirmed(checkout: &Checkout, plan: &Plan, action: &Action, reference: Option<&str>) -> bool {
    let Ok(after) = snapshot::read_for_index(checkout) else {
        return false;
    };
    let Some(refs) = after.refs else { return false };
    let attached = |name: &str| {
        after.status.branch.as_deref() == Some(name.as_bytes())
            && git(
                checkout.selected(),
                &["symbolic-ref", "--no-recurse", "HEAD"],
            )
            .is_ok_and(|value| value == format!("refs/heads/{name}\n").as_bytes())
    };
    let same = after.status.oid == plan.head
        && plan
            .branch
            .as_deref()
            .map_or(after.status.detached, attached);
    let at_target = after.status.oid.as_ref() == Some(&plan.target);
    let created = |name: &str| {
        let full = format!("refs/heads/{name}");
        refs.iter()
            .any(|r| r.name == full.as_bytes() && r.symbolic.is_none() && r.oid == plan.target)
    };
    let removed = |new: Option<&str>| {
        let Ok(old) = local(reference) else {
            return false;
        };
        let Ok(settings) = config(checkout.selected()) else {
            return false;
        };
        reference.is_some_and(|name| !refs.iter().any(|r| r.name == name.as_bytes()))
            && section(&settings, old).is_none()
            && new.is_none_or(|name| section(&settings, name) == plan.settings)
    };
    if after.operation != Some(Operation::None) {
        return false;
    }
    match action {
        Action::Create { name } | Action::Restore { name } => same && created(name),
        Action::Rename { name } => {
            let active = local(reference).ok() == plan.branch.as_deref();
            removed(Some(name))
                && created(name)
                && if active {
                    attached(name) && at_target
                } else {
                    same
                }
        }
        Action::Delete => same && removed(None),
        Action::Switch => {
            at_target && local(reference).is_ok_and(attached) && after.status.entries.is_empty()
        }
        Action::Detach => at_target && after.status.detached && after.status.entries.is_empty(),
    }
}

fn create(
    checkout: &Checkout,
    name: &str,
    plan: &Plan,
    reference: Option<&str>,
) -> Result<bool, Error> {
    let root = checkout.selected();
    // All names are existing full ref names or checked by check-ref-format.
    // The ref transaction compares a tag object's own id, then creates the
    // branch at the peeled commit. Neither ref may be silently dereferenced.
    let mut edits = String::new();
    if let (Some(reference), Some(oid)) = (reference, &plan.source) {
        // Verifying the checked-out branch by name can append a spurious
        // deletion to logs/HEAD in Git's files backend. For recovery the
        // direct attachment was checked in inspect and is watched by Frozen.
        let active = plan.recovery.is_some()
            && local(Some(reference)).is_ok_and(|name| Some(name) == plan.branch.as_deref());
        let source = if active { "HEAD" } else { reference };
        edits.push_str(&format!("verify {source} {oid}\n"));
    } else if let (Some(_), Some(head)) = (plan.recovery, &plan.head) {
        edits.push_str(&format!("verify HEAD {head}\n"));
    }
    let full = format!("refs/heads/{name}");
    edits.push_str(&format!("create {full} {}\n", plan.target));
    let deadline = std::time::Instant::now() + cmd::GIT_TIMEOUT;
    let layout = checkout.layout();
    let config = guard::Frozen::for_update(layout)?;
    let mut head_verify;
    if let Some(expected) = plan.recovery {
        if recovery(checkout, reference, &plan.target)? != expected {
            return Err(Changed);
        }
        // Committing a verify of the unborn branch may append a bogus
        // zero -> zero HEAD record. Prepare a dereferencing verify instead:
        // Git holds HEAD and its missing referent through the separate
        // no-deref create. Drop aborts the verify without a reflog write.
        if plan.head.is_none() && reference.is_none() {
            let branch = plan.branch.as_deref().ok_or(Changed)?;
            check_name(root, branch)?;
            let (mut probe, _) = guard::command(root, &["update-ref", "--stdin"]);
            config.configure(&mut probe, layout);
            head_verify = transaction::Transaction::prepare(
                probe,
                "verify HEAD\n".into(),
                deadline,
            )?;
            if git(root, &["symbolic-ref", "--no-recurse", "HEAD"])?
                != format!("refs/heads/{branch}\n").as_bytes()
                || !head_verify.held().map_err(|_| Unavailable)?
            {
                return Err(Changed);
            }
        }
    }
    transaction::write_frozen(checkout, &config, edits, deadline, || {
        checkout.verify().map_err(|_| Changed)?;
        vacant(checkout, &full, &refs::read(root)?)
    })
}

/// Delete only the direct, unoccupied tip observed before checkout removal.
/// A conditional ref transaction cannot also remove a config section. Keep
/// configured branches intact rather than leaving settings for a future ref.
/// `false` means the observed branch is no longer there to delete.
pub fn delete_observed(checkout: &Checkout, name: &str, observation: &str) -> Result<bool, Error> {
    let root = checkout.selected();
    check_name(root, name)?;
    let Some((expected, _)) = observation.split_once(':') else {
        return Ok(false);
    };
    if !head::is_commit_sha(expected) {
        return Err(InvalidName);
    }
    let full = format!("refs/heads/{name}");
    let verify = || -> Result<(), Error> {
        checkout.verify().map_err(|_| Changed)?;
        let rows = refs::read(root)?;
        let row = source(&rows, Some(&full), Some(expected))?.ok_or(Changed)?;
        if row.oid != expected
            || section(&config(root)?, name).is_some()
            || crate::provenance::observation(checkout, name, expected).as_deref() != Some(observation)
        {
            return Err(Changed);
        }
        if crate::repo::current_branch_bytes(root)?.as_deref() == Some(name.as_bytes()) {
            return Err(Active);
        }
        worktrees::check(checkout, &[&full])?;
        Ok(())
    };
    let edits = format!("delete {full} {expected}\n");
    let deadline = std::time::Instant::now() + cmd::GIT_TIMEOUT;
    match verify().and_then(|_| transaction::write_checked(checkout, edits, deadline, verify)) {
        // Every other refusal keeps its reason for the caller to report.
        Err(Changed) => Ok(false),
        Ok(false) => Err(Unavailable),
        result => result,
    }
}

/// Repeat the complete preview under the caller's common and private locks.
/// Native rename/delete preserve Git's reflog, config and worktree rules.
/// External Git does not share those locks or take an expected OID for
/// these commands. An uncertain result always requires a fresh observation.
pub fn run(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    target: &str,
    reference: Option<&str>,
    expected: &str,
) -> Result<Outcome, Error> {
    execute(
        checkout,
        version,
        action,
        target,
        reference,
        Authority::Plan(expected),
    )
}

enum Authority<'a> {
    Plan(&'a str),
    Gitlink,
}

// The parent index authorizes this exact commit even when no child
// branch reaches it. Only the gitlink owner can construct this request.
pub(super) fn detach_gitlink(
    checkout: &Checkout,
    version: &str,
    target: &str,
) -> Result<Outcome, Error> {
    execute(
        checkout,
        version,
        &Action::Detach,
        target,
        None,
        Authority::Gitlink,
    )
}

fn execute(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    target: &str,
    reference: Option<&str>,
    authority: Authority<'_>,
) -> Result<Outcome, Error> {
    let root = checkout.selected();
    checkout.verify().map_err(|_| Changed)?;
    let private = open_dir(&checkout.layout().private).map_err(|_| Changed)?;
    let before = status::index_stamp(&private).map_err(|_| Unavailable)?;
    let plan = inspect(
        checkout,
        version,
        action,
        target,
        reference,
        matches!(authority, Authority::Gitlink),
    )?;
    if matches!(authority, Authority::Plan(e) if plan.evidence() != e) {
        return Err(Changed);
    }
    let switch = [
        "switch",
        "--no-guess",
        "--no-overwrite-ignore",
        "--no-recurse-submodules",
    ];
    // Pin the setting that allowed a decomposed argument through inspect.
    // A concurrent config edit must not redirect argv to a neighbouring ref.
    let branch_command = |args: &[&str]| {
        if cfg!(target_os = "macos") && args.iter().any(|arg| !unicode_normalization::is_nfc(arg)) {
            let mut exact = vec!["-c", "core.precomposeunicode=false"];
            exact.extend_from_slice(args);
            control::command(root, &exact)
        } else {
            control::command(root, args)
        }
    };
    let command = match action {
        Action::Create { .. } | Action::Restore { .. } => None,
        Action::Rename { name } => Some(branch_command(&[
            "branch", "-m", "--", local(reference)?, name,
        ])?),
        Action::Delete => Some(branch_command(&["branch", "-d", "--", local(reference)?])?),
        Action::Switch => {
            let mut args = switch.to_vec();
            args.extend(["--", local(reference)?]);
            Some(branch_command(&args)?)
        }
        Action::Detach => {
            let mut args = switch.to_vec();
            args.extend(["--detach", "--", target]);
            Some(control::command(root, &args)?)
        }
    };
    control::current(checkout, version)?;
    if status::index_stamp(&private).map_err(|_| Unavailable)? != before {
        return Err(Changed);
    }
    let verify = |success| {
        if success && confirmed(checkout, &plan, action, reference) {
            Outcome::Completed
        } else {
            Outcome::Unknown
        }
    };
    match (action, command) {
        (Action::Create { name } | Action::Restore { name }, None) => {
            Ok(verify(create(checkout, name, &plan, reference)?))
        }
        (_, Some(cmd)) => Ok(control::dispatch(cmd, verify)),
        _ => Err(Unsupported),
    }
}

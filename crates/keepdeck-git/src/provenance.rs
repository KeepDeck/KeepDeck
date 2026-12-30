//! Which branches were CREATED in a given worktree — reflog provenance.
//!
//! Git stores no branch→worktree link: branches are repo-wide refs, and
//! `git worktree remove` neither knows nor cares what was born where. But the
//! link is recoverable from two reflogs git already writes:
//!
//! - each worktree has a PRIVATE `HEAD` reflog (its birth entry plus every
//!   `checkout: moving from A to B` made inside it), and
//! - each branch's own reflog opens with a `branch: Created from <source>`
//!   entry stamped at creation time.
//!
//! A branch is attributed to worktree W when its creation stamp lines up with
//! W's HEAD log — same timestamp AND same branch name as a checkout target
//! (`git switch -c`), or, for the branch W was born on, the same timestamp
//! AND the same COMMIT as W's birth entry (`git worktree add -b`, which
//! writes no checkout line) —
//! AND its creation SOURCE is one a single create-and-checkout operation
//! writes: `HEAD` (`switch -c`, `worktree add -b` off HEAD) or a full commit
//! sha (a pinned-base `worktree add -b <path> <sha>`, KeepDeck's own create).
//! `git branch X` and `switch -c X <name>` record the source branch NAME
//! instead; such creations are separate operations from any checkout, and
//! pairing them to a checkout by second is precisely the reproduced
//! false-claim (`git branch X && git worktree add wt X` inside one second) —
//! so name-sourced creations are never attributed.
//!
//! A checkout-target match additionally requires the entry's old and new
//! sides to AGREE: `switch -c` forks from the current HEAD and stays on that
//! commit, while a same-second VISIT of a branch born elsewhere moves to that
//! branch's own tip — so whenever the tips diverge, the visit is rejected on
//! shas even when its source reads trusted (`git branch Y HEAD && git switch
//! Y` with diverged histories). The old side is derived from the next-older
//! entry, which assumes the log is CONTIGUOUS — true of everything git itself
//! writes (it only appends, and expiry trims the tail, degrading to a safe
//! miss). Hand-surgery that removes a MIDDLE entry (`git reflog delete
//! HEAD@{n}`) splices unrelated neighbours together and can fake an old==new
//! pair; a hand-edited reflog is out of scope as evidence.
//!
//! Deliberate misses (evidence errs toward KEEPING a branch):
//! - `git branch X` inside W — no checkout entry, name source: unattributable.
//! - `switch -c X <name-start>` / `git branch X && git switch X` inside W —
//!   name-sourced, rejected by the trust guard.
//! - `switch -c X <sha-start>` onto a commit other than the current HEAD —
//!   trusted source, but the old/new sides differ, so the sha check drops it.
//! - a created branch later RENAMED — the checkout entries still carry the old
//!   name, so the new name no longer pairs up.
//! - expired or disabled reflogs — no evidence, no claim.
//! - `worktree add -b` whose two ref writes STRADDLE a tick. It forks
//!   `git branch` as a child process and samples the clock again for the
//!   worktree's HEAD, so under load the two land a second apart and the
//!   branch goes unattributed. Measured at 3 in 10 runs of a loaded test
//!   suite, so it is the likeliest reason a KeepDeck-made `kd/ws/N` survives
//!   "Also delete the worktree and its branches". Deliberate: the alternative
//!   is a tolerance, and a tolerance cannot tell this apart from the residual
//!   below — a miss keeps a branch, a false claim deletes one.
//!
//! Residual false-claim: a standalone creation with a TRUSTED source —
//! `git branch Y HEAD` or `git branch Y <sha>`, which check nothing out —
//! followed within the same second by this worktree adopting Y while both
//! sit on the SAME commit: an attach (`git worktree add wt Y`, no checkout
//! entry to sha-check) or a switch with coinciding tips. Requires that exact
//! command shape inside one second; git's refusal to delete a held branch
//! protects it only while some other worktree still holds it at close time.
//!
//! The evidence survives the worktree DIRECTORY: after an external `rm -rf`,
//! the admin dir `.git/worktrees/<id>` keeps the HEAD reflog until
//! `git worktree prune`, and [`created_branches`] reads it from the main repo
//! through the `worktrees/<id>/HEAD` ref. After a prune the evidence is gone
//! and nothing is attributed.

use std::collections::HashSet;
use std::path::Path;

use crate::error::GitError;
use crate::{guard, head, log, repo, worktree};

/// One reflog entry: its unix timestamp, the commit its NEW side points to,
/// and its message ("" for a worktree's birth entry, which git writes without
/// one). The OLD side isn't printed by `log -g`, but within one log it is
/// simply the next-older entry's new side.
struct ReflogEntry {
    ts: u64,
    new_sha: String,
    message: String,
}

/// `%gd` = the date-based selector (`ref@{<unix>}` under `--date=unix`),
/// `%x09` = a literal tab, `%H` = the entry's new-side commit, `%gs` = the
/// entry's message.
const REFLOG_FORMAT: &str = "--format=%gd%x09%H%x09%gs";

/// Parse `log -g` output in [`REFLOG_FORMAT`] order (newest first, as git
/// prints it). Lines that don't carry a parsable `@{<unix>}` selector are
/// skipped — bad evidence attributes nothing.
fn parse_reflog(out: &str) -> Vec<ReflogEntry> {
    out.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let selector = parts.next()?;
            let new_sha = parts.next().unwrap_or("");
            let message = parts.next().unwrap_or("");
            let ts = selector
                .rfind("@{")
                .and_then(|i| selector[i + 2..].strip_suffix('}'))
                .and_then(|ts| ts.parse::<u64>().ok())?;
            Some(ReflogEntry {
                ts,
                new_sha: new_sha.to_string(),
                message: message.to_string(),
            })
        })
        .collect()
}

/// Split a `checkout: moving from A to B` message into `(A, B)`. Branch names
/// cannot contain spaces (`git check-ref-format` forbids them), so the first
/// ` to ` is unambiguously the separator.
fn checkout_move(message: &str) -> Option<(&str, &str)> {
    message
        .strip_prefix("checkout: moving from ")?
        .split_once(" to ")
}

/// Whether a creation entry's source is trusted evidence for same-second
/// pairing: `HEAD` or a full commit sha — what a single create-and-checkout
/// operation writes. A branch NAME as the source marks a standalone creation
/// (`git branch X`, `switch -c X <name>`), whose second proves nothing about
/// where it ran; see the module doc for the false-claim this rejects.
fn trusted_creation(message: &str) -> bool {
    message
        .strip_prefix("branch: Created from ")
        .is_some_and(|src| src == "HEAD" || head::is_commit_sha(src))
}

/// The branch a worktree was born on: the SOURCE of its oldest checkout entry.
/// A worktree that never switched has no checkout lines — then the currently
/// checked-out branch (`fallback`) IS the initial one. `None` for a worktree
/// born detached.
fn initial_branch<'a>(entries: &'a [ReflogEntry], fallback: Option<&'a str>) -> Option<&'a str> {
    entries
        .iter()
        .rev()
        .find_map(|e| checkout_move(&e.message).map(|(from, _)| from))
        .or(fallback)
}

/// The provenance verdict for one branch: does its creation stamp pair up with
/// this worktree's HEAD log — for the initial branch, the birth entry on BOTH
/// second and commit; otherwise a same-second checkout TO that branch whose
/// old and new sides agree. `creation` is that stamp: `(second, commit)`.
fn is_created_here(
    entries: &[ReflogEntry],
    initial: Option<&str>,
    branch: &str,
    creation: (u64, &str),
) -> bool {
    let (creation_ts, creation_sha) = creation;
    // The SECOND is not negotiable here, and the commit is an extra demand on
    // top of it — not a licence to relax it.
    //
    // `git worktree add -b` writes the branch ref and the worktree's HEAD as
    // two ref updates, each stamping its own whole second, so a create that
    // straddles a tick genuinely goes unattributed and its branch is KEPT.
    // That is the safe direction, and it is the one to fail in: an ATTACH
    // (`git branch mine HEAD` then `git worktree add wt mine`) writes exactly
    // the shape a birth does — no checkout entry, `initial_branch` on its
    // fallback, and a HEAD sha that necessarily equals the adopted branch's
    // tip. Nothing but the second separates a branch this worktree was born
    // with from one the user made and handed to it, and this list is what
    // `reap_created_branches` DELETES.
    let born_with_worktree = initial == Some(branch)
        && entries
            .last()
            .is_some_and(|birth| birth.new_sha == creation_sha && birth.ts == creation_ts);
    born_with_worktree
        || entries.iter().enumerate().any(|(i, e)| {
            e.ts == creation_ts
                && checkout_move(&e.message).is_some_and(|(_, to)| to == branch)
                // A switch that CREATED its target stays on the commit it left
                // (`switch -c` forks from the current HEAD), so the entry's old
                // and new sides agree; a same-second VISIT of a branch born
                // elsewhere moves to that branch's own tip. The old side is
                // the next-older entry's new side within this same log.
                && entries
                    .get(i + 1)
                    .is_some_and(|older| older.new_sha == e.new_sha)
        })
}

/// The reflog of `reference` as seen from `dir`, newest first. A ref without
/// a reflog answers an EMPTY log rather than an error — everywhere in this
/// module, "no reflog" is an answer ("no evidence"), never a failure.
fn reflog(dir: &Path, reference: &str) -> Result<Vec<ReflogEntry>, GitError> {
    match log::records(dir, &["-g", "--date=unix", REFLOG_FORMAT], reference) {
        Ok(out) => Ok(parse_reflog(&out)),
        Err(GitError::Command { .. }) => Ok(Vec::new()),
        Err(other) => Err(other),
    }
}

/// What a worktree's HEAD can testify to: its reflog, plus the branch to fall
/// back on when the log alone doesn't name one. The three readers below all
/// answer in this shape, so it is named once.
type HeadEvidence = (Vec<ReflogEntry>, Option<String>);

/// The worktree's HEAD reflog plus the fallback branch for [`initial_branch`],
/// or `None` when there is no evidence to read. Two routes to the same
/// private log: through the worktree directory while it exists, else through
/// the admin record's `worktrees/<id>/HEAD` ref from the main repo — which is
/// how an externally-deleted worktree stays attributable until a prune. A
/// live read that comes back empty falls through to the admin route too: the
/// directory may have vanished between the check and the read.
fn head_evidence(
    repo_path: &Path,
    worktree: &Path,
) -> Result<Option<HeadEvidence>, GitError> {
    if worktree.exists() {
        if let Some(evidence) = live_evidence(worktree)? {
            return Ok(Some(evidence));
        }
    }
    admin_evidence(repo_path, worktree)
}

/// [`head_evidence`]'s in-directory route. `None` — rather than an error —
/// whenever the directory can't answer (raced away mid-read, broken
/// registration, no reflog): the caller falls through to the admin route,
/// which reads the same log if it still exists.
fn live_evidence(worktree: &Path) -> Result<Option<HeadEvidence>, GitError> {
    let head_log = reflog(worktree, "HEAD")?;
    if head_log.is_empty() {
        return Ok(None);
    }
    let fallback = match repo::current_branch(worktree) {
        Ok(branch) => branch,
        // The directory raced away between the log read and this one.
        Err(GitError::Command { .. }) => return Ok(None),
        Err(other) => return Err(other),
    };
    Ok(Some((head_log, fallback)))
}

/// [`head_evidence`]'s main-repo route over the admin record, for a worktree
/// whose directory is gone (or raced away mid-read).
fn admin_evidence(
    repo_path: &Path,
    worktree: &Path,
) -> Result<Option<HeadEvidence>, GitError> {
    let Some(admin) = worktree::admin_git_dir(repo_path, worktree)? else {
        return Ok(None); // already pruned (or never a linked worktree): no evidence
    };
    let Some(id) = admin.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return Ok(None);
    };
    let head_ref = format!("worktrees/{id}/HEAD");
    let head_log = reflog(repo_path, &head_ref)?;
    if head_log.is_empty() {
        return Ok(None);
    }
    // Resolve the worktree's checked-out branch THROUGH git rather than by
    // reading the admin HEAD file: under the reftable backend that file is a
    // `refs/heads/.invalid` stub, while the ref answers correctly on every
    // backend. Non-zero (detached, corrupt) is an answer: no fallback branch.
    let fallback = match guard::text(repo_path, &["symbolic-ref", "--short", &head_ref]) {
        Ok(out) => Some(out.trim().to_string()).filter(|s| !s.is_empty()),
        Err(GitError::Command { .. }) => None,
        Err(other) => return Err(other),
    };
    Ok(Some((head_log, fallback)))
}

/// The local branches that were CREATED in the worktree at `worktree`, in
/// branch-list (refname) order.
///
/// Callable while the worktree exists AND after its directory was deleted
/// externally (the admin record carries the evidence until a prune) — but
/// always BEFORE `git worktree remove`/`prune`, which destroy that record.
pub fn created_branches(repo_path: &Path, worktree: &Path) -> Result<Vec<String>, GitError> {
    created(repo_path, worktree, |_| Some(()), |name, _, _| name)
}

#[cfg(unix)]
fn token(oid: &str, identity: &str) -> String {
    format!("{oid}:{identity}")
}

/// Stamp the actual repository and branch log, not the checkout being
/// removed. Its private directory will no longer exist at replay time.
#[cfg(unix)]
fn identity(checkout: &crate::checkout::Checkout, name: &str) -> Option<String> {
    use keepdeck_fs::beneath::{open_dir, stat_beneath, stat_of, Kind};

    let common = open_dir(&checkout.layout().common).ok()?;
    let repo = stat_of(&common).ok()?;
    let path = format!("logs/refs/heads/{name}");
    let log = stat_beneath(&common, Path::new(&path)).ok()?;
    (log.kind == Kind::File).then(|| format!(
        "{}:{}:{}:{}:{}:{}:{}:{}:{}",
        repo.dev, repo.ino, log.dev, log.ino, log.len,
        log.changed.0, log.changed.1, log.modified.0, log.modified.1,
    ))
}

/// Opaque to the cleanup journal. Git compares the original tip under its
/// ref lock and the caller also verifies the same incarnation of the log.
#[cfg(unix)]
pub fn observation(checkout: &crate::checkout::Checkout, name: &str, oid: &str) -> Option<String> {
    identity(checkout, name).map(|id| token(oid, &id))
}

#[cfg(unix)]
pub fn created_branch_observations(
    repo_path: &Path,
    worktree: &Path,
) -> Result<Vec<(String, String)>, GitError> {
    let checkout = crate::checkout::Checkout::open(repo_path)?;
    let births = created(
        checkout.selected(),
        worktree,
        |name| identity(&checkout, name),
        |name, oid, id| (name, token(oid, &id)),
    )?;
    checkout.verify()?;
    Ok(births)
}

fn created<T: PartialEq, U>(
    repo_path: &Path,
    worktree: &Path,
    identity: impl Fn(&str) -> Option<T>,
    capture: impl Fn(String, &str, T) -> U,
) -> Result<Vec<U>, GitError> {
    let Some((head_log, fallback)) = head_evidence(repo_path, worktree)? else {
        return Ok(Vec::new());
    };
    let initial = initial_branch(&head_log, fallback.as_deref());

    // Only the initial branch and the checkout TARGETS recorded in this
    // worktree's own log can ever be attributed — no other branch needs its
    // reflog read at all. That keeps the sweep at a few subprocesses instead
    // of one per repo branch: this runs under the per-repo lock at close
    // time, and closed panes deliberately leave their branches behind, so a
    // long-lived repo holds hundreds.
    let mut wanted: HashSet<&str> = head_log
        .iter()
        .filter_map(|e| checkout_move(&e.message).map(|(_, to)| to))
        .collect();
    wanted.extend(initial);

    let mut created = Vec::new();
    for branch in repo::list_branches(repo_path)? {
        if !wanted.contains(branch.as_str()) {
            continue;
        }
        let Some(before) = identity(&branch) else {
            continue;
        };
        let log = reflog(repo_path, &format!("refs/heads/{branch}"))?;
        let (Some(tip), Some(birth)) = (log.first(), log.last()) else {
            continue;
        };
        if trusted_creation(&birth.message)
            && is_created_here(&head_log, initial, &branch, (birth.ts, &birth.new_sha))
            && head::is_commit_sha(&tip.new_sha)
            && identity(&branch).as_ref() == Some(&before)
        {
            created.push(capture(branch, &tip.new_sha, before));
        }
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ts: u64, new_sha: &str, message: &str) -> ReflogEntry {
        ReflogEntry {
            ts,
            new_sha: new_sha.to_string(),
            message: message.to_string(),
        }
    }

    /// A typical worktree HEAD log, newest first: born at 100 on `born` (tip
    /// A), switched to a fresh `inside` at 200 (still tip A — `switch -c`
    /// stays put), then VISITED pre-existing `other` at 300 (tip B).
    fn head_log() -> Vec<ReflogEntry> {
        vec![
            entry(300, "B", "checkout: moving from inside to other"),
            entry(200, "A", "checkout: moving from born to inside"),
            entry(100, "A", ""),
        ]
    }

    #[test]
    fn parses_selectors_shas_messages_and_the_bare_birth_line() {
        let parsed = parse_reflog(
            "HEAD@{300}\tabc\tcheckout: moving from a to b\nHEAD@{100}\tdef\t\nHEAD@{50}\nnot a reflog line\n",
        );
        // The tab-less variant and the trailing-tab birth variant both parse;
        // the garbage line is dropped.
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].ts, 300);
        assert_eq!(parsed[0].new_sha, "abc");
        assert_eq!(parsed[0].message, "checkout: moving from a to b");
        assert_eq!(parsed[1].ts, 100);
        assert_eq!(parsed[1].new_sha, "def");
        assert_eq!(parsed[1].message, "");
        assert_eq!(parsed[2].ts, 50);
    }

    #[test]
    fn parses_the_admin_ref_selector_of_a_gone_worktree() {
        // Addressed from the main repo, the selector carries the ref path.
        let parsed =
            parse_reflog("worktrees/wt-1/HEAD@{700}\tabc\tcheckout: moving from a to b\n");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].ts, 700);
    }

    #[test]
    fn initial_branch_is_the_oldest_checkout_source_else_the_fallback() {
        assert_eq!(initial_branch(&head_log(), Some("current")), Some("born"));
        // Never switched: the current branch is the one it was born on.
        let unswitched = vec![entry(100, "A", "")];
        assert_eq!(initial_branch(&unswitched, Some("current")), Some("current"));
        assert_eq!(initial_branch(&unswitched, None), None);
    }

    #[test]
    fn the_birth_branch_matches_only_with_the_birth_timestamp() {
        let log = head_log();
        assert!(is_created_here(&log, Some("born"), "born", (100, "A")));
        // Same name, wrong second — an attached pre-existing branch.
        assert!(!is_created_here(&log, Some("born"), "born", (99, "Z")));
        // Same second, different branch — the neighbour-worktree collision.
        assert!(!is_created_here(&log, Some("born"), "elsewhere", (100, "A")));
    }

    #[test]
    fn a_branch_the_worktree_was_merely_attached_to_is_never_attributed() {
        // `git branch mine HEAD` (a TRUSTED source — it checks nothing out)
        // and then `git worktree add wt mine` a second later, both on the same
        // commit. The attach writes the same shape a birth does: no checkout
        // entry, `initial_branch` falling back to the current branch, and a
        // HEAD whose sha necessarily equals the tip of the branch it adopted.
        // Only the SECOND tells the two apart, so the second is not negotiable
        // — this is a branch the user created and KeepDeck must not delete.
        let log = head_log();
        assert!(!is_created_here(&log, Some("born"), "born", (99, "A")));
        assert!(!is_created_here(&log, Some("born"), "born", (101, "A")));
        // Same second and same commit still attributes: that pairing is the
        // create-and-checkout the module trusts, and its residual is recorded
        // in the module doc rather than widened here.
        assert!(is_created_here(&log, Some("born"), "born", (100, "A")));
        // The sha is what this branch ADDED over an equality-only rule: a
        // same-second creation at a different commit is no longer enough.
        assert!(!is_created_here(&log, Some("born"), "born", (100, "B")));
    }

    #[test]
    fn a_checkout_target_matches_only_as_a_timestamp_name_pair() {
        let log = head_log();
        assert!(is_created_here(&log, Some("born"), "inside", (200, "A")));
        // `git branch` in the same second as a switch: name pairing rejects it.
        assert!(!is_created_here(&log, Some("born"), "no-checkout", (200, "A")));
        // Switched TO at 300, but created earlier elsewhere.
        assert!(!is_created_here(&log, Some("born"), "other", (250, "B")));
        // A second off is a second off on this arm too — the rule is exact
        // everywhere, and a `switch -c` could not straddle a tick anyway: it
        // is one builtin writing both refs, where `worktree add -b` forks
        // `git branch` as a CHILD PROCESS and samples the clock twice.
        assert!(!is_created_here(&log, Some("born"), "inside", (199, "A")));
    }

    #[test]
    fn a_visit_moving_to_a_diverged_tip_is_rejected_on_shas() {
        let log = head_log();
        // `other` was visited at 300 moving A→B: even if its creation second
        // coincided (a trusted-source bystander, `git branch other HEAD`), the
        // old/new disagreement proves the checkout didn't create it.
        assert!(!is_created_here(&log, Some("born"), "other", (300, "B")));
        // The documented residual: with COINCIDING tips the same shape passes
        // — same-second, same-commit adoption is beyond reflog evidence.
        let flat = vec![
            entry(300, "A", "checkout: moving from inside to other"),
            entry(200, "A", "checkout: moving from born to inside"),
            entry(100, "A", ""),
        ];
        assert!(is_created_here(&flat, Some("born"), "other", (300, "A")));
    }

    #[test]
    fn only_head_and_full_sha_creation_sources_are_trusted() {
        assert!(trusted_creation("branch: Created from HEAD"));
        assert!(trusted_creation(&format!(
            "branch: Created from {}",
            "a1b2c3d4e5".repeat(4)
        )));
        // A branch NAME as the source marks a standalone `git branch X` /
        // `switch -c X <name>` — proves nothing about where it ran.
        assert!(!trusted_creation("branch: Created from master"));
        assert!(!trusted_creation("branch: Created from kd/ws/1"));
        // A short sha is a name to git's resolver, not a full oid.
        assert!(!trusted_creation("branch: Created from a1b2c3d"));
        // Non-creation records never count.
        assert!(!trusted_creation("branch: Reset to HEAD"));
        assert!(!trusted_creation("commit (initial): init"));
    }
}

//! A separate bounded file so reclaiming completed receipts does not
//! discard evidence shared by linked checkouts.
use super::*;
use crate::domain::sync::publication::{covered, Event as Change, Publications, MAX_LOST};
use keepdeck_git::operation::{plan, remote::connection::commit_ids};
use keepdeck_git::refs::Reference;
use std::time::{Duration, Instant};

const MAX_FILE: u64 = 8 * 1024 * 1024;

fn tracking(refs: &[Reference]) -> impl Iterator<Item = &Reference> {
    refs.iter()
        .filter(|row| covered(&row.name, row.symbolic.is_some()))
}

fn history<'a>(
    checkout: &Checkout,
    tips: impl Iterator<Item = &'a str>,
    covered: impl Iterator<Item = &'a str>,
) -> Option<Vec<String>> {
    commit_ids(
        checkout,
        tips,
        covered,
        MAX_LOST,
        Instant::now() + Duration::from_secs(3),
    )
    .ok()
    .flatten()
}

fn repository(checkout: &Checkout) -> io::Result<String> {
    let identity = fingerprint(&[&checkout.layout().common])?;
    Ok(format!("{:x}", Sha256::digest(identity)))
}

fn load(path: &Path) -> io::Result<Publications> {
    let name = Path::new(path.file_name().ok_or_else(invalid)?);
    let read = || {
        let dir = open_dir(path.parent().ok_or_else(invalid)?)?;
        let stamp = stat_beneath(&dir, name)?;
        if stamp.kind != Kind::File || stamp.len > MAX_FILE {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        open_beneath(&dir, name)?
            .take(MAX_FILE + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != stamp.len || bytes.len() < 32 || stat_beneath(&dir, name)? != stamp
        {
            return Err(invalid());
        }
        let (digest, content) = bytes.split_at(32);
        if Sha256::digest(content)[..] != *digest {
            return Err(invalid());
        }
        serde_json::from_slice(content).map_err(|_| invalid())
    };
    match read() {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(Publications::default()),
        result => result,
    }
}

impl Journal {
    pub(in crate::infrastructure) fn remember(
        &self,
        checkout: &Checkout,
        lost: Option<Vec<String>>,
    ) -> io::Result<()> {
        if lost.as_ref().is_some_and(Vec::is_empty) {
            return Ok(());
        }
        let key = repository(checkout)?;
        self.update_publications(Change::Displaced {
            repository: key,
            ids: lost,
        })
        .map(drop)
    }

    pub(in crate::infrastructure) fn retire_tracking(
        &self,
        checkout: &Checkout,
        refs: &[Reference],
        retired: &BTreeSet<&[u8]>,
    ) -> io::Result<()> {
        let (lost, kept): (Vec<_>, Vec<_>) =
            tracking(refs).partition(|r| retired.contains(r.name.as_slice()));
        if lost.is_empty() {
            return Ok(());
        }
        let ids = history(
            checkout,
            lost.iter().map(|r| r.oid.as_str()),
            kept.iter().map(|r| r.oid.as_str()),
        );
        self.remember(checkout, ids)
    }

    pub(super) fn stage_push(
        &self,
        checkout: &Checkout,
        id: &str,
        tip: &str,
        refs: &[Reference],
    ) -> io::Result<()> {
        let key = repository(checkout)?;
        let ids = history(
            checkout,
            std::iter::once(tip),
            tracking(refs).map(|r| r.oid.as_str()),
        );
        self.update_publications(Change::Sending {
            id,
            repository: key,
            ids,
        })
        .map(drop)
    }

    fn update_publications(&self, change: Change<'_>) -> io::Result<Publications> {
        let _guard = self.lock()?;
        let path = self.path.with_extension("publications");
        let records = load(&path)?.update(change).state.ok_or_else(invalid)?;
        let mut bytes = vec![0; 32];
        serde_json::to_writer(&mut bytes, &records).map_err(|_| invalid())?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        let digest = Sha256::digest(&bytes[32..]);
        bytes[..32].copy_from_slice(&digest);
        persist_bytes(&path, &bytes)?;
        Ok(records)
    }

    pub(in crate::infrastructure) fn published(
        &self,
        checkout: &Checkout,
        kind: plan::Kind,
        plan: &plan::Plan,
    ) -> io::Result<bool> {
        // Only a linear replay lists local commits, parents first. An
        // interactive rewrite of an ancestor has relation Current.
        if kind != plan::Kind::Rebase || plan.relation == plan::Relation::FastForward {
            return Ok(false);
        }
        if plan.commits.is_empty() {
            return Ok(false);
        }
        let key = repository(checkout)?;
        let mut records = {
            let _guard = self.lock()?;
            load(&self.path.with_extension("publications"))?
        };
        if records.legacy_tips(&key).next().is_some() {
            // No Git work under the journal mutex. Merge into the latest
            // state even if another worktree updated it during the walk.
            let ids = history(checkout, records.legacy_tips(&key), std::iter::empty());
            records = self.update_publications(Change::Expanded {
                repository: key.clone(),
                ids,
            })?;
        }
        Ok(records.published(&key, plan.commits.iter().map(|entry| entry.oid.as_str())))
    }
}

impl PendingPush<'_> {
    pub(in crate::infrastructure) fn finish_push(self, applied: bool) -> io::Result<()> {
        if self.branch {
            self.pending.journal.update_publications(Change::Finished {
                id: &self.pending.id,
                applied,
            })?;
        }
        self.pending.finish(applied)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    use crate::infrastructure::tests::git;

    #[test]
    fn push_evidence_counts_only_uncovered_history_and_isolates_failed_attempts() {
        let (_home, c, path) = fixture();
        let run = |args: &[&str]| git(c.selected(), args, b"");
        for name in ["root", "base", "sent", "server"] {
            run(&["commit", "--allow-empty", "-qm", name]);
        }
        let base = run(&["rev-parse", "HEAD~2"]);
        let sent = run(&["rev-parse", "HEAD^"]);
        let server = run(&["rev-parse", "HEAD"]);
        run(&["update-ref", "refs/remotes/one/main", &base]);
        let refs = keepdeck_git::refs::read(c.selected()).unwrap();
        let walk = |covered: &[Reference]| {
            commit_ids(
                &c,
                std::iter::once(sent.as_str()),
                tracking(covered).map(|r| r.oid.as_str()),
                1,
                Instant::now() + Duration::from_secs(3),
            )
            .unwrap()
        };
        assert_eq!(walk(&refs), Some(vec![sent.clone()]));
        let overflow = walk(&[]);
        assert!(overflow.is_none());

        // Rewind the server to a parent of its advertised tip and lose
        // the reply. The outgoing preview for such a Push can be empty.
        let journal = Journal::new(path.clone());
        drop(
            journal
                .begin_push(
                    &c,
                    Uuid::new_v4().to_string(),
                    "one",
                    push::Receipt {
                        destination: "d".repeat(64),
                        reference: "refs/heads/main".into(),
                        before: Some(server.clone()),
                        after: Some(sent.clone()),
                    },
                    &refs,
                )
                .unwrap(),
        );
        let key = repository(&c).unwrap();
        let reopen = || load(&path.with_extension("publications")).unwrap();
        let published = |id: &str| reopen().published(&key, std::iter::once(id));
        assert!(published(&sent));
        assert!(!published(&base));
        assert!(!published(&server));
        journal
            .update_publications(Change::Sending {
                id: "another",
                repository: key.clone(),
                ids: overflow,
            })
            .unwrap();
        assert!(published(&server));
        assert!(!reopen().published("other", std::iter::once(server.as_str())));
        journal
            .update_publications(Change::Finished {
                id: "another",
                applied: false,
            })
            .unwrap();
        assert!(!published(&server));
        assert!(published(&sent));
    }

    #[test]
    fn legacy_push_tips_are_expanded_once_and_missing_history_is_local() {
        let (_home, c, path) = fixture();
        let run = |args: &[&str]| git(c.selected(), args, b"");
        run(&["commit", "--allow-empty", "-qm", "root"]);
        let target = run(&["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "server"]);
        run(&["branch", "peer", &target]);
        run(&["commit", "--allow-empty", "-qm", "local"]);
        let head = run(&["rev-parse", "HEAD"]);
        let tip = run(&[
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            "HEAD",
            "-m",
            "published",
        ]);
        let version = keepdeck_git::snapshot::read_for_index(&c).unwrap().version;
        let p = plan::preview(&c, &version, plan::Kind::Rebase, &target, None).unwrap();
        let key = repository(&c).unwrap();
        let file = path.with_extension("publications");
        for (old, missing) in [(tip, false), ("a".repeat(40), true)] {
            let bytes = serde_json::to_vec(&serde_json::json!({
                "repositories": { (key.clone()): [target] }, "full": false,
                "pushes": {"old": {"repository": key, "tip": old}}
            }))
            .unwrap();
            let mut disk = Sha256::digest(&bytes).to_vec();
            disk.extend(bytes);
            persist_bytes(&file, &disk).unwrap();
            assert!(Journal::new(path.clone())
                .published(&c, plan::Kind::Rebase, &p)
                .unwrap());
            let saved = load(&file).unwrap();
            assert!(saved.legacy_tips(&key).next().is_none());
            assert!(saved.published(&key, std::iter::once(target.as_str())));
            assert!(saved.published(&key, std::iter::once(head.as_str())));
            assert_eq!(saved.published(&key, std::iter::once("private")), missing);
            assert!(!saved.published("other", std::iter::once("private")));
        }
    }
}

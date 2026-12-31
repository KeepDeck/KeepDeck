//! Exact tag identities and the shortest path to a tagged strict ancestor.
use super::wire::{GitFailure, GitTagRef};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Tags {
    by_name: BTreeMap<Vec<u8>, (String, String)>,
    by_commit: BTreeMap<String, GitTagRef>,
}

impl Tags {
    pub(crate) fn insert(&mut self, name: &[u8], oid: &str, commit: &str) {
        if !name.starts_with(b"refs/tags/") {
            return;
        }
        self.by_name
            .insert(name.to_vec(), (oid.to_owned(), commit.to_owned()));
        if self
            .by_commit
            .get(commit)
            .is_none_or(|tag| name < tag.name.bytes())
        {
            self.by_commit.insert(
                commit.to_owned(),
                GitTagRef {
                    name: name.to_vec().into(),
                    oid: oid.to_owned(),
                },
            );
        }
    }

    pub(crate) fn commit(&self, tag: &GitTagRef) -> Result<&str, GitFailure> {
        let (oid, commit) = self
            .by_name
            .get(tag.name.bytes())
            .ok_or(GitFailure::Stale)?;
        if *oid != tag.oid {
            return Err(GitFailure::Stale);
        }
        Ok(commit)
    }

    pub(crate) fn previous(&self, tip: &str) -> Previous<'_> {
        let mut pending = BTreeMap::new();
        if self.by_commit.len() > 1 {
            pending.insert(tip.to_owned(), 0);
        }
        Previous {
            tags: self,
            pending,
            best: None,
        }
    }
}

// Topological order visits all children before their parent. Once a row
// arrives its shortest distance is final. Retain only the pending frontier.
pub(crate) struct Previous<'a> {
    tags: &'a Tags,
    pending: BTreeMap<String, usize>,
    best: Option<(usize, &'a GitTagRef)>,
}

impl Previous<'_> {
    pub(crate) fn complete(&self) -> bool {
        self.pending.is_empty() || matches!(self.best, Some((1, _)))
    }

    pub(crate) fn visit(&mut self, oid: &str, parents: Vec<String>) {
        let Some(depth) = self.pending.remove(oid) else {
            return;
        };
        let distance = depth + 1;
        if self.best.is_some_and(|(d, _)| d < distance) {
            return;
        }
        // Only parents compete, so aliases on the tip can never win.
        for parent in parents {
            if let Some(tag) = self.tags.by_commit.get(&parent) {
                if self
                    .best
                    .is_none_or(|(d, other)| (distance, tag.name.bytes()) < (d, other.name.bytes()))
                {
                    self.best = Some((distance, tag));
                }
            } else if self.best.is_none_or(|(d, _)| distance < d) {
                let prior = self.pending.entry(parent).or_insert(distance);
                *prior = (*prior).min(distance);
            }
        }
    }

    pub(crate) fn result(self) -> Option<GitTagRef> {
        self.best.map(|(_, tag)| tag.clone())
    }
}

#[test]
fn a_merge_uses_distance_then_raw_tag_name_across_all_parent_paths() {
    let mut tags = Tags::default();
    for (name, commit) in [
        ("tip", "merge"),
        ("a", "far"),
        ("z", "near"),
        ("b", "near"),
        ("c", "other"),
    ] {
        tags.insert(format!("refs/tags/{name}").as_bytes(), commit, commit);
    }
    let mut previous = tags.previous("merge");
    previous.visit("merge", vec!["left".into(), "right".into(), "third".into()]);
    previous.visit("left", vec!["middle".into()]);
    previous.visit("middle", vec!["far".into()]);
    assert!(!previous.complete());
    previous.visit("right", vec!["other".into()]);
    previous.visit("third", vec!["near".into()]);
    assert!(previous.complete());
    assert_eq!(previous.result().unwrap().name.bytes(), b"refs/tags/b");
}

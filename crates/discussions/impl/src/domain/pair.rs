//! What a branch review compares, as far as it stays the same while commits
//! arrive on either side.
use keepdeck_discussions_api::{GitComparisonKind, GitProvenance};

/// One side, by its name when it has one. A name is raw bytes, as in Git.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Side<'a> {
    Ref(&'a [u8]),
    Commit(&'a str),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pair<'a> {
    pub branch: Side<'a>,
    pub base: Side<'a>,
}

fn side<'a>(name: Option<&'a Vec<u8>>, oid: &'a str) -> Side<'a> {
    name.map_or(Side::Commit(oid), |name| Side::Ref(name))
}

/// None for anything but a branch review: a commit or local changes of the
/// same branch are another comparison.
pub(crate) fn pair(source: &GitProvenance) -> Option<Pair<'_>> {
    if source.kind != GitComparisonKind::Branch {
        return None;
    }
    let base = source.base.as_ref()?;
    Some(Pair {
        branch: side(source.branch.as_ref(), source.after.as_deref()?),
        base: side(base.reference.as_ref(), &base.oid),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepdeck_discussions_api::GitReviewBase;

    fn source(branch: Option<&[u8]>, after: &str, base: Option<&[u8]>, oid: &str) -> GitProvenance {
        GitProvenance {
            kind: GitComparisonKind::Branch,
            before: Some("merge-base".into()),
            after: Some(after.into()),
            base: Some(GitReviewBase {
                oid: oid.into(),
                reference: base.map(<[u8]>::to_vec),
            }),
            branch: branch.map(<[u8]>::to_vec),
        }
    }

    #[test]
    fn a_pair_follows_names_and_pins_what_has_none() {
        let named = source(Some(b"topic"), "a", Some(b"refs/heads/main"), "b");
        let same = |other: &GitProvenance| pair(&named) == pair(other);
        assert!(same(&source(
            Some(b"topic"),
            "later",
            Some(b"refs/heads/main"),
            "moved"
        )));
        for other in [
            source(Some(b"topic\xff"), "a", Some(b"refs/heads/main"), "b"),
            source(Some(b"topic"), "a", Some(b"refs/remotes/main"), "b"),
            source(Some(b"topic"), "a", None, "b"),
            source(None, "a", Some(b"refs/heads/main"), "b"),
        ] {
            assert!(!same(&other));
        }
        let loose = |after, oid| source(None, after, None, oid);
        assert_ne!(pair(&loose("a", "b")), pair(&loose("later", "b")));
        assert_ne!(pair(&loose("a", "b")), pair(&loose("a", "moved")));
        let commit = GitProvenance {
            kind: GitComparisonKind::Commit,
            ..named.clone()
        };
        assert_eq!(pair(&commit), None);
    }
}

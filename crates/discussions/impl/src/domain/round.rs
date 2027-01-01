use keepdeck_discussions_api::{GitComparisonKind, GitProvenance, RoundChange, RoundPreview};

pub(crate) struct Candidate {
    pub latest: u32,
    pub same: bool,
    pub previous: Option<GitProvenance>,
    pub proposed: Option<GitProvenance>,
    pub descends: Option<bool>,
}

impl Candidate {
    pub fn ancestry_pair(&self) -> Option<(&str, &str)> {
        let old = self.previous.as_ref()?;
        let new = self.proposed.as_ref()?;
        (!self.same
            && old.kind == new.kind
            && old.branch == new.branch
            && matches!(
                new.kind,
                GitComparisonKind::Branch
                    | GitComparisonKind::Direct
                    | GitComparisonKind::MergeBase
            ))
        .then_some(())?;
        old.after.as_deref().zip(new.after.as_deref())
    }

    pub fn preview(self) -> RoundPreview {
        let change = match (&self.previous, &self.proposed) {
            (Some(old), Some(new)) => self.change(old, new),
            _ => RoundChange::Separate,
        };
        RoundPreview {
            previous: self.previous,
            proposed: self.proposed,
            change,
        }
    }

    fn change(&self, old: &GitProvenance, new: &GitProvenance) -> RoundChange {
        use GitComparisonKind::*;
        use RoundChange::*;

        if old.kind != new.kind || old.branch != new.branch {
            return Separate;
        }
        if self.same {
            return Unchanged;
        }
        match new.kind {
            Branch if old.branch.is_some() => match (
                self.descends,
                old.base != new.base || old.before != new.before,
            ) {
                (Some(true), false) => Continue,
                (Some(true), true) => BaseChanged,
                (Some(false), false) => HistoryChanged,
                (Some(false), true) => BaseAndHistoryChanged,
                (None, _) => Separate,
            },
            Direct | MergeBase if old.before == new.before && old.base == new.base => {
                if self.descends == Some(true) {
                    Continue
                } else {
                    Separate
                }
            }
            Staged | Working | AgainstWorking | AgainstWorkingWithUntracked
                if old.before == new.before =>
            {
                Continue
            }
            _ => Separate,
        }
    }
}

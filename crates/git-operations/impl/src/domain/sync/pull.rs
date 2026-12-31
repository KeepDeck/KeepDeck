//! The strategy is fixed by the catalog. Only a fresh download can supply
//! the commit for the second half of a pull, even when no tracking ref moved.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Pull {
    strategy: GitSyncStrategy,
    branch: String,
    head: String,
    tracking: String,
    pub(super) receipt: String,
    pub(super) tip: Option<String>,
}

impl Offers {
    pub(crate) fn pull(
        &mut self,
        preferences: &GitSyncPreferences,
        branch: &Branch,
        mut id: impl FnMut() -> String,
    ) {
        let Some(upstream) = &branch.upstream else {
            return;
        };
        for source in self
            .options
            .fetch
            .iter()
            .filter(|o| o.remote == upstream.remote)
        {
            let Some(fetch) = self.steps.get(&source.intent_id) else {
                continue;
            };
            let mut contact = (*fetch.contact).clone();
            contact.purpose = GitContactPurpose::Pull {
                reference: upstream.reference.clone(),
            };
            // Only the access choice applies. A preferred Fetch remote cannot
            // redirect Pull away from this branch's configured upstream.
            let primary = preferences.preferred(&contact);
            let intent_id = id();
            self.options.pull.push(GitSyncOption {
                intent_id: intent_id.clone(),
                reference: Some(upstream.reference.clone()),
                primary,
                reason: (!primary).then_some(ChooseAccess),
                ..source.clone()
            });
            self.steps.insert(
                intent_id,
                Step {
                    contact: Arc::new(contact),
                    receipt: fetch.receipt.clone(),
                    action: Action::Pull(Box::new(Pull {
                        strategy: preferences.pull,
                        branch: branch.name.clone(),
                        head: branch.head.clone(),
                        tracking: upstream.tracking.clone(),
                        receipt: id(),
                        tip: None,
                    })),
                },
            );
        }
    }
}

impl Pull {
    fn kind(&self) -> GitIntegrationKind {
        match self.strategy {
            GitSyncStrategy::FfOnly | GitSyncStrategy::Merge => GitIntegrationKind::Merge,
            GitSyncStrategy::Rebase => GitIntegrationKind::Rebase,
        }
    }

    pub(super) fn inspection(&self) -> Inspection {
        if self.tip.is_some() {
            Inspection::Integrate { kind: self.kind() }
        } else {
            Inspection::Direct(Direct::Fetch { more: true })
        }
    }

    pub(super) fn check(
        &self,
        plan: &GitIntegrationPlan,
        scope: &str,
    ) -> Result<Change, GitFailure> {
        if plan.scope != scope
            || plan.kind != self.kind()
            || plan.head != self.head
            || plan.branch != self.branch
            || plan.reference.as_ref() != Some(&self.tracking)
            || self.tip.as_ref() != Some(&plan.target)
            || plan.mainline.is_some()
            || plan.rewrite.is_some()
        {
            return Err(Stale);
        }
        match plan.relation {
            GitRelation::Single => Err(Stale),
            GitRelation::Current => Ok(Change::Current),
            GitRelation::Diverged if self.strategy == GitSyncStrategy::FfOnly => {
                Err(GitFailure::PullDiverged)
            }
            GitRelation::Diverged if self.strategy == GitSyncStrategy::Rebase && plan.published => {
                Err(GitFailure::PullPublished)
            }
            GitRelation::FastForward | GitRelation::Diverged => Ok(Change::Integrate),
        }
    }
}

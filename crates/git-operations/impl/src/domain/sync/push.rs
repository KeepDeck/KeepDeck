use super::*;

pub(crate) struct Branch {
    pub name: String,
    pub head: String,
    pub push_remote: Option<String>,
    pub upstream: Option<Upstream>,
}

pub(crate) struct Upstream {
    pub remote: String,
    pub reference: String,
    pub present: bool,
}

impl Offers {
    pub(crate) fn push(
        &mut self,
        preferences: &GitSyncPreferences,
        branch: &Branch,
        mut contact: GitContact,
        same_address: bool,
    ) {
        use GitSyncReason::*;
        let local = format!("refs/heads/{}", branch.name);
        let upstream = branch
            .upstream
            .as_ref()
            .filter(|u| u.remote == contact.name);
        let reference = upstream.map_or_else(|| local.clone(), |u| u.reference.clone());
        let publish = upstream.is_none_or(|u| !u.present);
        let reason = if publish {
            Some(Publish)
        } else if !same_address {
            Some(DifferentAddress)
        } else if reference != local {
            Some(DifferentBranch)
        } else if branch
            .push_remote
            .as_ref()
            .is_some_and(|name| name != &contact.name)
        {
            Some(ChooseRemote)
        } else if !preferences.preferred(&contact) {
            Some(ChooseAccess)
        } else {
            None
        };
        contact.purpose = GitContactPurpose::PublishBranch {
            branch: branch.name.clone(),
            oid: branch.head.clone(),
            reference: reference.clone(),
            force: None,
        };
        self.options.push.push(GitSyncOption {
            intent_id: contact.token.clone(),
            remote: contact.name.clone(),
            address: contact.address.clone(),
            access: contact.access,
            reference: Some(reference),
            primary: reason.is_none(),
            reason,
        });
        self.steps.insert(
            contact.token.clone(),
            Step {
                contact: Arc::new(contact),
                receipt: String::new(),
                publish,
            },
        );
    }
}

impl Step {
    pub(super) fn check_push(&self, plan: &GitPushPlan) -> Result<(), GitFailure> {
        let c = &self.contact;
        let GitContactPurpose::PublishBranch {
            branch,
            oid,
            reference,
            force: None,
        } = &c.purpose
        else {
            return Err(Stale);
        };
        let history = plan.history.as_ref().ok_or(Stale)?;
        if c.direction != GitDirection::Push
            || plan.contact != c.token
            || plan.name != c.name
            || plan.scope != c.scope
            || plan.version != c.version
            || plan.reference != *reference
            || plan.after.as_ref() != Some(oid)
            || history.branch != *branch
        {
            return Err(Stale);
        }
        // An ordinary update cannot recreate a branch deleted since the snapshot.
        if plan.before.is_none() && !self.publish {
            return Err(GitFailure::RemoteMissing);
        }
        if history.mode != GitPushMode::Normal || history.lost_total != 0 {
            return Err(GitFailure::PushRejected);
        }
        Ok(())
    }
}

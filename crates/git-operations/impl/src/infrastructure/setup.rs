//! Preparation has no write permission for the chosen root. Only the final
//! installation holds the live directory lease and its exclusive lock.
use super::{
    guarded, Event, Events, GitFailure, GitOperations, GitTarget, Handler, Observed, Write,
};
use crate::domain::wire::{GitConflictOutcome, GitSetup};
use keepdeck_fsm_runtime::supervised;
use keepdeck_git::checkout::setup::Error;
use std::sync::atomic::Ordering;

impl GitOperations {
    pub async fn setup(
        &self,
        owner: String,
        selection: u64,
        request: GitSetup,
    ) -> Result<GitConflictOutcome, GitFailure> {
        match self
            .request(|ask| Event::Setup {
                owner,
                selection,
                request,
                ask,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::OperationResult(result) => Ok(result),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub fn cancel_setup(&self, owner: String, selection: u64) {
        self.requests.send(Event::CancelSetup { owner, selection });
    }
}

fn failure(error: Error) -> GitFailure {
    match error {
        Error::Changed => GitFailure::Changed,
        Error::Occupied => GitFailure::WorktreeDestination,
        Error::InvalidUrl => GitFailure::RemoteUrl,
        Error::Limit => GitFailure::RemoteTooLarge,
        Error::Cancelled => GitFailure::RemoteCancelled,
        Error::Timeout => GitFailure::RemoteTimeout,
        Error::Failed => GitFailure::RemoteFailed,
        Error::Partial | Error::Unavailable => GitFailure::Unavailable,
    }
}

impl Handler {
    pub(super) fn setup(
        &self,
        events: &Events<Event>,
        ask: u64,
        key: String,
        target: GitTarget,
        generation: u64,
        request: GitSetup,
    ) {
        let pin = self
            .pin
            .as_ref()
            .filter(|(k, _)| k == &key)
            .map(|(_, p)| p.clone());
        let latest = self.latest.clone();
        let write = self.with_write.clone();
        events.spawn(async move {
            let install = move || {
                let pin = pin.ok_or(GitFailure::Revoked)?;
                let dest = pin.destination.get().ok_or(GitFailure::Revoked)?;
                let url = match &request {
                    GitSetup::Init => None,
                    GitSetup::Clone { url } => Some(url.as_str()),
                };
                let stage = dest.prepare(url, &pin.cancel_setup).map_err(failure)?;
                guarded(
                    &write,
                    &target,
                    generation,
                    Write::Setup(dest.path()),
                    || match dest.publish(stage, &pin.cancel_setup) {
                        Ok(()) => Ok(Observed::OperationResult(GitConflictOutcome::Completed)),
                        Err(Error::Partial) => {
                            Ok(Observed::OperationResult(GitConflictOutcome::Partial))
                        }
                        Err(error) => Err(failure(error)),
                    },
                )
            };
            let result = supervised(move || Ok(install())).await;
            Some(Event::Observed {
                ask,
                key,
                roots: latest(),
                result: result.unwrap_or(Err(GitFailure::Unavailable)),
            })
        });
    }

    pub(super) fn stop_setup(&self, key: &str) {
        if let Some((_, pin)) = self.pin.as_ref().filter(|(active, _)| active == key) {
            pin.cancel_setup.store(true, Ordering::Release);
        }
    }
}

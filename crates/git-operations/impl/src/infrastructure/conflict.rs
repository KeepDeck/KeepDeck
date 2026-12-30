use super::{guarded, GitOperations, Handler, Pin, Reply, Response, Write};
use crate::domain::wire::{
    GitConflictBlock, GitConflictFile, GitConflictRequest, GitFailure, GitResolutionOutcome,
    GitResolutionRequest, GitTarget,
};
use crate::domain::{Event, Observed};
use keepdeck_fsm_runtime::{supervised, Events};
use keepdeck_git::conflict::{self, Block, Error};
use std::sync::atomic::AtomicBool;
use uuid::Uuid;

impl GitOperations {
    pub async fn conflict(
        &self,
        owner: String,
        key: String,
        request: GitConflictRequest,
    ) -> Result<GitConflictFile, GitFailure> {
        match self
            .request(|ask| Event::Conflict {
                ask,
                owner,
                key,
                request,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Conflict { file, .. } => Ok(*file),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn save_resolution(
        &self,
        owner: String,
        key: String,
        request: GitResolutionRequest,
    ) -> Result<GitResolutionOutcome, GitFailure> {
        let response = self
            .requests
            .request(|ask| Event::SaveResolution {
                ask,
                owner,
                key,
                request,
                roots: (self.latest)(),
            })
            .await;
        match response {
            Response::Replied(Ok(Observed::Resolution(result))) => Ok(result),
            Response::Replied(Err(error)) => Err(error),
            Response::NotSent => Err(GitFailure::Unavailable),
            Response::Unanswered | Response::Replied(Ok(_)) => Ok(GitResolutionOutcome::Unknown),
        }
    }
}

pub(super) fn failure(error: Error) -> GitFailure {
    match error {
        Error::Changed => GitFailure::Stale,
        Error::Busy => GitFailure::Busy,
        Error::TooLarge => GitFailure::ResolutionTooLarge,
        Error::Unsupported => GitFailure::ResolutionUnsupported,
        Error::Unavailable | Error::Uncertain => GitFailure::Unavailable,
    }
}

pub(super) fn read(
    pin: &Pin,
    scope: String,
    request: GitConflictRequest,
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let doc = conflict::read(
        checkout,
        &request.version,
        request.index as usize,
        cancelled,
    )
    .map_err(failure)?;
    let blocks = doc
        .blocks
        .into_iter()
        .map(|block| match block {
            Block::Common(text) => GitConflictBlock::Common { text },
            Block::Conflict { ours, base, theirs } => {
                GitConflictBlock::Conflict { ours, base, theirs }
            }
        })
        .collect();
    Ok(Observed::Conflict {
        file: Box::new(GitConflictFile {
            scope,
            version: request.version,
            index: request.index,
            token: Uuid::new_v4().to_string(),
            working: doc.working,
            blocks,
        }),
        stamp: doc.token,
    })
}

impl Handler {
    pub(super) fn save_resolution(
        &self,
        events: &Events<Event>,
        key: String,
        ask: u64,
        target: GitTarget,
        generation: u64,
        request: GitResolutionRequest,
    ) {
        let pin = self.checkout_pin(&key);
        let with_write = self.with_write.clone();
        events.spawn(async move {
            let result = supervised(move || {
                let Some(checkout) = pin.as_ref().and_then(|pin| pin.checkout.get()) else {
                    return Ok(Err(GitFailure::Revoked));
                };
                Ok(guarded(
                    &with_write,
                    &target,
                    generation,
                    Write::Resolution(checkout.layout()),
                    || match conflict::save(
                        checkout,
                        &request.version,
                        request.index as usize,
                        &request.token,
                        &request.text,
                    ) {
                        Ok(()) => Ok(GitResolutionOutcome::Saved),
                        Err(Error::Uncertain) => Ok(GitResolutionOutcome::Unknown),
                        Err(error) => Err(failure(error)),
                    },
                ))
            })
            .await
            .unwrap_or(Ok(GitResolutionOutcome::Unknown));
            Some(Event::ResolutionSaved { key, ask, result })
        });
    }
}

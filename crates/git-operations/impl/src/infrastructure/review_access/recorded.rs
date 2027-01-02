use super::{Current, GitOperations, Held, ReviewAccess};
use crate::infrastructure::review::{Files, Pair};
use keepdeck_discussions_api::{Failure, ReviewRound};
use keepdeck_git::compare::shelf::Shelf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use uuid::Uuid;

pub struct RecordedRound {
    pub current: ReviewRound,
    pub version: String,
    pub pair: Pair,
    pub files: Files,
}

pub(super) struct Open {
    id: String,
    round: Option<Arc<RecordedRound>>,
    shelf: Arc<Shelf>,
}

/// One cancellable code read for the page's selected checkout. Advancing
/// the attempt also covers cancellation that arrives before admission.
#[derive(Default)]
pub(super) struct Read {
    attempt: u64,
    cancel: Option<Arc<AtomicBool>>,
}

impl Read {
    fn advance(&mut self, attempt: u64) {
        if let Some(cancelled) = self.cancel.take() {
            cancelled.store(true, Ordering::Release);
        }
        self.attempt = attempt;
    }

    fn begin(&mut self, attempt: u64) -> Result<Arc<AtomicBool>, Failure> {
        if attempt <= self.attempt {
            return Err(Failure::Unavailable);
        }
        self.advance(attempt);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        Ok(cancel)
    }
}

impl Drop for Read {
    fn drop(&mut self) {
        self.advance(self.attempt);
    }
}

impl Current {
    pub(super) fn has_recorded(&self, id: &str) -> bool {
        self.recorded.as_ref().is_some_and(|open| open.id == id)
    }
}

impl Held<'_> {
    pub fn holds_recorded(&self, id: &str) -> bool {
        self._held.has_recorded(id)
    }
}

impl ReviewAccess {
    pub fn start_recorded(&self, attempt: u64) -> Result<(Self, String, Arc<AtomicBool>), Failure> {
        let mut held = self.current().ok_or(Failure::Denied)?;
        let cancel = held.reading.begin(attempt)?;
        let id = Uuid::new_v4().to_string();
        let shelf = held
            .recorded
            .as_ref()
            .map(|open| open.shelf.clone())
            .unwrap_or_else(|| Arc::new(Shelf::new(self.registry.1.clone())));
        held.recorded = Some(Open {
            id: id.clone(),
            round: None,
            shelf,
        });
        Ok((
            Self {
                recorded: Some(id.clone()),
                ..self.clone()
            },
            id,
            cancel,
        ))
    }

    pub fn recorded(&self, id: &str, version: &str) -> Result<(Self, Arc<RecordedRound>), Failure> {
        let held = self.current().ok_or(Failure::Denied)?;
        let open = held
            .recorded
            .as_ref()
            .filter(|open| open.id == id)
            .ok_or(Failure::Unavailable)?;
        let round = open
            .round
            .as_ref()
            .filter(|round| round.version == version)
            .ok_or(Failure::Unavailable)?
            .clone();
        Ok((
            Self {
                recorded: Some(open.id.clone()),
                ..self.clone()
            },
            round,
        ))
    }

    pub fn read_recorded(&self, attempt: u64) -> Result<Arc<AtomicBool>, Failure> {
        self.current()
            .ok_or(Failure::Unavailable)?
            .reading
            .begin(attempt)
    }

    pub fn recorded_shelf(&self) -> Result<Arc<Shelf>, Failure> {
        self.current()
            .and_then(|held| held.recorded.as_ref().map(|open| open.shelf.clone()))
            .ok_or(Failure::Unavailable)
    }
}

impl Held<'_> {
    pub fn keep_recorded(&mut self, id: &str, round: Arc<RecordedRound>) -> Result<(), Failure> {
        let open = self
            ._held
            .recorded
            .as_mut()
            .filter(|open| open.id == id)
            .ok_or(Failure::Unavailable)?;
        open.round = Some(round);
        Ok(())
    }
}

impl GitOperations {
    pub fn cancel_recorded(&self, owner: &str, key: &str, attempt: u64) {
        let mut current = self.reviews.0.lock().unwrap_or_else(|err| err.into_inner());
        if current.owner.as_deref() == Some(owner)
            && current
                .selected
                .as_ref()
                .is_some_and(|(active, _)| active == key)
            && attempt >= current.reading.attempt
        {
            current.reading.advance(attempt);
        }
    }
}

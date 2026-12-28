//! Only the ordering and lifetime of a walk belong to the selection.
//! The checkout, tips and live child stay in the handler.
use super::{Effect, Event, GitFailure, GitGraphPage, GitGraphRequest, Observed, Owed};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Graph {
    version: Option<String>,
    // Retain the high-water mark across EOF, expiry and V -> W -> V.
    attempt: u64,
    page: Option<Page>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    Reading(u64),
    Waiting(String),
}

impl Graph {
    pub(super) fn stop(&mut self, reason: GitFailure, effects: &mut Vec<Effect>) {
        if let Some(page) = self.page.take() {
            effects.push(Effect::StopGraph);
            if let Page::Reading(ask) = page {
                effects.push(Effect::Answer(ask, Err(reason)));
            }
        }
    }

    pub(super) fn accept(&mut self, key: &str, version: &str, effects: &mut Vec<Effect>) {
        if self.version.as_deref() != Some(version) {
            self.stop(GitFailure::Stale, effects);
            self.version = Some(version.to_owned());
            effects.push(Effect::AcceptGraph(key.to_owned()));
        }
    }

    fn expects(&self, attempt: u64, next: &str) -> bool {
        self.attempt == attempt && matches!(&self.page, Some(Page::Waiting(token)) if token == next)
    }

    pub(super) fn request(
        &mut self,
        key: String,
        ask: u64,
        request: GitGraphRequest,
        effects: &mut Vec<Effect>,
    ) {
        let valid = match &request.next {
            None => request.attempt > self.attempt,
            Some(token) => self.expects(request.attempt, token),
        };
        if !valid || self.version.as_ref() != Some(&request.version) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        let open = request.next.is_none();
        if open {
            self.stop(GitFailure::Stale, effects);
            self.attempt = request.attempt;
        }
        // Consume a continuation at admission, even while the read is pending.
        self.page = Some(Page::Reading(ask));
        effects.push(Effect::ReadPage {
            ask,
            key,
            attempt: self.attempt,
            open,
        });
    }

    pub(super) fn reading(&self, attempt: u64, ask: u64) -> bool {
        self.attempt == attempt && self.page == Some(Page::Reading(ask))
    }

    pub(super) fn finish(
        &mut self,
        ask: u64,
        result: Result<GitGraphPage, GitFailure>,
        effects: &mut Vec<Effect>,
    ) {
        self.page = result
            .as_ref()
            .ok()
            .and_then(|p| p.next.clone())
            .map(Page::Waiting);
        if self.page.is_none() {
            effects.push(Effect::StopGraph);
        }
        effects.push(Effect::Answer(ask, result.map(Observed::Page)));
    }

    pub(super) fn expire(&mut self, attempt: u64, next: String, effects: &mut Vec<Effect>) {
        if self.expects(attempt, &next) {
            self.stop(GitFailure::Stale, effects);
        }
    }

    pub(super) fn work(&self, key: &str, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
        match &self.page {
            Some(Page::Waiting(next)) => owed.after(
                Duration::from_secs(60),
                Event::Expire {
                    key: key.to_owned(),
                    attempt: self.attempt,
                    next: next.clone(),
                },
            ),
            _ => owed,
        }
    }
}

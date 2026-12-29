//! History and directory navigation share a graph version, but each has
//! its own ordering, continuation and lifetime. IO stays in the handler.
use super::{Effect, Event, GitFailure, GitGraphRequest, GitTreeDirectory, Observed, Owed, Reply};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stream {
    History,
    Tree,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Graph {
    version: Option<String>,
    history: Walk,
    tree: Walk,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Walk {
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
    fn walk(&mut self, stream: Stream) -> &mut Walk {
        match stream {
            Stream::History => &mut self.history,
            Stream::Tree => &mut self.tree,
        }
    }

    pub(super) fn stop(&mut self, reason: GitFailure, effects: &mut Vec<Effect>) {
        self.history.stop(Stream::History, reason, effects);
        self.tree.stop(Stream::Tree, reason, effects);
    }

    pub(super) fn accept(&mut self, key: &str, version: &str, effects: &mut Vec<Effect>) {
        if self.version.as_deref() != Some(version) {
            self.stop(GitFailure::Stale, effects);
            self.version = Some(version.to_owned());
            effects.push(Effect::AcceptGraph(key.to_owned()));
        }
    }

    pub(super) fn request(
        &mut self,
        key: String,
        ask: u64,
        request: GitGraphRequest,
        directory: Option<GitTreeDirectory>,
        effects: &mut Vec<Effect>,
    ) {
        let stream = if directory.is_some() {
            Stream::Tree
        } else {
            Stream::History
        };
        let current = self.version.as_ref() == Some(&request.version);
        let walk = self.walk(stream);
        let valid = match &request.next {
            None => request.attempt > walk.attempt,
            Some(token) => walk.expects(request.attempt, token),
        };
        if !valid || !current {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        let open = request.next.is_none();
        if open {
            walk.stop(stream, GitFailure::Stale, effects);
            walk.attempt = request.attempt;
        }
        walk.page = Some(Page::Reading(ask));
        effects.push(Effect::ReadPage {
            ask,
            key,
            attempt: walk.attempt,
            open,
            directory,
        });
    }

    pub(super) fn reading(&mut self, stream: Stream, attempt: u64, ask: u64) -> bool {
        let walk = self.walk(stream);
        walk.attempt == attempt && walk.page == Some(Page::Reading(ask))
    }

    pub(super) fn finish(
        &mut self,
        stream: Stream,
        ask: u64,
        result: Reply,
        effects: &mut Vec<Effect>,
    ) {
        let walk = self.walk(stream);
        walk.page = match &result {
            Ok(Observed::Page(page)) => page.next.clone(),
            Ok(Observed::Tree(page)) => page.next.clone(),
            _ => None,
        }
        .map(Page::Waiting);
        if walk.page.is_none() {
            effects.push(Effect::StopWalk(stream));
        }
        effects.push(Effect::Answer(ask, result));
    }

    pub(super) fn expire(
        &mut self,
        stream: Stream,
        attempt: u64,
        next: String,
        effects: &mut Vec<Effect>,
    ) {
        let walk = self.walk(stream);
        if walk.expects(attempt, &next) {
            walk.stop(stream, GitFailure::Stale, effects);
        }
    }

    pub(super) fn work(&self, key: &str, mut owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
        for (stream, walk) in [(Stream::History, &self.history), (Stream::Tree, &self.tree)] {
            if let Some(Page::Waiting(next)) = &walk.page {
                owed = owed.after(
                    Duration::from_secs(60),
                    Event::Expire {
                        key: key.to_owned(),
                        stream,
                        attempt: walk.attempt,
                        next: next.clone(),
                    },
                );
            }
        }
        owed
    }
}

impl Walk {
    fn stop(&mut self, stream: Stream, reason: GitFailure, effects: &mut Vec<Effect>) {
        if let Some(page) = self.page.take() {
            effects.push(Effect::StopWalk(stream));
            if let Page::Reading(ask) = page {
                effects.push(Effect::Answer(ask, Err(reason)));
            }
        }
    }

    fn expects(&self, attempt: u64, next: &str) -> bool {
        self.attempt == attempt && matches!(&self.page, Some(Page::Waiting(token)) if token == next)
    }
}

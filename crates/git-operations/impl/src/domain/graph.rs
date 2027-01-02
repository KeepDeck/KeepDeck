//! History, search, changes and directory navigation share a graph version, but each has
//! its own ordering, continuation and lifetime. IO stays in the handler.
use super::wire::{
    GitBranchTarget, GitCommitRange, GitCommitRequest, GitFileRequest, GitGraphPage, GitGraphRecord,
    GitGraphSource, GitGraphWindowRequest, GitSearch, GitTreeDirectory,
};
use super::{Effect, Event, GitFailure, GitGraphRequest, Observed, Owed, Reply};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Listing {
    History,
    Search(GitSearch),
    Summary(GitBranchTarget),
    Tree(GitTreeDirectory),
    Changes(ChangeSource),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChangeSource {
    Parent(GitCommitRange),
    Range(super::wire::GitRangeChoice),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stream {
    History,
    Search,
    Summary,
    Tree,
    Changes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Revision {
    Change(GitCommitRequest),
    Export(super::wire::GitRangeExport),
    File(GitFileRequest),
    Trace(super::wire::GitTraceRequest),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Graph {
    version: Option<String>,
    warming: bool,
    history: Walk,
    search: Walk,
    summary: Walk,
    query: Option<GitSearch>,
    tree: Walk,
    changes: Walk,
    selection: Option<(String, usize)>,
    revision_attempt: u64,
    cancelled_change: u64,
    revision: Option<OpenFile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Walk {
    // Retain the high-water mark across EOF, expiry and V -> W -> V.
    attempt: u64,
    page: Option<Page>,
    archived: bool,
    window: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    Reading(u64),
    Waiting(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OpenFile {
    ask: u64,
    source: FileSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FileSource {
    Comparison,
    Export,
    Independent,
}

impl Graph {
    /// Budget starts with the first full snapshot, even if the second
    /// status read stalls or the client never asks for a history page.
    pub(super) fn begin_snapshot(&mut self) -> bool {
        if self.version.is_some() {
            return false;
        }
        self.warming = true;
        true
    }

    pub(super) fn stop_preload(&mut self, effects: &mut Vec<Effect>) {
        if std::mem::take(&mut self.warming) {
            effects.push(Effect::DropPreload);
        }
    }

    fn stop_file(&mut self, reason: GitFailure, effects: &mut Vec<Effect>) {
        if let Some(file) = self.revision.take() {
            effects.push(Effect::StopRevision);
            effects.push(Effect::Answer(file.ask, Err(reason)));
        }
    }

    pub(super) fn cancel_comparison(&mut self, attempt: u64, effects: &mut Vec<Effect>) {
        self.cancelled_change = self.cancelled_change.max(attempt);
        if self.revision_attempt == attempt
            && self.revision.as_ref().is_some_and(|file| file.source == FileSource::Comparison)
        {
            self.stop_file(GitFailure::Stale, effects);
        }
    }

    pub(super) fn open_file(
        &mut self,
        key: String,
        ask: u64,
        request: Revision,
        effects: &mut Vec<Effect>,
    ) {
        let (version, attempt, valid) = match &request {
            Revision::File(r) => (&r.version, r.attempt, true),
            Revision::Trace(r) => (&r.version, r.attempt, true),
            Revision::Export(r) => (
                &r.version,
                r.attempt,
                self.selection
                    .as_ref()
                    .is_some_and(|(id, count)| id == &r.selection && *count > 0),
            ),
            Revision::Change(r) => (
                &r.version,
                r.attempt,
                r.attempt > self.cancelled_change && self.selection
                    .as_ref()
                    .is_some_and(|(id, count)| id == &r.selection && (r.index as usize) < *count),
            ),
        };
        if !valid || self.version.as_ref() != Some(version) || attempt <= self.revision_attempt {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        self.stop_file(GitFailure::Stale, effects);
        self.revision_attempt = attempt;
        self.revision = Some(OpenFile {
            ask,
            source: match &request {
                Revision::Change(_) => FileSource::Comparison,
                Revision::Export(_) => FileSource::Export,
                Revision::File(_) | Revision::Trace(_) => FileSource::Independent,
            },
        });
        effects.push(Effect::ReadRevision { key, ask, request });
    }

    pub(super) fn finish_file(&mut self, ask: u64) -> bool {
        self.revision.take_if(|file| file.ask == ask).is_some()
    }

    fn walk(&mut self, stream: Stream) -> &mut Walk {
        match stream {
            Stream::History => &mut self.history,
            Stream::Search => &mut self.search,
            Stream::Summary => &mut self.summary,
            Stream::Tree => &mut self.tree,
            Stream::Changes => &mut self.changes,
        }
    }

    pub(super) fn stop(&mut self, reason: GitFailure, effects: &mut Vec<Effect>) {
        self.history.stop(Stream::History, reason, effects);
        self.search.stop(Stream::Search, reason, effects);
        self.history.drop_archive(GitGraphSource::History, reason, effects);
        self.search.drop_archive(GitGraphSource::Search, reason, effects);
        self.summary.stop(Stream::Summary, reason, effects);
        self.query = None;
        self.tree.stop(Stream::Tree, reason, effects);
        self.changes.stop(Stream::Changes, reason, effects);
        self.selection = None;
        self.stop_file(reason, effects);
    }

    pub(super) fn accept(&mut self, key: &str, version: &str, effects: &mut Vec<Effect>) {
        if self.version.as_deref() != Some(version) {
            if self.version.is_some() {
                self.stop_preload(effects);
            }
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
        listing: Listing,
        record: Option<GitGraphRecord>,
        effects: &mut Vec<Effect>,
    ) {
        let stream = match &listing {
            Listing::Tree(_) => Stream::Tree,
            Listing::History => Stream::History,
            Listing::Summary(_) => Stream::Summary,
            Listing::Search(query) => {
                if request.next.is_some() && self.query.as_ref() != Some(query) {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
                    return;
                }
                Stream::Search
            }
            Listing::Changes(_) => Stream::Changes,
        };
        let archive = match stream {
            Stream::History => Some(GitGraphSource::History),
            Stream::Search => Some(GitGraphSource::Search),
            _ => None,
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
        if !open && walk.window.is_some() {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
            return;
        }
        if open {
            walk.stop(stream, GitFailure::Stale, effects);
            if let Some(source) = archive {
                walk.drop_archive(source, GitFailure::Stale, effects);
            }
            walk.attempt = request.attempt;
            if matches!(listing, Listing::Search(GitSearch::Clear)) {
                self.query = None;
                effects.push(Effect::Answer(
                    ask,
                    Ok(Observed::Page(GitGraphPage {
                        scope: key,
                        version: request.version,
                        rows: vec![],
                        tag_range: None,
                        next: None,
                    })),
                ));
                return;
            }
            walk.archived = archive.is_some() && record.is_some();
        }
        let record = if walk.archived { record } else { None };
        walk.page = Some(Page::Reading(ask));
        if stream == Stream::History {
            self.warming = false;
        }
        if let Listing::Search(query) = &listing {
            if open {
                let mut query = query.clone();
                // The receipt opens the walk. Its token identifies later pages.
                if let GitSearch::BranchSolo { after, .. } = &mut query {
                    *after = None;
                }
                self.query = Some(query);
            }
        }
        if open && stream == Stream::Changes {
            if self.revision.as_ref().is_some_and(|file| file.source != FileSource::Independent) {
                self.stop_file(GitFailure::Stale, effects);
            }
            self.selection = None;
        }
        effects.push(Effect::ReadPage {
            ask,
            key,
            attempt: request.attempt,
            open,
            listing,
            record,
        });
    }

    pub(super) fn window(
        &mut self,
        key: String,
        ask: u64,
        request: GitGraphWindowRequest,
        effects: &mut Vec<Effect>,
    ) {
        let current = self.version.as_ref() == Some(&request.version);
        let walk = self.archive_walk(request.source);
        if !current || walk.attempt != request.attempt {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
        } else if !walk.archived {
            effects.push(Effect::Answer(ask, Ok(Observed::Window(None))));
        } else if walk.window.is_some() || matches!(walk.page, Some(Page::Reading(_))) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
        } else {
            walk.window = Some(ask);
            effects.push(Effect::ReadGraphWindow {
                key,
                ask,
                source: request.source,
                index: request.index,
            });
        }
    }

    pub(super) fn finish_window(&mut self, source: GitGraphSource, ask: u64) -> bool {
        let walk = self.archive_walk(source);
        if walk.window != Some(ask) {
            return false;
        }
        walk.window = None;
        true
    }

    fn archive_walk(&mut self, source: GitGraphSource) -> &mut Walk {
        match source {
            GitGraphSource::History => &mut self.history,
            GitGraphSource::Search => &mut self.search,
        }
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
        if let (
            Stream::Search,
            Some(GitSearch::BranchSolo { name, oid, .. }),
            Ok(Observed::Page(page)),
        ) = (stream, &self.query, &result)
        {
            if let Some(last) = page.rows.last() {
                effects.push(Effect::RememberSoloPage {
                    key: page.scope.clone(),
                    name: name.clone(),
                    tip: oid.clone(),
                    end: last.oid.clone(),
                    parent: page
                        .next
                        .as_ref()
                        .and_then(|_| last.parents.first())
                        .cloned(),
                });
            }
        }
        if let Ok(Observed::Changes(page)) = &result {
            self.selection = Some((
                page.selection.clone(),
                page.changes.last().map_or(0, |row| row.index as usize + 1),
            ));
        }
        let walk = self.walk(stream);
        walk.page = match &result {
            Ok(Observed::Changes(page)) => page.next.clone(),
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
        if self.warming {
            owed = owed.after(
                Duration::from_secs(10),
                Event::ExpirePreload(key.to_owned()),
            );
        }
        for (stream, walk) in [
            (Stream::History, &self.history),
            (Stream::Search, &self.search),
            (Stream::Tree, &self.tree),
            (Stream::Changes, &self.changes),
        ] {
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
    fn drop_archive(
        &mut self,
        source: GitGraphSource,
        reason: GitFailure,
        effects: &mut Vec<Effect>,
    ) {
        if std::mem::take(&mut self.archived) {
            effects.push(Effect::DropGraphArchive(source));
        }
        if let Some(ask) = self.window.take() {
            effects.push(Effect::Answer(ask, Err(reason)));
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_current_history_request_takes_the_preload_before_expiry() {
        let mut graph = Graph::default();
        let mut effects = Vec::new();
        assert!(graph.begin_snapshot());
        let expiry =
            Owed::nothing().after(Duration::from_secs(10), Event::ExpirePreload("key".into()));
        assert_eq!(graph.work("key", Owed::nothing()), expiry);
        graph.accept("key", "v1", &mut effects);
        assert!(!graph.begin_snapshot());
        assert_eq!(graph.work("key", Owed::nothing()), expiry);
        let mut replaced = graph.clone();
        effects.clear();
        replaced.accept("key", "v2", &mut effects);
        assert!(matches!(
            effects.as_slice(),
            [Effect::DropPreload, Effect::AcceptGraph(_)]
        ));
        let mut expired = graph.clone();
        effects.clear();
        expired.stop_preload(&mut effects);
        expired.stop_preload(&mut effects);
        assert_eq!(effects, [Effect::DropPreload]);
        assert_eq!(expired.work("key", Owed::nothing()), Owed::nothing());

        let request = |version: &str| GitGraphRequest {
            version: version.into(),
            attempt: 1,
            next: None,
        };
        graph.request(
            "key".into(),
            1,
            request("old"),
            Listing::History,
            None,
            &mut effects,
        );
        assert_eq!(graph.work("key", Owed::nothing()), expiry);
        graph.request(
            "key".into(),
            2,
            request("v1"),
            Listing::History,
            None,
            &mut effects,
        );
        assert_eq!(graph.work("key", Owed::nothing()), Owed::nothing());
    }
}

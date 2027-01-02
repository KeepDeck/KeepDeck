use super::*;
use keepdeck_fsm::Work;
use std::time::Duration;

fn step(state: &mut State, event: Event) -> Vec<Effect> {
    let next = update(state, event);
    if let Some(new) = next.state {
        *state = new;
    }
    next.effects
}

fn opened() -> State {
    let mut state = update(&reading(1), finish(1, 1)).state.unwrap();
    state
        .selected
        .as_mut()
        .unwrap()
        .graph
        .accept("1", "v", &mut vec![]);
    state
}

fn read(ask: u64, attempt: u64, next: Option<&str>) -> Event {
    Event::Graph {
        listing: Listing::History,
        record: None,
        ask,
        key: "1".into(),
        owner: "owner".into(),
        roots: roots(1),
        request: GitGraphRequest {
            version: "v".into(),
            attempt,
            next: next.map(str::to_owned),
        },
    }
}

fn page(ask: u64, attempt: u64, token: &str) -> Event {
    Event::Page {
        stream: Stream::History,
        ask,
        key: "1".into(),
        attempt,
        roots: roots(1),
        result: Ok(Observed::Page(GitGraphPage {
            scope: "1".into(),
            version: "v".into(),
            rows: vec![],
            tag_range: None,
            next: Some(token.into()),
        })),
    }
}

fn stale(ask: u64) -> Effect {
    Effect::Answer(ask, Err(GitFailure::Stale))
}

#[test]
fn reordered_starts_late_results_and_old_timers_cannot_replace_the_live_walk() {
    let mut state = opened();
    step(&mut state, read(2, 1, None));
    step(&mut state, page(2, 1, "first"));
    let timer = work(&state).into_iter().next().unwrap();
    let Work::After(delay, expired) = timer else {
        panic!()
    };
    assert_eq!(delay, Duration::from_secs(60));

    step(&mut state, read(3, 1, Some("first")));
    assert_eq!(step(&mut state, read(4, 1, Some("first"))), [stale(4)]);
    assert!(work(&state).into_iter().next().is_none());
    let moved = step(&mut state, read(5, 3, None));
    assert!(matches!(
        moved.as_slice(),
        [
            Effect::StopWalk(Stream::History),
            Effect::Answer(3, Err(GitFailure::Stale)),
            Effect::ReadPage {
                ask: 5,
                open: true,
                ..
            }
        ]
    ));
    assert_eq!(step(&mut state, read(6, 2, None)), [stale(6)]);
    let mut late = page(3, 1, "lost");
    assert!(step(&mut state, late.clone()).is_empty());
    if let Event::Page { result, .. } = &mut late {
        *result = Err(GitFailure::Changed);
    }
    assert!(step(&mut state, late).is_empty());
    step(&mut state, page(5, 3, "second"));
    assert!(step(&mut state, expired).is_empty());
    assert_eq!(step(&mut state, read(7, 3, Some("first"))), [stale(7)]);
    assert_eq!(step(&mut state, read(8, 1, Some("second"))), [stale(8)]);
    let dirty = Event::Invalidate {
        key: "1".into(),
        lost: false,
    };
    step(&mut state, dirty);
    let timers: Vec<_> = work(&state).into_iter().collect();
    assert_eq!(timers.len(), 2);
    let expiry = Event::Expire {
        stream: Stream::History,
        key: "1".into(),
        attempt: 3,
        next: "second".into(),
    };
    assert!(timers.contains(&Work::After(Duration::from_secs(60), expiry.clone())));
    assert!(timers.contains(&Work::After(
        Duration::from_millis(100),
        Event::Flush("1".into())
    )));
    assert_eq!(
        step(&mut state, expiry),
        [Effect::StopWalk(Stream::History)]
    );
    assert_eq!(step(&mut state, read(9, 3, Some("second"))), [stale(9)]);
}

#[test]
fn log_failure_leaves_snapshot_and_wait_pending_but_loss_of_access_revokes_all_three() {
    let mut state = opened();
    step(&mut state, wait(2));
    step(
        &mut state,
        Event::Snapshot {
            ask: 3,
            owner: "owner".into(),
            key: "1".into(),
            roots: roots(1),
        },
    );
    step(&mut state, read(4, 1, None));
    let mut failed = page(4, 1, "lost");
    if let Event::Page { result, .. } = &mut failed {
        *result = Err(GitFailure::Unavailable);
    }
    assert_eq!(
        step(&mut state, failed),
        [
            Effect::StopWalk(Stream::History),
            Effect::Answer(4, Err(GitFailure::Unavailable))
        ]
    );
    step(&mut state, read(5, 2, None));
    let mut late = page(5, 2, "late");
    if let Event::Page { roots: sample, .. } = &mut late {
        *sample = roots(2);
    }
    for event in [
        late,
        Event::Revoke(None),
        discover(6),
        Event::Bound("new".into()),
    ] {
        let effects = step(&mut state.clone(), event);
        assert!(effects.contains(&Effect::StopWalk(Stream::History)));
        for ask in [2, 3, 5] {
            assert!(effects.contains(&Effect::Answer(ask, Err(GitFailure::Revoked))));
        }
    }
    let failed = step(
        &mut state.clone(),
        Event::Observed {
            ask: 3,
            key: "1".into(),
            roots: roots(1),
            result: Err(GitFailure::Unavailable),
        },
    );
    for ask in [2, 3] {
        assert!(failed.contains(&Effect::Answer(ask, Err(GitFailure::Unavailable))));
    }
    assert!(failed.contains(&Effect::Answer(5, Err(GitFailure::Revoked))));
    for event in [
        Event::Page {
            stream: Stream::History,
            ask: 5,
            attempt: 2,
            key: "1".into(),
            roots: roots(1),
            result: Err(GitFailure::Changed),
        },
        Event::Observed {
            ask: 3,
            key: "1".into(),
            roots: roots(1),
            result: Err(GitFailure::Changed),
        },
    ] {
        let effects = step(&mut state.clone(), event);
        assert!(effects.contains(&Effect::StopWalk(Stream::History)));
        for ask in [2, 3, 5] {
            assert!(
                effects.contains(&Effect::Answer(ask, Err(GitFailure::Changed))),
                "{effects:?}"
            );
        }
    }
}

#[test]
fn version_round_trip_does_not_resurrect_a_retired_attempt() {
    let mut state = opened();
    step(&mut state, read(2, 5, None));
    let mut effects = vec![];
    let graph = &mut state.selected.as_mut().unwrap().graph;
    graph.accept("1", "w", &mut effects);
    assert!(effects.contains(&stale(2)) && effects.contains(&Effect::StopWalk(Stream::History)));
    graph.accept("1", "v", &mut effects);
    assert_eq!(step(&mut state, read(3, 5, None)), [stale(3)]);
    assert!(step(&mut state, page(2, 5, "old")).is_empty());
}

#[test]
fn solo_remembers_only_accepted_page_ends_and_retires_old_continuations() {
    let mut state = opened();
    let solo = |ask, attempt, version: &str, next: Option<&str>, after: Option<&str>| {
        let mut event = read(ask, attempt, next);
        if let Event::Graph {
            listing, request, ..
        } = &mut event
        {
            *listing = Listing::Search(wire::GitSearch::BranchSolo {
                name: wire::GitName::Text("refs/heads/solo".into()),
                oid: "a".repeat(40),
                after: after.map(str::to_owned),
            });
            request.version = version.into();
        }
        event
    };
    let end = "b".repeat(40);
    let result = |ask, token| {
        let mut event = page(ask, 1, token);
        if let Event::Page {
            stream,
            result: Ok(Observed::Page(page)),
            ..
        } = &mut event
        {
            *stream = Stream::Search;
            page.rows.push(wire::GitGraphRow {
                oid: end.clone(),
                parents: vec!["c".repeat(40)],
                author: String::new(),
                subject: String::new(),
                timestamp: 0,
                author_truncated: false,
                subject_truncated: false,
            });
        }
        event
    };

    step(&mut state, solo(2, 1, "v", None, None));
    assert!(matches!(step(&mut state, result(2, "old")).as_slice(), [
        Effect::RememberSoloPage { end: issued, parent: Some(_), .. },
        Effect::Answer(2, Ok(Observed::Page(_))),
    ] if issued == &end));
    step(&mut state, solo(3, 1, "v", Some("old"), None));
    let mut effects = vec![];
    state
        .selected
        .as_mut()
        .unwrap()
        .graph
        .accept("1", "w", &mut effects);
    assert!(effects.contains(&stale(3)));
    assert!(step(&mut state, result(3, "late")).is_empty());
    assert_eq!(
        step(&mut state, solo(4, 1, "w", Some("old"), None)),
        [stale(4)]
    );
    assert!(matches!(
        step(&mut state, solo(5, 2, "w", None, Some(&end))).as_slice(),
        [Effect::ReadPage {
            ask: 5,
            open: true,
            ..
        },]
    ));
    let mut confirmation = page(5, 2, "resumed");
    if let Event::Page {
        stream,
        result: Ok(Observed::Page(page)),
        ..
    } = &mut confirmation
    {
        *stream = Stream::Search;
        page.version = "w".into();
    }
    assert!(matches!(
        step(&mut state, confirmation).as_slice(),
        [Effect::Answer(5, Ok(Observed::Page(_)))]
    ));
    for (ask, name, oid) in [
        (6, "refs/heads/other", "a".repeat(40)),
        (7, "refs/heads/solo", "d".repeat(40)),
    ] {
        let mut mismatched = solo(ask, 2, "w", Some("resumed"), None);
        if let Event::Graph { listing, .. } = &mut mismatched {
            *listing = Listing::Search(wire::GitSearch::BranchSolo {
                name: wire::GitName::Text(name.into()),
                oid,
                after: None,
            });
        }
        assert_eq!(step(&mut state, mismatched), [stale(ask)]);
    }
    assert_eq!(
        step(&mut state, solo(8, 2, "w", Some("old"), None)),
        [stale(8)]
    );
    assert!(matches!(
        step(&mut state, solo(9, 2, "w", Some("resumed"), None)).as_slice(),
        [Effect::ReadPage { ask: 9, open: false, .. }]
    ));
    assert_eq!(
        step(&mut state, solo(10, 2, "w", Some("resumed"), None)),
        [stale(10)]
    );
}

#[test]
fn changing_directory_preserves_history_but_new_tips_retire_both() {
    let mut state = opened();
    let tree = |ask, attempt| {
        let mut event = read(ask, attempt, None);
        if let Event::Graph { listing, .. } = &mut event {
            *listing = Listing::Tree(wire::GitTreeDirectory {
                commit: "a".repeat(40),
                path: wire::GitName::Text(format!("folder-{attempt}")),
            });
        }
        event
    };
    step(&mut state, read(2, 1, None));
    step(&mut state, page(2, 1, "history"));
    assert!(matches!(
        step(&mut state, tree(3, 1)).as_slice(),
        [Effect::ReadPage {
            listing: Listing::Tree(_),
            ..
        }]
    ));
    let moved = step(&mut state, tree(4, 2));
    assert!(moved.contains(&stale(3)));
    assert!(moved.contains(&Effect::StopWalk(Stream::Tree)));
    assert!(!moved.contains(&Effect::StopWalk(Stream::History)));
    assert!(matches!(
        step(&mut state, read(5, 1, Some("history"))).as_slice(),
        [Effect::ReadPage {
            open: false,
            listing: Listing::History,
            ..
        }]
    ));
    let mut effects = vec![];
    state
        .selected
        .as_mut()
        .unwrap()
        .graph
        .accept("1", "new", &mut effects);
    assert!(effects.contains(&stale(4)) && effects.contains(&stale(5)));
    assert!(step(
        &mut state,
        Event::Page {
            key: "1".into(),
            ask: 4,
            attempt: 2,
            stream: Stream::Tree,
            roots: roots(1),
            result: Err(GitFailure::Changed)
        }
    )
    .is_empty());
}

#[test]
fn closing_a_diff_stops_only_its_own_attempt_even_when_ipc_is_reordered() {
    let mut state = opened();
    state.selected.as_mut().unwrap().comparison.accept("1", "v", &mut vec![]);
    let compare = |ask| Event::Compare {
        ask,
        key: "1".into(),
        owner: "owner".into(),
        request: GitLocalRequest {
            version: "v".into(),
            index: 0,
            view: wire::GitLocalView::Working,
            attempt: ask,
        },
        roots: roots(1),
    };
    let close = |owner: &str, key: &str, attempt| Event::CancelComparison {
        owner: owner.into(),
        key: key.into(),
        local: true,
        attempt,
    };
    assert!(step(&mut state, close("owner", "1", 2)).is_empty());
    assert_eq!(step(&mut state, compare(2)), vec![stale(2)]);
    step(&mut state, compare(3));
    for event in [close("owner", "1", 2), close("old", "1", 3), close("owner", "0", 3)] {
        assert!(step(&mut state, event).is_empty());
    }
    assert_eq!(
        step(&mut state, close("owner", "1", 3)),
        vec![Effect::StopComparison, stale(3)]
    );
    assert!(step(&mut state, Event::ReadFinished {
        ask: 3,
        key: "1".into(),
        roots: roots(1),
        result: Err(GitFailure::Changed),
    }).is_empty());
    assert!(matches!(step(&mut state, compare(4)).as_slice(), [Effect::ReadComparison { .. }]));
}

#[test]
fn replacing_a_commit_cancels_its_diff_but_not_an_independent_file() {
    let mut state = opened();
    let range = wire::GitCommitRange {
        commit: "a".repeat(40),
        parent: None,
    };
    let changes = |ask, attempt| {
        let mut event = read(ask, attempt, None);
        if let Event::Graph { listing, .. } = &mut event {
            *listing = Listing::Changes(crate::domain::ChangeSource::Parent(range.clone()));
        }
        event
    };
    let open = |ask, request| Event::Revision {
        ask,
        key: "1".into(),
        owner: "owner".into(),
        request,
        roots: roots(1),
    };
    let diff = |ask, index| {
        open(
            ask,
            Revision::Change(wire::GitCommitRequest {
                attempt: ask,
                version: "v".into(),
                selection: "s".into(),
                index,
            }),
        )
    };
    step(&mut state, changes(2, 1));
    step(
        &mut state,
        Event::Page {
            stream: Stream::Changes,
            ask: 2,
            key: "1".into(),
            attempt: 1,
            roots: roots(1),
            result: Ok(Observed::Changes(wire::GitCommitPage {
                scope: "1".into(),
                version: "v".into(),
                range: range.clone(),
                selection: "s".into(),
                next: Some("more".into()),
                changes: vec![wire::GitCommitChange {
                    index: 0,
                    kind: wire::GitCommitKind::Added,
                    score: None,
                    before: None,
                    after: Some(wire::GitCommitSide {
                        path: wire::GitName::Text("x".into()),
                        mode: 0o100644,
                        oid: "b".repeat(40),
                    }),
                }],
            })),
        },
    );
    let close = |attempt| Event::CancelComparison {
        owner: "owner".into(),
        key: "1".into(),
        local: false,
        attempt,
    };
    assert_eq!(step(&mut state, diff(3, 1)), vec![stale(3)]);
    step(&mut state, diff(3, 0));
    assert_eq!(step(&mut state, close(3)), vec![Effect::StopRevision, stale(3)]);
    step(&mut state, diff(4, 0));
    assert!(step(&mut state, close(3)).is_empty());
    let replaced = step(&mut state, changes(5, 2));
    assert!(replaced.contains(&Effect::StopRevision));
    assert!(replaced.contains(&stale(4)));
    assert_eq!(step(&mut state, diff(6, 0)), vec![stale(6)]);
    let file = open(
        7,
        Revision::File(wire::GitFileRequest {
            attempt: 7,
            version: "v".into(),
            commit: range.commit.clone(),
            path: wire::GitName::Text("x".into()),
        }),
    );
    step(&mut state, file);
    assert!(step(&mut state, close(7)).is_empty());
    assert!(!step(&mut state, changes(8, 3)).contains(&Effect::StopRevision));
    let late = Event::ReadFinished {
        ask: 4,
        key: "1".into(),
        roots: roots(1),
        result: Err(GitFailure::Changed),
    };
    assert!(step(&mut state, late).is_empty());
    let revoked = step(&mut state, Event::Revoke(None));
    assert!(revoked.contains(&Effect::Answer(7, Err(GitFailure::Revoked))));
}

#[test]
fn a_branch_continuation_is_bound_to_both_its_filter_and_target() {
    use crate::domain::wire::{GitBranchTarget, GitHistoryBase, GitSearch};
    let mut state = opened();
    let request = |ask, next, base: &str, filter: Option<&str>| {
        let mut event = read(ask, 1, next);
        if let Event::Graph { listing, .. } = &mut event {
            *listing = Listing::Search(GitSearch::BranchRange {
                target: GitBranchTarget {
                    head: "a".repeat(40),
                    base: GitHistoryBase::Commit {
                        oid: base.repeat(40),
                    },
                },
                filter: filter.map(str::to_owned),
            });
        }
        event
    };
    step(&mut state, request(2, None, "b", None));
    let mut result = page(2, 1, "more");
    if let Event::Page { stream, .. } = &mut result {
        *stream = Stream::Search;
    }
    step(&mut state, result);
    assert_eq!(
        step(&mut state, request(3, Some("more"), "c", None)),
        [stale(3)]
    );
    assert_eq!(
        step(&mut state, request(4, Some("more"), "b", Some("x"))),
        [stale(4)]
    );
    assert!(matches!(
        step(&mut state, request(5, Some("more"), "b", None)).as_slice(),
        [Effect::ReadPage { open: false, .. }]
    ));
}

#[test]
fn summary_replacement_and_late_results_leave_the_search_cursor_alone() {
    use crate::domain::wire::{GitBranchTarget, GitHistoryBase, GitSearch};
    let mut state = opened();
    let target = GitBranchTarget {
        head: "a".repeat(40),
        base: GitHistoryBase::Commit {
            oid: "b".repeat(40),
        },
    };
    let search = |ask, next| {
        let mut event = read(ask, 1, next);
        if let Event::Graph { listing, .. } = &mut event {
            *listing = Listing::Search(GitSearch::Text { text: "hit".into() });
        }
        event
    };
    let summary = |ask, attempt, next| {
        let mut event = read(ask, attempt, next);
        if let Event::Graph { listing, .. } = &mut event {
            *listing = Listing::Summary(target.clone());
        }
        event
    };
    step(&mut state, search(2, None));
    assert!(matches!(
        step(&mut state, summary(3, 1, None)).as_slice(),
        [Effect::ReadPage {
            listing: Listing::Summary(_),
            ..
        }]
    ));
    assert_eq!(step(&mut state, summary(4, 2, Some("next"))), [stale(4)]);
    let newer = step(&mut state, summary(5, 2, None));
    assert!(matches!(
        newer.as_slice(),
        [
            Effect::StopWalk(Stream::Summary),
            Effect::Answer(3, Err(GitFailure::Stale)),
            Effect::ReadPage { ask: 5, .. }
        ]
    ));
    let late = Event::Page {
        stream: Stream::Summary,
        ask: 3,
        key: "1".into(),
        attempt: 1,
        roots: roots(1),
        result: Err(GitFailure::Changed),
    };
    assert!(step(&mut state, late).is_empty());
    let mut result = page(2, 1, "matches");
    if let Event::Page { stream, .. } = &mut result {
        *stream = Stream::Search;
    }
    step(&mut state, result);
    assert!(matches!(
        step(&mut state, search(6, Some("matches"))).as_slice(),
        [Effect::ReadPage { open: false, .. }]
    ));
    let stop = step(&mut state, Event::Revoke(None));
    for (stream, ask) in [(Stream::Search, 6), (Stream::Summary, 5)] {
        assert!(stop.contains(&Effect::StopWalk(stream)));
        assert!(stop.contains(&Effect::Answer(ask, Err(GitFailure::Revoked))));
    }
}

#[test]
fn replacing_or_clearing_search_leaves_the_history_continuation_intact() {
    use crate::domain::wire::GitSearch;
    let mut state = opened();
    let search = |ask, attempt, next, query| {
        let mut event = read(ask, attempt, next);
        if let Event::Graph { listing, .. } = &mut event {
            *listing = Listing::Search(query);
        }
        event
    };
    let author = GitSearch::Author { text: "Ada".into() };
    step(&mut state, read(2, 1, None));
    step(&mut state, page(2, 1, "graph"));
    step(&mut state, search(3, 1, None, author.clone()));
    let mut result = page(3, 1, "matches");
    if let Event::Page { stream, .. } = &mut result {
        *stream = Stream::Search;
    }
    step(&mut state, result);
    assert_eq!(
        step(&mut state, search(4, 1, Some("matches"), GitSearch::Clear)),
        [stale(4)]
    );
    step(&mut state, search(5, 1, Some("matches"), author.clone()));
    assert!(
        matches!(step(&mut state, search(6, 2, None, GitSearch::Clear)).as_slice(),
        [Effect::StopWalk(Stream::Search), Effect::Answer(5, Err(GitFailure::Stale)),
        Effect::Answer(6, Ok(Observed::Page(page)))] if page.rows.is_empty() && page.next.is_none())
    );
    assert_eq!(step(&mut state, search(7, 1, None, author)), [stale(7)]);
    assert!(matches!(
        step(&mut state, read(8, 1, Some("graph"))).as_slice(),
        [Effect::ReadPage {
            listing: Listing::History,
            open: false,
            ..
        }]
    ));
}

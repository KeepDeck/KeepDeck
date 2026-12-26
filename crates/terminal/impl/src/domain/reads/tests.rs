//! A need that comes for a record being read for another: when it raises that
//! read, and when that read brings what it needs.

use super::*;

const RECORD: Reserve = Reserve {
    session: 1,
    generation: 0,
    id: 7,
};

const OTHER: Reserve = Reserve { id: 8, ..RECORD };

/// `source`'s need for `kind` of [`RECORD`].
fn need(source: Source, kind: ReadKind, priority: Priority) -> Event {
    need_of(RECORD, source, kind, priority)
}

/// [`need`], the record being `reserve`.
fn need_of(reserve: Reserve, source: Source, kind: ReadKind, priority: Priority) -> Event {
    Event::Need {
        source,
        request: RequestId(1),
        reserve,
        kind,
        priority,
    }
}

/// `event` told to `reads`: its effects.
fn tell(reads: &mut Reads, event: Event) -> Vec<Effect> {
    let next = update(reads, event);
    if let Some(next) = next.state {
        *reads = next;
    }
    next.effects
}

/// The one read of [`RECORD`] issued now, for `kind` at `priority`.
fn issued(reads: &mut Reads, kind: ReadKind, priority: Priority) -> AttemptId {
    issued_of(reads, RECORD, kind, priority)
}

/// [`issued`], the read of `reserve`.
fn issued_of(reads: &mut Reads, reserve: Reserve, kind: ReadKind, priority: Priority) -> AttemptId {
    let effects = tell(reads, Event::Issue);
    let attempt = reads.attempt().expect("a read issued").id;
    let enqueued = Effect::Enqueue {
        attempt,
        reserve,
        kind,
        priority,
    };
    assert_eq!(effects, [enqueued]);
    attempt
}

fn loaded(source: Source) -> Effect {
    Effect::Loaded {
        source,
        request: RequestId(1),
    }
}

fn finished(attempt: AttemptId) -> Event {
    Event::Finished {
        attempt,
        outcome: Outcome::Loaded,
    }
}

/// A frame comes to need the record already being read for the link under the
/// pointer. The one read serves both: raised once while it waits for the
/// worker, and not at all once the worker has started it.
#[test]
fn a_read_a_visible_need_joins_is_raised_once_and_only_before_it_starts() {
    let (frame, link) = (Source::Frame(ViewId(1)), Source::Text(ViewId(1)));
    let visible = need(frame, ReadKind::Full, Priority::Visible);
    let background = need(link, ReadKind::Full, Priority::Background);
    let mut waiting = Reads::new();
    assert_eq!(tell(&mut waiting, background), []);
    let attempt = issued(&mut waiting, ReadKind::Full, Priority::Background);
    let mut started = waiting.clone();

    // The frame's need comes first, then the start.
    let raised = Effect::Promote {
        attempt,
        priority: Priority::Visible,
    };
    assert_eq!(tell(&mut waiting, visible), [raised]);
    assert_eq!(tell(&mut waiting, visible), [], "raised already");
    assert_eq!(tell(&mut waiting, Event::Issue), [], "no second read");
    assert_eq!(tell(&mut waiting, Event::Started { attempt }), []);

    // The start comes first, then the frame's need.
    assert_eq!(tell(&mut started, Event::Started { attempt }), []);
    assert_eq!(tell(&mut started, visible), [], "too late to raise it");
    assert_eq!(tell(&mut started, Event::Issue), [], "no second read");

    // Either way both were waiting for that one read, and nothing is left.
    for mut reads in [waiting, started] {
        assert_eq!(reads.choice(), None, "neither waits for another read");
        let served = tell(&mut reads, finished(attempt));
        assert_eq!(served, [loaded(frame), loaded(link)]);
        assert_eq!(tell(&mut reads, Event::Issue), []);
    }
}

/// The window needs a record's geometry and a frame the whole of it, the
/// second once the first one's read has started. The whole brings the
/// geometry too; the geometry leaves the frame waiting for a read of its own,
/// which it does not ask for again.
#[test]
fn a_whole_read_serves_a_late_need_of_geometry_and_not_the_other_way_round() {
    let (window, frame) = (Source::Window, Source::Frame(ViewId(1)));
    let geometry = need(window, ReadKind::Geometry, Priority::Background);
    let whole = need(frame, ReadKind::Full, Priority::Visible);

    let mut reads = Reads::new();
    assert_eq!(tell(&mut reads, whole), []);
    let attempt = issued(&mut reads, ReadKind::Full, Priority::Visible);
    assert_eq!(tell(&mut reads, Event::Started { attempt }), []);
    assert_eq!(tell(&mut reads, geometry), []);
    let served = tell(&mut reads, finished(attempt));
    assert_eq!(served, [loaded(window), loaded(frame)]);
    assert_eq!(reads.needs().next(), None);
    assert_eq!(tell(&mut reads, finished(attempt)), [], "told once");
    assert_eq!(tell(&mut reads, Event::Issue), [], "nothing left to read");

    let mut reads = Reads::new();
    assert_eq!(tell(&mut reads, geometry), []);
    let first = issued(&mut reads, ReadKind::Geometry, Priority::Background);
    assert_eq!(tell(&mut reads, Event::Started { attempt: first }), []);
    assert_eq!(tell(&mut reads, whole), []);
    assert_eq!(tell(&mut reads, Event::Issue), [], "one read at a time");
    assert_eq!(tell(&mut reads, finished(first)), [loaded(window)]);
    let left: Vec<Source> = reads.needs().map(|need| need.source).collect();
    assert_eq!(left, [frame]);
    let second = issued(&mut reads, ReadKind::Full, Priority::Visible);
    assert_eq!(tell(&mut reads, Event::Started { attempt: second }), []);
    assert_eq!(tell(&mut reads, finished(first)), [], "over already");
    assert_eq!(tell(&mut reads, finished(second)), [loaded(frame)]);
    assert_eq!(reads.needs().next(), None);
    assert_eq!(tell(&mut reads, finished(second)), [], "told once");
    assert_eq!(tell(&mut reads, Event::Issue), [], "nothing left to read");
}

/// The window needs a record's geometry and the frames of two views the whole
/// of it, all before a read is issued: the one read is whole and visible,
/// whoever came first, and each of the three is told of it once.
#[test]
fn needs_of_one_record_that_wait_together_are_served_by_one_whole_read() {
    let window = Source::Window;
    let [one, other] = [1, 2].map(|view| Source::Frame(ViewId(view)));
    let geometry = need(window, ReadKind::Geometry, Priority::Background);
    let [whole, whole_other] =
        [one, other].map(|frame| need(frame, ReadKind::Full, Priority::Visible));
    for (first, needs) in [
        ("the window", [geometry, whole, whole_other]),
        ("a frame", [whole, whole_other, geometry]),
    ] {
        let mut reads = Reads::new();
        for need in needs {
            assert_eq!(tell(&mut reads, need), [], "{first} first");
        }
        let attempt = issued(&mut reads, ReadKind::Full, Priority::Visible);
        assert_eq!(tell(&mut reads, Event::Started { attempt }), []);
        assert_eq!(reads.choice(), None, "{first} first: no one waits on");
        let served = tell(&mut reads, finished(attempt));
        assert_eq!(served.len(), 3, "{first} first: {served:?}");
        for source in [window, one, other] {
            assert!(served.contains(&loaded(source)), "{first}: {served:?}");
        }
        assert_eq!(reads.needs().next(), None, "{first} first");
        assert_eq!(tell(&mut reads, finished(attempt)), [], "told once");
        assert_eq!(tell(&mut reads, Event::Issue), [], "nothing left to read");
    }
}

/// Two views' frames wait for one read, and one gives its need up before the
/// read starts: the read goes on for the other. The one that left is told
/// nothing, unless it comes back meanwhile: then by its new request alone.
#[test]
fn a_shared_read_outlives_one_who_leaves_and_serves_it_only_if_it_comes_back() {
    let [leaves, stays] = [1, 2].map(|view| Source::Frame(ViewId(view)));
    let mut without = Reads::new();
    for frame in [leaves, stays] {
        let whole = need(frame, ReadKind::Full, Priority::Visible);
        assert_eq!(tell(&mut without, whole), []);
    }
    let attempt = issued(&mut without, ReadKind::Full, Priority::Visible);
    let left = Event::Cancel {
        source: leaves,
        request: RequestId(1),
    };
    assert_eq!(tell(&mut without, left), [], "the other waits for it still");

    let mut back = without.clone();
    let again = Event::Need {
        source: leaves,
        request: RequestId(2),
        reserve: RECORD,
        kind: ReadKind::Full,
        priority: Priority::Visible,
    };
    assert_eq!(tell(&mut back, again), [], "it joins the same read");
    let loaded_again = Effect::Loaded {
        source: leaves,
        request: RequestId(2),
    };

    for (mut reads, told) in [
        (without, vec![loaded(stays)]),
        (back, vec![loaded_again, loaded(stays)]),
    ] {
        assert_eq!(tell(&mut reads, Event::Started { attempt }), []);
        assert_eq!(reads.choice(), None, "no one waits for another read");
        assert_eq!(tell(&mut reads, finished(attempt)), told);
        assert_eq!(reads.needs().next(), None);
        assert_eq!(tell(&mut reads, finished(attempt)), [], "told once");
        assert_eq!(tell(&mut reads, Event::Issue), [], "nothing left to read");
    }
}

/// The worker takes a read as the last need for it is given up, too late for
/// the queue to bring it back. The read is asked back once if its start is not
/// heard of yet, and not at all after. Either way it runs to its end, tells
/// no one, and leaves the next read free to be issued.
#[test]
fn a_read_taken_as_its_last_need_leaves_runs_to_its_end_and_tells_no_one() {
    let [leaves, comes] = [1, 2].map(|view| Source::Frame(ViewId(view)));
    let whole = |frame| need(frame, ReadKind::Full, Priority::Visible);
    let mut taken = Reads::new();
    assert_eq!(tell(&mut taken, whole(leaves)), []);
    let attempt = issued(&mut taken, ReadKind::Full, Priority::Visible);
    let left = Event::Cancel {
        source: leaves,
        request: RequestId(1),
    };
    let started = Event::Started { attempt };
    for heard in [
        [(left, vec![Effect::Cancel { attempt }]), (started, vec![])],
        [(started, vec![]), (left, vec![])],
    ] {
        let mut reads = taken.clone();
        for (event, effects) in heard {
            assert_eq!(tell(&mut reads, event), effects, "{event:?}");
        }
        let running = reads.attempt().map(|running| running.id);
        assert_eq!(running, Some(attempt), "until the worker is done");
        assert_eq!(tell(&mut reads, finished(attempt)), [], "no one to tell");
        assert_eq!(reads.attempt(), None);
        assert_eq!(tell(&mut reads, whole(comes)), []);
        let next = issued(&mut reads, ReadKind::Full, Priority::Visible);
        assert_ne!(next, attempt, "a read of its own");
    }
}

/// A view scrolls on while a record is read for its frame, and the frame
/// needs another one now: the old request is withdrawn after the new one
/// came, as the wheel does it. What is left of the old one takes nothing
/// from the new, which has its own read next and is told of that alone.
#[test]
fn a_frame_turned_to_another_record_loses_nothing_to_its_old_request() {
    let frame = Source::Frame(ViewId(1));
    let mut reads = Reads::new();
    let old = need(frame, ReadKind::Full, Priority::Visible);
    assert_eq!(tell(&mut reads, old), []);
    let first = issued(&mut reads, ReadKind::Full, Priority::Visible);
    assert_eq!(tell(&mut reads, Event::Started { attempt: first }), []);

    let turned = Event::Need {
        source: frame,
        request: RequestId(2),
        reserve: OTHER,
        kind: ReadKind::Full,
        priority: Priority::Visible,
    };
    assert_eq!(tell(&mut reads, turned), []);
    let withdrawn = Event::Cancel {
        source: frame,
        request: RequestId(1),
    };
    assert_eq!(tell(&mut reads, withdrawn), []);
    let current = reads.need(frame).map(|need| (need.request, need.reserve));
    assert_eq!(current, Some((RequestId(2), OTHER)));
    assert_eq!(tell(&mut reads, finished(first)), [], "not what it needs");

    let second = issued_of(&mut reads, OTHER, ReadKind::Full, Priority::Visible);
    assert_eq!(tell(&mut reads, finished(first)), [], "over already");
    let running = reads.attempt().map(|running| running.id);
    assert_eq!(running, Some(second), "not ended by the old one");
    assert_eq!(tell(&mut reads, Event::Started { attempt: second }), []);
    let loaded = Effect::Loaded {
        source: frame,
        request: RequestId(2),
    };
    assert_eq!(tell(&mut reads, finished(second)), [loaded]);
    assert_eq!(reads.needs().next(), None);
    assert_eq!(tell(&mut reads, finished(second)), [], "told once");
    assert_eq!(tell(&mut reads, Event::Issue), [], "nothing left to read");
}

/// Two views' frames wait for a record each, and the first one's comes to
/// nothing: found unreadable before its read is issued, or its read issued
/// and ended without data. Its frame is told so once and is not read for
/// again; the other's record is read next, though not asked for anew.
#[test]
fn a_record_that_comes_to_nothing_lets_the_next_one_be_read() {
    let [first, second] = [1, 2].map(|view| Source::Frame(ViewId(view)));
    let mut waiting = Reads::new();
    for (reserve, frame) in [(RECORD, first), (OTHER, second)] {
        let whole = need_of(reserve, frame, ReadKind::Full, Priority::Visible);
        assert_eq!(tell(&mut waiting, whole), []);
    }
    let mut taken = waiting.clone();
    let attempt = issued(&mut taken, ReadKind::Full, Priority::Visible);

    let request = RequestId(1);
    let unreadable = Event::Unavailable { reserve: RECORD };
    let failed = Effect::Failed {
        source: first,
        request,
    };
    let cancelled = Event::Finished {
        attempt,
        outcome: Outcome::Cancelled,
    };
    let dropped = Effect::Dropped {
        source: first,
        request,
    };
    for (mut reads, ended, told) in [(waiting, unreadable, failed), (taken, cancelled, dropped)] {
        assert_eq!(tell(&mut reads, ended), [told]);
        assert_eq!(reads.attempt(), None, "{ended:?}");
        let left: Vec<Source> = reads.needs().map(|need| need.source).collect();
        assert_eq!(left, [second], "{ended:?}");

        let next = issued_of(&mut reads, OTHER, ReadKind::Full, Priority::Visible);
        assert_eq!(tell(&mut reads, ended), [], "told once");
        assert_eq!(tell(&mut reads, Event::Started { attempt: next }), []);
        assert_eq!(tell(&mut reads, finished(next)), [loaded(second)]);
        assert_eq!(tell(&mut reads, Event::Issue), [], "nothing left to read");
    }
}

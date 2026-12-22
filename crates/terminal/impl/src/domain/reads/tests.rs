//! A need that joins the read issued for another: when it raises it.

use super::*;

const RECORD: Reserve = Reserve {
    session: 1,
    generation: 0,
    id: 7,
};

/// `source`'s need for the whole of [`RECORD`].
fn need(source: Source, priority: Priority) -> Event {
    Event::Need {
        source,
        request: RequestId(1),
        reserve: RECORD,
        kind: ReadKind::Full,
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

/// A frame comes to need the record already being read for the link under the
/// pointer. The one read serves both: raised once while it waits for the
/// worker, and not at all once the worker has started it.
#[test]
fn a_read_a_visible_need_joins_is_raised_once_and_only_before_it_starts() {
    let (frame, link) = (Source::Frame(ViewId(1)), Source::Text(ViewId(1)));
    let visible = need(frame, Priority::Visible);
    let mut waiting = Reads::new();
    assert_eq!(tell(&mut waiting, need(link, Priority::Background)), []);
    let issued = tell(&mut waiting, Event::Issue);
    let attempt = waiting.attempt().expect("the link's read").id;
    let enqueued = Effect::Enqueue {
        attempt,
        reserve: RECORD,
        kind: ReadKind::Full,
        priority: Priority::Background,
    };
    assert_eq!(issued, [enqueued]);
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
    let loaded = [frame, link].map(|source| Effect::Loaded {
        source,
        request: RequestId(1),
    });
    let finished = Event::Finished {
        attempt,
        outcome: Outcome::Loaded,
    };
    for mut reads in [waiting, started] {
        assert_eq!(reads.choice(), None, "neither waits for another read");
        assert_eq!(tell(&mut reads, finished), loaded);
        assert_eq!(tell(&mut reads, Event::Issue), []);
    }
}

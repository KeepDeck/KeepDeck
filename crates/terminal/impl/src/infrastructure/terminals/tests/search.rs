//! A view's search on real threads: what its Frame tints, what the page is
//! told, the selection a Find offers, a long history read a chunk at a
//! time while output is read between two chunks, an old hit in a history
//! written to the disk, and the person's cleanup of such histories.

use keepdeck_vt::record::MAX_LINES;

use super::pointer::{left, point, shown};
use super::*;
use crate::domain::frame::SpanLook;
use crate::domain::pointer::Action;
use crate::domain::search::{Findings, Search, SearchOptions};
use crate::infrastructure::packer::HistoryUsage;
use crate::infrastructure::spill_file::tests::TemporaryDir;
use crate::infrastructure::terminals::{
    history_window_rows, Answered, Cleanup, CleanupReport, Cleared,
};

const V: ViewId = ViewId(A.0);

/// The page's first Find of `query`, offering the selection or not.
fn find(query: &str, offered: bool) -> Search {
    Search::Find {
        query: query.into(),
        options: SearchOptions::default(),
        offered,
        asked: 1,
    }
}

/// What V's search tells the page.
fn found(findings: Findings) -> Said {
    Said::Out(Out::Found { view: V, findings })
}

/// What the first Find of `query` tells.
fn counted(query: &str, count: u32, current: Option<u32>, scanning: bool) -> Findings {
    Findings::Counted {
        asked: 1,
        query: query.into(),
        count,
        current,
        scanning,
        incomplete: false,
    }
}

/// A Frame's tints: each one's row, columns and colour.
fn tints(frame: &Frame) -> Vec<(u16, u16, u16, Rgba)> {
    frame
        .highlights
        .iter()
        .filter(|span| span.look == SpanLook::Tint)
        .map(|span| (span.row, span.start_col, span.end_col, span.color))
        .collect()
}

/// What A hands out, up to the first thing `last` picks.
fn until(ears: &mut Ears, last: impl Fn(&Said) -> bool) -> Vec<Said> {
    until_from(ears, A, last)
}

/// What `from` — a session, or the view of its number — hands out, up to
/// the first thing `last` picks.
fn until_from(ears: &mut Ears, from: SessionId, last: impl Fn(&Said) -> bool) -> Vec<Said> {
    let mut heard = Vec::new();
    loop {
        let said = ears.expect(from).said;
        let done = last(&said);
        heard.push(said);
        if done {
            return heard;
        }
    }
}

#[test]
fn a_find_tints_its_hits_in_the_view_and_tells_the_page_what_it_found() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("alpha beta\r\nalpha"));
    let _ = ears.frame(A);
    let t = theme();

    assert_eq!(terminals.search(A, V, find("alpha", false)), Took::Taken);
    assert_eq!(
        tints(&ears.frame(A).0),
        [(0, 0, 5, t.found), (1, 0, 5, t.found_current)]
    );
    assert_eq!(
        ears.expect(A).said,
        found(counted("alpha", 2, Some(1), false))
    );
    // Output's hits are told, and its own Frame holds them: the current
    // one stays.
    terminals.output(A, bytes("\r\nalpha gamma"));
    assert_eq!(
        ears.expect(A).said,
        found(counted("alpha", 3, Some(2), false))
    );
    assert_eq!(
        tints(&ears.frame(A).0),
        [
            (0, 0, 5, t.found),
            (1, 0, 5, t.found_current),
            (2, 0, 5, t.found)
        ]
    );
    terminals.search(A, V, Search::Older);
    assert_eq!(
        tints(&ears.frame(A).0),
        [
            (0, 0, 5, t.found_current),
            (1, 0, 5, t.found),
            (2, 0, 5, t.found)
        ]
    );
    assert_eq!(
        ears.expect(A).said,
        found(counted("alpha", 3, Some(3), false))
    );
    terminals.search(A, V, Search::End);
    assert_eq!(tints(&ears.frame(A).0), []);
    assert_eq!(ears.expect(A).said, found(Findings::Ended { asked: 1 }));
    ears.nothing_more(&terminals, A);
    assert_eq!(terminals.search(B, V, Search::End), Took::NoTerminal);
}

#[test]
fn a_find_that_offers_the_selection_searches_its_text() {
    let (terminals, mut ears) = shown(GRID);
    terminals.output(A, bytes("hello there\r\nthere again"));
    let _ = ears.frame(A);
    // A double click takes `there`.
    let none = Mods::default();
    point(&terminals, left(Action::Down, 1, none, 30.0, 2.0));
    point(&terminals, left(Action::Down, 2, none, 30.0, 2.0));
    point(&terminals, left(Action::Up, 2, none, 30.0, 2.0));
    terminals.search(A, V, find("typed", true));
    let heard = until(&mut ears, |said| {
        matches!(said, Said::Out(Out::Found { .. }))
    });
    assert_eq!(
        heard.last(),
        Some(&found(counted("there", 2, Some(1), false)))
    );
}

#[test]
fn a_long_history_is_read_a_chunk_at_a_time_and_output_between_two_chunks() {
    // A's feeder waits as it first tells what the search found: what the
    // screen's lines hold, with the history's reading begun.
    let (open, terminals, mut ears) =
        terminals_with_a_gate(|said| matches!(said, Said::Out(Out::Found { .. })));
    terminals.set_history_limit(30_000);
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    for from in (0..20_000).step_by(2_000) {
        terminals.output(A, lines(from..from + 2_000));
    }
    until(
        &mut ears,
        |said| matches!(said, Said::Shown(frame) if text(frame).contains("line 19999")),
    );
    terminals.search(A, V, find("line", false));
    terminals.output(A, bytes("tail"));
    open.send(()).expect("the gate");
    let heard = until(&mut ears, |said| {
        matches!(
            said,
            Said::Out(Out::Found {
                findings: Findings::Counted {
                    scanning: false,
                    ..
                },
                ..
            })
        )
    });
    let counts: Vec<u32> = heard
        .iter()
        .filter_map(|said| match said {
            Said::Out(Out::Found {
                findings: Findings::Counted { count, .. },
                ..
            }) => Some(*count),
            _ => None,
        })
        .collect();
    assert!(counts.len() > 2, "told as it reads: {counts:?}");
    assert_eq!(counts.last(), Some(&20_000), "every line's hit");
    assert!(
        heard
            .iter()
            .any(|said| matches!(said, Said::Shown(frame) if text(frame).ends_with("tail"))),
        "output read before the reading's end"
    );
}

#[test]
fn a_lower_history_limit_drops_the_hits_of_the_lines_it_evicts_at_once() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, lines(0..500));
    until(
        &mut ears,
        |said| matches!(said, Said::Shown(frame) if text(frame).contains("line 499")),
    );
    let read = |said: &Said| match said {
        Said::Out(Out::Found {
            findings:
                Findings::Counted {
                    count,
                    scanning: false,
                    ..
                },
            ..
        }) => Some(*count),
        _ => None,
    };
    terminals.search(A, V, find("line", false));
    let heard = until(&mut ears, |said| read(said).is_some());
    assert_eq!(heard.last().and_then(read), Some(500));
    // An idle program prints nothing more: the limit alone shows it.
    terminals.set_history_limit(100);
    let heard = until(&mut ears, |said| read(said).is_some());
    let count = heard.last().and_then(read).expect("counted");
    assert!(
        (1..500).contains(&count),
        "the evicted lines' hits went: {count}"
    );
}

fn shown_and_found(ears: &mut Ears, expected: &Findings) -> Arc<Frame> {
    let mut frame = None;
    let mut heard = false;
    while frame.is_none() || !heard {
        match ears.expect(A).said {
            Said::Shown(shown) => frame = Some(shown),
            Said::Out(Out::Found { findings, .. }) if &findings == expected => heard = true,
            _ => {}
        }
    }
    frame.expect("a shown Frame")
}

#[test]
fn output_after_an_empty_find_counts_and_follows_without_revealing() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, lines(0..300));
    let _ = until(&mut ears, |said| {
        matches!(said, Said::Shown(frame) if text(frame).contains("line 299"))
    });
    terminals.search(A, V, find("error", false));
    let _ = until(&mut ears, |said| {
        matches!(
            said,
            Said::Out(Out::Found {
                findings: Findings::Counted {
                    count: 0,
                    scanning: false,
                    ..
                },
                ..
            })
        )
    });

    terminals.output(A, bytes("\r\nerror hit"));
    let frame = shown_and_found(&mut ears, &counted("error", 1, Some(1), false));
    let shown = text(&frame);
    let row = shown
        .lines()
        .position(|line| line.contains("error hit"))
        .expect("the hit's row");
    let t = theme();
    assert!(
        tints(&frame).contains(&(row as u16, 0, 5, t.found_current)),
        "{shown:?} {:?}",
        tints(&frame)
    );

    terminals.output(A, bytes("\r\ntail 0\r\ntail 1\r\ntail 2\r\ntail 3\r\ntail 4\r\ntail 5\r\ntail 6\r\ntail 7\r\ntail 8\r\ntail 9"));
    let heard = until(&mut ears, |said| {
        matches!(said, Said::Shown(frame) if text(frame).ends_with("tail 9"))
    });
    let last = heard
        .iter()
        .rev()
        .find_map(|said| match said {
            Said::Shown(frame) => Some(frame.clone()),
            _ => None,
        })
        .expect("a Frame");
    assert!(text(&last).ends_with("tail 9"), "following output");
    assert!(text(&last).lines().all(|line| !line.contains("line 0")));
}

#[test]
fn an_evicted_hit_gives_way_to_the_oldest_surviving_one_and_highlights_it() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.set_history_limit(10);
    terminals.output(A, bytes("alpha 0\r\nalpha 1\r\nx\r\nx\r\nx\r\nx"));
    let _ = until(&mut ears, |said| {
        matches!(said, Said::Shown(frame) if text(frame).contains("alpha 1"))
    });
    terminals.search(A, V, find("alpha", false));
    let _ = shown_and_found(&mut ears, &counted("alpha", 2, Some(1), false));
    terminals.search(A, V, Search::Older);
    let _ = shown_and_found(&mut ears, &counted("alpha", 2, Some(2), false));

    let mut output = "\r\nx".repeat(1100);
    output.push_str("\r\nalpha 2\r\nalpha 3");
    output.push_str(&"\r\nx".repeat(12));
    terminals.output(A, bytes(&output));
    let frame = shown_and_found(&mut ears, &counted("alpha", 2, Some(2), false));
    let shown = text(&frame);
    let row2 = shown
        .lines()
        .position(|line| line.contains("alpha 2"))
        .expect("the nearest newer hit");
    let row3 = shown
        .lines()
        .position(|line| line.contains("alpha 3"))
        .expect("the newest hit");
    let t = theme();
    let visible = tints(&frame);
    assert!(
        visible.contains(&(row2 as u16, 0, 5, t.found_current)),
        "nearest newer is current: {visible:?} {shown:?}"
    );
    assert!(
        visible.contains(&(row3 as u16, 0, 5, t.found)),
        "newest is other hit: {visible:?} {shown:?}"
    );

}

#[test]
fn a_view_let_go_while_its_find_reads_the_history_tells_nothing_more() {
    // A's feeder waits at each title its program sets, until let on.
    let (on, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    let (terminals, mut ears) = terminals_with(move |session, said| {
        if session == A && matches!(said, Said::Out(Out::Fact(Fact::Title(_)))) {
            let _ = lock(&held).recv_timeout(WAIT);
        }
    });
    terminals.set_history_limit(30_000);
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    for from in (0..20_000).step_by(2_000) {
        terminals.output(A, lines(from..from + 2_000));
    }
    until(
        &mut ears,
        |said| matches!(said, Said::Shown(frame) if text(frame).contains("line 19999")),
    );
    // Held at a title, then the Find and a second title behind it: let on,
    // the feeder reads the screen's lines and tells the first count, its
    // first chunk of the history waiting behind the second title.
    terminals.output(A, bytes("\x1b]2;one\x07"));
    terminals.search(A, V, find("line", false));
    terminals.output(A, bytes("\x1b]2;two\x07"));
    on.send(()).expect("the first title");
    let heard = until(&mut ears, |said| {
        matches!(said, Said::Out(Out::Found { .. }))
    });
    assert_eq!(
        heard.last(),
        Some(&found(counted("line", 32, Some(1), true))),
        "the live zone (the screen and its bucket's history tail), the rest still to read"
    );
    // The page lets V go while the feeder is held at the second title: its
    // reading is still out.
    let mut layout = holes(&[]);
    layout.gone = vec![V];
    terminals.layout(layout, &[]);
    on.send(()).expect("the second title");
    let heard = until(
        &mut ears,
        |said| matches!(said, Said::Out(Out::Fact(Fact::Title(title))) if title == "two"),
    );
    assert!(heard.contains(&Said::Forgot), "V forgotten: {heard:?}");
    assert!(
        !heard
            .iter()
            .any(|said| matches!(said, Said::Out(Out::Found { .. }))),
        "{heard:?}"
    );
    // The chunk that waited is read first; one read after it all the same
    // would be behind the first question, and before the second.
    ears.handled(&terminals);
    ears.nothing_more(&terminals, A);
}

#[derive(Clone, Copy)]
enum HeldClose {
    Sync,
    Timeout,
}

fn a_lines_with_hits(hits: &[usize]) -> Vec<u8> {
    let mut text = String::new();
    for line in 0..150 {
        if line > 0 {
            text.push_str("\r\n");
        }
        if hits.contains(&line) {
            text.push_str(&format!("hit A-{line:03} filler"));
        } else {
            text.push_str(&format!("A-{line:03} filler"));
        }
    }
    text.into_bytes()
}

fn a_lines_with_one_history_hit() -> Vec<u8> {
    a_lines_with_hits(&[60])
}

fn a_lines_with_hits_across_the_edge() -> Vec<u8> {
    a_lines_with_hits(&[60, 100, 140])
}

fn b_lines_with_hits_across_the_edge() -> Vec<u8> {
    let mut text = String::from("\r\n");
    for line in 150..270 {
        if line > 150 {
            text.push_str("\r\n");
        }
        match line {
            200 => text.push_str("hit B-200"),
            260 => text.push_str("hit B-260"),
            _ => text.push_str(&format!("B-{line} filler")),
        }
    }
    text.into_bytes()
}

fn shown_with_findings(ears: &mut Ears, expected: &Findings, target: &str) -> Arc<Frame> {
    let mut frame: Option<Arc<Frame>> = None;
    let mut heard = false;
    while !(heard && frame.as_ref().is_some_and(|shown| text(shown).contains(target))) {
        match ears.expect(A).said {
            Said::Shown(shown) => frame = Some(shown),
            Said::Out(Out::Found { findings, .. }) if &findings == expected => heard = true,
            _ => {}
        }
    }
    frame.expect("a shown Frame")
}

fn assert_current_hit(frame: &Frame, line: &str) {
    let shown = text(frame);
    let row = shown
        .lines()
        .position(|shown| shown.contains(line))
        .expect("the current hit's row");
    let col = line.find("hit").expect("the query in the hit");
    let t = theme();
    assert!(
        tints(frame).contains(&(
            row as u16,
            col as u16,
            col as u16 + 3,
            t.found_current
        )),
        "{shown:?} {:?}",
        tints(frame)
    );
}

fn check_navigation_after_the_frame(terminals: &Terminals, ears: &mut Ears) {
    terminals.search(A, V, Search::Older);
    let frame = shown_with_findings(ears, &counted("hit", 3, Some(3), false), "hit A-060 filler");
    assert_current_hit(&frame, "hit A-060 filler");

    terminals.search(A, V, Search::Newer);
    let frame = shown_with_findings(ears, &counted("hit", 3, Some(2), false), "hit B-200");
    assert_current_hit(&frame, "hit B-200");

    terminals.search(A, V, Search::Newer);
    let frame = shown_with_findings(ears, &counted("hit", 3, Some(1), false), "hit B-260");
    assert_current_hit(&frame, "hit B-260");
}

fn search_held_through_part_of_frame_b(closing: HeldClose) {
    let (reached_tx, reached) = mpsc::channel();
    let (open_tx, open_rx) = mpsc::channel::<()>();
    let gate = Mutex::new(Some(open_rx));
    let (terminals, mut ears) = terminals_with(move |session, said| {
        if session == A
            && matches!(
                said,
                Said::Out(Out::Fact(Fact::Title(title))) if title == "gate"
            )
        {
            if let Some(open_rx) = lock(&gate).take() {
                let _ = reached_tx.send(());
                let _ = open_rx.recv_timeout(WAIT);
            }
        }
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    let mut first = a_lines_with_one_history_hit();
    first.extend_from_slice(b"\x1b]2;gate\x07");
    terminals.output(A, first);
    reached.recv_timeout(WAIT).expect("the feeder reaches the gate");

    terminals.search(A, V, find("hit", false));
    terminals.output(A, bytes(OPEN));
    terminals.output(A, b_lines_with_hits_across_the_edge());
    terminals.search(A, V, Search::Older);
    terminals.output(A, bytes("\x1b]2;part-b\x07"));
    open_tx.send(()).expect("the gate opens");

    let before = until(&mut ears, |said| {
        matches!(
            said,
            Said::Out(Out::Fact(Fact::Title(title))) if title == "part-b"
        )
    });
    assert!(
        before.iter().any(|said| matches!(said, Said::Shown(frame) if text(frame).contains("A-149 filler"))),
        "frame A was shown: {before:?}"
    );
    for said in &before {
        match said {
            Said::Shown(frame) => {
                let shown = text(frame);
                assert!(!shown.contains("B-"), "part of B was shown: {shown:?}");
                assert!(
                    tints(frame).is_empty(),
                    "unfinished search was shown: {:?}",
                    tints(frame)
                );
            }
            Said::Out(Out::Found { findings, .. }) => match findings {
                Findings::Counted { count, current, .. } => assert_eq!(
                    (*count, *current),
                    (0, None),
                    "unfinished screen findings: {findings:?}"
                ),
                other => panic!("unexpected findings before frame B: {other:?}"),
            },
            _ => {}
        }
    }

    terminals.output(A, bytes("\x1b]2;after-scanned\x07"));
    let after_scanned = until(&mut ears, |said| {
        matches!(
            said,
            Said::Out(Out::Fact(Fact::Title(title))) if title == "after-scanned"
        )
    });
    assert!(
        after_scanned.iter().all(|said| matches!(
            said,
            Said::Out(Out::Fact(Fact::Title(title))) if title == "after-scanned"
        )),
        "deferred scanned chunk spoke before frame B: {after_scanned:?}"
    );

    if matches!(closing, HeldClose::Sync) {
        terminals.output(A, bytes(CLOSE));
    }
    let frame = shown_with_findings(&mut ears, &counted("hit", 3, Some(2), false), "hit B-200");
    assert_current_hit(&frame, "hit B-200");
    check_navigation_after_the_frame(&terminals, &mut ears);
}

#[test]
fn search_waits_for_the_closed_frame_before_showing_its_hits() {
    search_held_through_part_of_frame_b(HeldClose::Sync);
}

#[test]
fn search_waits_for_the_hold_timer_when_the_frame_is_not_closed() {
    search_held_through_part_of_frame_b(HeldClose::Timeout);
}

fn check_navigation_across_buckets_after_the_frame(terminals: &Terminals, ears: &mut Ears) {
    terminals.search(A, V, Search::Newer);
    let frame = shown_with_findings(ears, &counted("hit", 5, Some(3), false), "hit A-140 filler");
    assert_current_hit(&frame, "hit A-140 filler");

    terminals.search(A, V, Search::Newer);
    let frame = shown_with_findings(ears, &counted("hit", 5, Some(2), false), "hit B-200");
    assert_current_hit(&frame, "hit B-200");

    terminals.search(A, V, Search::Newer);
    let frame = shown_with_findings(ears, &counted("hit", 5, Some(1), false), "hit B-260");
    assert_current_hit(&frame, "hit B-260");
}

fn search_navigation_held_through_part_of_frame_b(closing: HeldClose) {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, a_lines_with_hits_across_the_edge());
    until(&mut ears, |said| {
        matches!(said, Said::Shown(frame) if text(frame).contains("A-149 filler"))
    });
    terminals.search(A, V, find("hit", false));
    let _ = shown_with_findings(
        &mut ears,
        &counted("hit", 3, Some(1), false),
        "hit A-140 filler",
    );

    terminals.output(A, bytes(OPEN));
    terminals.output(A, b_lines_with_hits_across_the_edge());
    terminals.search(A, V, Search::Older);
    terminals.output(A, bytes("\x1b]2;held\x07"));
    let held = until(&mut ears, |said| {
        matches!(said, Said::Out(Out::Fact(Fact::Title(title))) if title == "held")
    });
    assert!(
        held
            .iter()
            .any(|said| matches!(said, Said::Shown(frame) if text(frame).contains("hit A-140 filler"))),
        "frame A was shown: {held:?}"
    );
    for said in &held {
        match said {
            Said::Shown(frame) => {
                let shown = text(frame);
                assert!(!shown.contains("B-"), "part of B was shown: {shown:?}");
                assert!(
                    !shown.contains("hit A-100 filler"),
                    "the queued step was revealed early: {shown:?}"
                );
            }
            Said::Out(Out::Found { .. }) => {
                panic!("query findings spoke on the unfinished frame: {said:?}")
            }
            _ => {}
        }
    }

    if matches!(closing, HeldClose::Sync) {
        terminals.output(A, bytes(CLOSE));
    }
    let frame = shown_with_findings(&mut ears, &counted("hit", 5, Some(4), false), "hit A-100 filler");
    assert_current_hit(&frame, "hit A-100 filler");
    check_navigation_across_buckets_after_the_frame(&terminals, &mut ears);
}

#[test]
fn navigation_waits_for_the_closed_frame_before_revealing_the_next_hit() {
    search_navigation_held_through_part_of_frame_b(HeldClose::Sync);
}

#[test]
fn navigation_waits_for_the_hold_timer_when_the_frame_is_not_closed() {
    search_navigation_held_through_part_of_frame_b(HeldClose::Timeout);
}

/// `session`'s output for the tests of a history on the disk: a marker on
/// its oldest line, numbered lines up to `past`, and another marker on its
/// newest, the screen's.
fn marked(terminals: &Terminals, session: SessionId, past: usize) {
    terminals.output(session, bytes("old marker\r\n"));
    terminals.output(session, lines(1..past));
    terminals.output(session, bytes("new marker"));
}

/// What the screen shows of [`marked`]'s output up to `past`.
fn screen_of(past: usize) -> String {
    let mut rows: Vec<String> = (past - 4..past).map(|n| format!("line {n}")).collect();
    rows.push("new marker".into());
    rows.join("\n")
}

/// What the history files take once `ready` says so of it: looked at a
/// millisecond apart, as the worker counts each file on its own thread,
/// for at most [`WAIT`].
fn usage_until(
    terminals: &Terminals,
    what: &str,
    ready: impl Fn(&HistoryUsage) -> bool,
) -> HistoryUsage {
    let end = Instant::now() + WAIT;
    loop {
        let usage = terminals.history_usage();
        if ready(&usage) {
            return usage;
        }
        assert!(Instant::now() < end, "{what}: {usage:?}");
        thread::sleep(Duration::from_millis(1));
    }
}

/// A history on a real disk, a marker on its oldest line, far past the
/// window, and another on its newest: the person scrolls the view back to
/// the oldest lines and down again, the old hit is found and the view moves
/// back to it, and the whole buffer is copied across the window's boundary,
/// every line as it was fed, by its number.
///
/// Proven here: the history wrote its files — what they take on the disk,
/// looked at until it is some, for at most [`WAIT`] — the Frames a scroll
/// shows at the top and back at the bottom, the old hit counted and moved
/// to, the Frame the search moves the view back to, after the bottom's, and
/// the copy's exact text.
/// Not proven here: that the old block's body was let go of in memory and
/// read back from the disk for the Frame — nothing the terminals hand out
/// tells it, and the same text comes from memory too. The feeder's own test
/// of a released block read back proves that, on one feeder.
#[test]
fn an_old_hit_on_the_disk_is_found_shown_and_copied_across_the_window() {
    let dir = TemporaryDir::new();
    let (terminals, mut ears) = terminals_in(10_000, Some(dir.0.clone()), |_, _| ());
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    let past = 6_000;
    marked(&terminals, A, past);
    let _ = until(&mut ears, |said| {
        matches!(said, Said::Shown(frame) if text(frame).ends_with("new marker"))
    });
    let _ = usage_until(&terminals, "the history wrote nothing to the disk", |usage| {
        usage.total.bytes > 0
    });
    let top = "old marker\nline 1\nline 2\nline 3\nline 4";
    let bottom = screen_of(past);

    // The person scrolls the view far past the top, which it stops at, and
    // as far down again, which brings it back to the screen: no glide, as
    // the gesture, which has phases, does not end. No Frame shown before
    // holds the oldest line.
    up(&terminals, V, 1_000_000.0, Mods::default(), 1000, 100);
    let heard = until(&mut ears, |said| {
        matches!(said, Said::Shown(frame) if text(frame).contains("old marker"))
    });
    let Some(Said::Shown(frame)) = heard.last() else {
        unreachable!("until ends on the Frame it waits for")
    };
    assert_eq!(text(frame), top, "the history's first lines, in their order");
    terminals.scroll(touch(-1_000_000.0, Phase::Changed, 1200));
    let _ = until(&mut ears, |said| matches!(said, Said::Shown(frame) if text(frame) == bottom));

    // The Find stands on the newest hit, on the screen.
    terminals.search(A, V, find("marker", false));
    let newest = found(counted("marker", 2, Some(1), false));
    let _ = until(&mut ears, |said| *said == newest);
    // The older one is the oldest line: the view moves back to the top.
    terminals.search(A, V, Search::Older);
    let older = found(counted("marker", 2, Some(2), false));
    let heard = until(&mut ears, |said| {
        matches!(said, Said::Shown(frame) if text(frame).contains("old marker"))
    });
    let Some(Said::Shown(frame)) = heard.last() else {
        unreachable!("until ends on the Frame it waits for")
    };
    assert_eq!(text(frame), top, "the search moved the view back to the top");
    assert_eq!(tints(frame), [(0, 4, 10, theme().found_current)]);
    if !heard.contains(&older) {
        let _ = until(&mut ears, |said| *said == older);
    }

    let whole = String::from("old marker\n")
        + &(1..past).map(|n| format!("line {n}\n")).collect::<String>()
        + "new marker";
    assert_eq!(
        copy(&terminals, A),
        Copied::Text {
            lines: u32::try_from(past + 1).expect("a count of lines"),
            bytes: u32::try_from(whole.len()).expect("a count of bytes"),
        },
        "every line, the window's and those past it"
    );
    assert_eq!(ears.pasteboard.texts(), [whole]);
}

/// A's second view, the one the cleanup's test scrolls.
const SECOND: ViewId = ViewId(3);

/// What the cleanup of every terminal's history reports.
fn clean(terminals: &Terminals) -> CleanupReport {
    let (done, report) = mpsc::channel();
    let (removed, usage) = mpsc::channel();
    terminals.clean_history(
        Cleanup::Clear,
        move |report| {
            let _ = done.send(report);
        },
        move |remaining| {
            let _ = removed.send(remaining);
        },
    );
    let mut report = report.recv_timeout(WAIT).expect("the cleanup reports");
    report.usage = Some(
        usage
            .recv_timeout(WAIT)
            .expect("the cleanup accounts for files"),
    );
    report
}

/// What `session` answered a cleanup of every terminal.
fn answered(report: &CleanupReport, session: SessionId) -> Option<Answered> {
    let mut answers = report.answers.iter().filter(|each| each.session == session);
    let answer = answers.next().map(|each| each.answer);
    assert!(answers.next().is_none(), "{session:?} answers once");
    answer
}

/// How many files of `session`'s history `usage` counts.
fn files_of(usage: &HistoryUsage, session: SessionId) -> usize {
    usage
        .sessions
        .iter()
        .filter(|row| row.session == session)
        .map(|row| row.usage.files)
        .sum()
}

/// The Find of `query` the page asks for the `asked`-th time.
fn find_again(query: &str, asked: u32) -> Search {
    Search::Find {
        query: query.into(),
        options: SearchOptions::default(),
        offered: false,
        asked,
    }
}

/// What the Find asked for the `asked`-th time tells once it read all,
/// standing on the newest of `count` hits.
fn counted_all(query: &str, asked: u32, count: u32) -> Findings {
    Findings::Counted {
        asked,
        query: query.into(),
        count,
        current: Some(1),
        scanning: false,
        incomplete: false,
    }
}

/// Two terminals' histories on a real disk, one shown in two views: the
/// person's cleanup drops each one's old lines on the disk — gone from the
/// search and from the scroll — keeps each one's tail and screen whole,
/// and their files go; a cleanup again finds nothing and breaks nothing.
///
/// One whole block of each history lies past the window and the next one
/// crosses into it: once a history wrote anything, that block is all it
/// writes, and all a cleanup may drop — the tail stays in memory alone.
///
/// Proven here: both histories wrote that block, and the old marker of each
/// is found before; each terminal answers the cleanup once, its lines
/// cleared, none kept; after, the files' bytes come down to none, and
/// nothing waits to go — the reads that might hold a file over; each Find
/// finds the newest marker alone, on its screen as it was; A's second view,
/// scrolled to the top before, is shown from the first line of the block
/// after by the cleanup itself, and shows no old line; each one's copy is
/// its tail exactly; a second cleanup leaves all of it as it was. Not proven
/// here: a removal held by a read in flight as the cleanup comes — nothing
/// here can hold a read open for it — and the domain's boundary, which its
/// own tests of `clearing` prove.
#[test]
fn a_cleanup_drops_each_terminals_old_lines_on_the_disk_and_keeps_its_tail() {
    let dir = TemporaryDir::new();
    let (terminals, mut ears) = terminals_in(10_000, Some(dir.0.clone()), |_, _| ());
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    let second = SessionId(SECOND.0);
    lay(&terminals, &[view(A, GRID), view(B, GRID), view(A, GRID).as_view(SECOND.0)]);
    for shown in [A, B, second] {
        let _ = ears.frame(shown);
    }
    let block = usize::from(MAX_LINES);
    let past = history_window_rows(usize::from(GRID.rows)) + block + block / 2;
    let screen = screen_of(past);
    // The first line of B's tail is its own, as long as A's: the two tails
    // are told apart, and lie alike.
    marked(&terminals, A, past);
    terminals.output(B, bytes("old marker\r\n"));
    terminals.output(B, lines(1..block));
    terminals.output(B, bytes(&format!("LINE {block}\r\n")));
    terminals.output(B, lines(block + 1..past));
    terminals.output(B, bytes("new marker"));
    for shown in [A, B, second] {
        let _ = until_from(&mut ears, shown, |said| {
            matches!(said, Said::Shown(frame) if text(frame) == screen)
        });
    }
    let before = usage_until(&terminals, "both histories write", |usage| {
        [A, B].iter().all(|&session| files_of(usage, session) > 0)
    });
    for session in [A, B] {
        assert_eq!(files_of(&before, session), 1, "{session:?}'s one block past the window");
    }
    for session in [A, B] {
        let view = ViewId(session.0);
        terminals.search(session, view, find("marker", false));
        let both = Said::Out(Out::Found {
            view,
            findings: counted("marker", 2, Some(1), false),
        });
        let _ = until_from(&mut ears, session, |said| *said == both);
        terminals.search(session, view, Search::End);
        let ended = Said::Out(Out::Found {
            view,
            findings: Findings::Ended { asked: 1 },
        });
        let _ = until_from(&mut ears, session, |said| *said == ended);
    }
    // The person scrolls A's second view to the top, and leaves it there:
    // the gesture, which has phases, does not end.
    let top = "old marker\nline 1\nline 2\nline 3\nline 4";
    up(&terminals, SECOND, 1_000_000.0, Mods::default(), 1000, 100);
    let heard = until_from(&mut ears, second, |said| {
        matches!(said, Said::Shown(frame) if text(frame).contains("old marker"))
    });
    let Some(Said::Shown(frame)) = heard.last() else {
        unreachable!("until ends on the Frame it waits for")
    };
    assert_eq!(text(frame), top, "the history's first lines, in their order");
    // Nothing shown before the cleanup is heard after it.
    for shown in [A, B, second] {
        ears.nothing_more(&terminals, shown);
    }

    let report = clean(&terminals);
    let applied = Answered::Cleared {
        cleared: Cleared::Applied { kept: false },
    };
    assert_eq!(report.answers.len(), 2, "each terminal answers");
    for session in [A, B] {
        assert_eq!(answered(&report, session), Some(applied), "{session:?}");
    }
    assert_eq!(report.kept, Some(false));
    assert!(report.usage.is_some(), "the worker's usage");
    let after = usage_until(&terminals, "the cleared files go", |usage| {
        usage.total.files == 0 && usage.total.pending == 0
    });
    assert_eq!(after.total.bytes, 0, "nothing left on the disk");
    assert!(before.total.bytes > after.total.bytes);

    // Each Find finds the newest marker alone, where the screen shows it.
    for session in [A, B] {
        let view = ViewId(session.0);
        terminals.search(session, view, find_again("marker", 2));
        let newest = Said::Out(Out::Found {
            view,
            findings: counted_all("marker", 2, 1),
        });
        let heard = until_from(&mut ears, session, |said| {
            matches!(said, Said::Shown(frame) if !tints(frame).is_empty())
        });
        let Some(Said::Shown(frame)) = heard.last() else {
            unreachable!("until ends on the Frame it waits for")
        };
        assert_eq!(text(frame), screen, "{session:?}'s screen as it was");
        assert_eq!(tints(frame), [(4, 4, 10, theme().found_current)]);
        if !heard.contains(&newest) {
            let _ = until_from(&mut ears, session, |said| *said == newest);
        }
    }
    // The cleanup itself shows A's second view, left at the top, from the
    // block after.
    let first = (block..block + 5)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let heard = until_from(&mut ears, second, |said| {
        matches!(said, Said::Shown(frame) if text(frame) == first)
    });
    assert!(
        !heard
            .iter()
            .any(|said| matches!(said, Said::Shown(frame) if text(frame).contains("old marker"))),
        "no old line shown after the cleanup: {heard:?}"
    );
    let tail = (block..past)
        .map(|n| format!("line {n}\n"))
        .collect::<String>()
        + "new marker";
    let tail_of_b = tail.replacen("line", "LINE", 1);
    let copied = Copied::Text {
        lines: u32::try_from(past - block + 1).expect("a count of lines"),
        bytes: u32::try_from(tail.len()).expect("a count of bytes"),
    };
    for session in [A, B] {
        assert_eq!(copy(&terminals, session), copied, "{session:?}'s tail, every line of it");
    }

    // A cleanup again: nothing is on the disk to drop, and nothing moves.
    let again = clean(&terminals);
    let nothing = Answered::Cleared {
        cleared: Cleared::Nothing { kept: false },
    };
    assert_eq!(again.answers.len(), 2, "each terminal answers");
    for session in [A, B] {
        assert_eq!(answered(&again, session), Some(nothing), "{session:?}");
    }
    let usage = again.usage.expect("the worker's usage");
    assert_eq!(usage.total, after.total, "nothing more counted, nor less");
    for session in [A, B] {
        assert_eq!(copy(&terminals, session), copied, "{session:?}'s tail as it was");
    }
    assert_eq!(
        ears.pasteboard.texts(),
        [&*tail, &*tail_of_b, &*tail, &*tail_of_b],
        "A's and B's, each time"
    );
}

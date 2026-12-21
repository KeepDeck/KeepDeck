//! A view's search on real threads: what its Frame tints, what the page is
//! told, the selection a Find offers, a long history read a chunk at a
//! time while output is read between two chunks, and an old hit in a history
//! written to the disk.

use super::pointer::{left, point, shown};
use super::*;
use crate::domain::frame::SpanLook;
use crate::domain::pointer::Action;
use crate::domain::search::{Findings, Search, SearchOptions};
use crate::infrastructure::spill_file::tests::TemporaryDir;
use crate::infrastructure::terminals::HISTORY_WINDOW_ROWS;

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
    let mut heard = Vec::new();
    loop {
        let said = ears.expect(A).said;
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
    ears.silent(A);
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
    ears.silent(A);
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
    let past = HISTORY_WINDOW_ROWS + 1_000;
    terminals.output(A, bytes("old marker\r\n"));
    terminals.output(A, lines(1..past));
    terminals.output(A, bytes("new marker"));
    let _ = until(&mut ears, |said| {
        matches!(said, Said::Shown(frame) if text(frame).ends_with("new marker"))
    });
    // The worker counts each file as it writes it, on its own thread.
    let end = Instant::now() + WAIT;
    while terminals.history_usage().total.bytes == 0 {
        assert!(Instant::now() < end, "the history wrote nothing to the disk");
        thread::sleep(Duration::from_millis(1));
    }
    let top = "old marker\nline 1\nline 2\nline 3\nline 4";
    let bottom = format!(
        "line {}\nline {}\nline {}\nline {}\nnew marker",
        past - 4,
        past - 3,
        past - 2,
        past - 1
    );

    // The person scrolls the view far past the top, which it stops at, and
    // as far down again, which brings it back to the screen: no glide, as
    // the gesture, which has phases, does not end. No Frame shown before
    // holds the oldest line.
    up(&terminals, &mut ears, V, 1_000_000.0, Mods::default(), 1000, 100);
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

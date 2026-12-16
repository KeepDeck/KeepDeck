//! A view's search on real threads: what its Frame tints, what the page is
//! told, the selection a Find offers, and a long history read a chunk at a
//! time while output is read between two chunks.

use super::pointer::{left, point, shown};
use super::*;
use crate::domain::frame::SpanLook;
use crate::domain::pointer::Action;
use crate::domain::search::{Findings, Search, SearchOptions};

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

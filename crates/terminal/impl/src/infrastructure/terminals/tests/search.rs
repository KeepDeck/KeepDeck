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
        capped: false,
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
        Some(&found(counted("line", 4, Some(1), true))),
        "the screen's lines, the history still to read"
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

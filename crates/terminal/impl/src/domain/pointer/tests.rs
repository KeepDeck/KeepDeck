//! What lies under the pointer, on what keepdeck-vt read from real bytes,
//! and the pointer's arithmetic.

use keepdeck_vt::record::{load, prepare_spill};
use keepdeck_vt::{
    pack, Finished, LineNo, Reserve, RowId, VtEmulator, WindowAction, WindowOutcome,
};

use super::*;
use crate::domain::display::Drawn;
use crate::domain::frame::Viewport;
use crate::domain::links::{FindReferences, Link, LinkKind, LONGEST};
use crate::domain::metrics::CellMetrics;
use crate::domain::screen_for_tests::{drawn, feed, moment, screen, METRICS};
use crate::domain::selection::LINE_END;
use crate::domain::under::{LineRead, LinkRead, LinkTold, Moment, Untold, WordRead};
use crate::domain::views::Metrics;

fn point(line: u64, col: u32) -> TextPoint {
    TextPoint {
        line: LineNo(line),
        col,
    }
}

/// Three lines on a 20 × 3 screen: a word, wide characters, a URL.
fn three() -> VtEmulator {
    screen(
        20,
        3,
        "hello there\r\n日本 x\r\nsee https://a.b/c".as_bytes(),
    )
}

/// An app that names nothing in a text.
fn no_references(_: &str) -> Vec<std::ops::Range<usize>> {
    Vec::new()
}

fn at(x: f64, y: f64) -> CssPoint {
    CssPoint { x, y }
}

/// What lies under `at` in that frame, all of it read, the screen as it was
/// drawn.
fn hit(
    em: &mut VtEmulator,
    cols: u16,
    rows: u16,
    viewport: Viewport,
    metrics: Metrics,
    at: CssPoint,
) -> Hit {
    let drawn = drawn(em, cols, rows, viewport, metrics);
    let Some(place) = Place::of(&drawn, at) else {
        return Hit::default();
    };
    let now = moment(&drawn);
    let word = WordRead::of(&drawn, &place).step(em, now);
    let line = LineRead::of(&drawn, &place).step(em, now);
    let link = place.cell.and_then(|_| {
        LinkRead::over(&drawn, &place, no_references)
            .step(em, now)
            .expect("read")
    });
    Hit {
        text: Some(TextHit {
            word: word.expect("read"),
            line: Some(line.expect("read")),
            ..TextHit::of(&place)
        }),
        link: link.map(|told| told.found),
    }
}

/// The link a click at `at` in that frame opens.
fn link(
    em: &mut VtEmulator,
    cols: u16,
    rows: u16,
    viewport: Viewport,
    metrics: Metrics,
    at: CssPoint,
) -> Option<Link> {
    let drawn = drawn(em, cols, rows, viewport, metrics);
    let place = Place::of(&drawn, at)?;
    let told = LinkRead::near(&drawn, &place, no_references).step(em, moment(&drawn));
    told.expect("read").map(|told| told.found.link)
}

/// The cell under `at` in a view of the whole screen of [`three`].
fn cell(em: &mut VtEmulator, x: f64, y: f64) -> Option<TextPoint> {
    let drawn = drawn(em, 20, 3, Viewport::Bottom, METRICS);
    Place::of(&drawn, at(x, y)).and_then(|place| place.cell)
}

fn text(em: &mut VtEmulator, viewport: Viewport, x: f64, y: f64) -> TextHit {
    hit(em, 20, 3, viewport, METRICS, at(x, y))
        .text
        .expect("a row under it")
}

#[test]
fn a_boundary_is_the_nearest_one_to_the_pointer() {
    let mut em = three();
    let on = |em: &mut VtEmulator, x| text(em, Viewport::Bottom, x, 1.0);
    // The cell is the one under it; the boundary moves on past its middle.
    assert_eq!(cell(&mut em, 1.0, 1.0), Some(point(0, 0)));
    assert_eq!(on(&mut em, 2.0).point, point(0, 0));
    assert_eq!(on(&mut em, 2.1).point, point(0, 1));
    assert_eq!(cell(&mut em, 2.1, 1.0), Some(point(0, 0)));
    // From the first column to past the last.
    assert_eq!(on(&mut em, -30.0).point, point(0, 0));
    assert_eq!(on(&mut em, 500.0).point, point(0, 20));
    assert_eq!(cell(&mut em, 500.0, 1.0), None, "beside the grid");
}

#[test]
fn a_boundary_on_a_wide_character_s_tail_moves_past_it() {
    let mut em = three();
    // Row 1: `日` in cells 0–1. Its middle rounds to its tail: past it.
    assert_eq!(text(&mut em, Viewport::Bottom, 4.0, 6.0).point, point(1, 2));
}

#[test]
fn the_row_under_the_pointer_and_past_the_view_its_edge_row() {
    let mut em = three();
    let below = text(&mut em, Viewport::Bottom, 2.1, 100.0);
    assert_eq!(below.point, point(2, 1), "the last row shown");
    assert_eq!(below.beyond, 15);
    let above = text(&mut em, Viewport::Bottom, 2.1, -10.0);
    assert_eq!(above.point, point(0, 1));
    assert_eq!(above.beyond, -4);
    assert_eq!(text(&mut em, Viewport::Bottom, 2.1, 7.0).beyond, 0);
    // A view a row tall pinned on line 1: its row is it.
    let pinned = Viewport::At {
        top: RowId {
            line: LineNo(1),
            sub: 0,
        },
        offset_px: 0.0,
    };
    let pinned = drawn(&mut em, 20, 1, pinned, METRICS);
    // Past the middle of `日`: the cell is its first, the boundary past it.
    let place = Place::of(&pinned, at(3.0, 1.0)).expect("its row");
    assert_eq!((place.cell, place.point), (Some(point(1, 0)), point(1, 2)));
}

#[test]
fn the_word_and_the_line_under_the_pointer() {
    let mut em = screen(4, 3, b"ab cdefg\r\nxy");
    // Line 0 takes rows `ab c` and `defg`; the pointer on `e`, row 1.
    let hit = text_at(&mut em, 5.0, 6.0);
    assert_eq!(hit.row.start, point(0, 4));
    assert_eq!(hit.row.end, point(0, LINE_END));
    let word = hit.word.expect("a word");
    assert_eq!((word.unit.start, word.unit.end), (point(0, 3), point(0, 8)));
    let line = hit.line.expect("the line as it was drawn");
    assert_eq!(
        (line.start, line.end),
        (point(0, 0), point(0, LINE_END))
    );
    // The first row ends where the second starts.
    assert_eq!(text_at(&mut em, 1.0, 1.0).row.end, point(0, 4));
}

#[test]
fn a_line_is_every_piece_of_it() {
    let mut em = screen(4, 3, b"one\r\nabcdefgh\r\nx");
    // `one` is above the view: its first row is `abcd`.
    let line = text_at(&mut em, 1.0, 1.0).line.expect("the line");
    assert_eq!(line.start, point(1, 0));
    assert_eq!(line.end, point(1, LINE_END));
}

fn text_at(em: &mut VtEmulator, x: f64, y: f64) -> TextHit {
    hit(em, 4, 3, Viewport::Bottom, METRICS, at(x, y))
        .text
        .expect("a row under it")
}

#[test]
fn the_link_on_the_cell_under_the_pointer() {
    let mut em = three();
    let link = |em: &mut VtEmulator, x| hit(em, 20, 3, Viewport::Bottom, METRICS, at(x, 11.0)).link;
    // `see ` then the URL from cell 4.
    assert_eq!(
        link(&mut em, 18.0).map(|found| found.link),
        Some(Link {
            kind: LinkKind::Url,
            target: "https://a.b/c".into(),
        })
    );
    assert_eq!(link(&mut em, 15.0), None, "the space before it");
    // A hyperlink the program wrote.
    let mut em = screen(20, 3, b"\x1b]8;;https://x.dev\x1b\\docs\x1b]8;;\x1b\\");
    let found = hit(&mut em, 20, 3, Viewport::Bottom, METRICS, at(1.0, 1.0)).link;
    assert_eq!(
        found.map(|found| found.link.target),
        Some("https://x.dev".into())
    );
}

#[test]
fn the_link_under_the_pointer_runs_across_a_program_s_own_wrap() {
    // A path a program 10 wide wrapped itself, indented by two.
    let mut em = screen(10, 3, b"/aa/bb/ccc\r\n  dd.ts");
    let path = "/aa/bb/cccdd.ts".to_string();
    // Over its tail: cell 3 of the second row.
    let under = hit(&mut em, 10, 3, Viewport::Bottom, METRICS, at(13.0, 6.0)).link;
    assert_eq!(
        under.map(|found| (found.start, found.end, found.link.target)),
        Some((point(0, 0), point(1, 7), path.clone()))
    );
    let opened = link(&mut em, 10, 3, Viewport::Bottom, METRICS, at(13.0, 6.0));
    assert_eq!(opened.map(|link| link.target), Some(path));
}

#[test]
fn a_click_opens_the_link_under_it_or_a_cell_from_it() {
    let mut em = three();
    let opens = |em: &mut VtEmulator, x| {
        link(em, 20, 3, Viewport::Bottom, METRICS, at(x, 11.0)).map(|link| link.target)
    };
    // The URL from cell 4: cell 3 is a cell from it, cell 2 two.
    assert_eq!(opens(&mut em, 18.0), Some("https://a.b/c".into()));
    assert_eq!(opens(&mut em, 13.0), Some("https://a.b/c".into()));
    assert_eq!(opens(&mut em, 9.0), None);
    // The program's hyperlink, a cell past its end.
    let mut em = screen(20, 3, b"\x1b]8;;https://x.dev\x1b\\docs\x1b]8;;\x1b\\");
    let past = link(&mut em, 20, 3, Viewport::Bottom, METRICS, at(17.0, 1.0));
    assert_eq!(past.map(|link| link.target), Some("https://x.dev".into()));
}

/// The oldest block of `em`'s history not written yet written as record
/// `reserve`: what reads it back once it is let go of.
fn written(em: &mut VtEmulator, reserve: Reserve) -> impl Fn(&mut VtEmulator) {
    while let Some(job) = em.take_pack_job() {
        em.install_packed(pack(&job));
    }
    let job = em.take_spill_job(reserve, 0).expect("a packed block");
    let prepared = prepare_spill(&job).expect("the record prepares");
    let parts = prepared.parts();
    let (prefix, geometry) = (parts.prefix().to_vec(), parts.geometry().to_vec());
    let body = parts.body().to_vec();
    assert_eq!(em.finish_spill(prepared.confirm()), Finished::Accepted);
    move |em| {
        let job = em.take_read_job(reserve).expect("the record held");
        let read = load(job, &prefix, &geometry, &body).expect("the record reads");
        assert_eq!(em.finish_read(read), Finished::Installed);
    }
}

/// Lets go in memory of what is written as record `reserve`.
fn release(em: &mut VtEmulator, reserve: Reserve) {
    let tail = em.protected_tail(0).expect("the history in memory");
    let released = em.apply_window(WindowAction::Release { reserve }, 0, tail);
    assert_eq!(released, WindowOutcome::Applied);
}

/// The oldest block of `em`'s history not written yet written as record
/// `reserve` and let go of in memory: what reads it back.
fn let_go(em: &mut VtEmulator, reserve: Reserve) -> impl Fn(&mut VtEmulator) {
    let read_back = written(em, reserve);
    release(em, reserve);
    read_back
}

#[test]
fn a_row_drawn_live_and_gone_to_the_history_tells_the_same_beside_a_long_address() {
    // A word, a link on cells 3 to 6, and one too long to open on cells 8 to
    // 18, over a text that is a link itself.
    let linked = |uri: &str, text: &str| format!("\x1b]8;;{uri}\x1b\\{text}\x1b]8;;\x1b\\");
    let short = linked("https://x.dev", "docs");
    let long = linked(&"https://x.dev/".repeat(LONGEST / 10), "https://a.b");
    let mut em = screen(40, 2, format!("ab {short} {long}").as_bytes());
    let drawn = drawn(&mut em, 40, 2, Viewport::Bottom, METRICS);
    let place = |col: f64| Place::of(&drawn, at(col * 4.0 + 1.0, 1.0)).expect("a row under it");
    // The screen changed since.
    let now = Moment {
        revision: drawn.source.revision + 1,
        ..moment(&drawn)
    };
    let readings = || {
        let mut word = WordRead::of(&drawn, &place(0.0));
        let mut links = [4.0, 9.0].map(place).map(|place| {
            [
                LinkRead::over(&drawn, &place, no_references),
                LinkRead::near(&drawn, &place, no_references),
            ]
        });
        move |em: &mut VtEmulator| {
            let word = word.step(em, now);
            let word = word.map(|word| word.map(|word| (word.unit.start, word.unit.end)));
            let target = |read: &mut LinkRead| {
                let told = read.step(em, now)?;
                Ok::<_, Untold>(told.map(|told| told.found.link.target))
            };
            let links: Vec<_> = links.iter_mut().flatten().map(target).collect();
            (word, links)
        }
    };
    let opens = || Ok::<_, Untold>(Some("https://x.dev".to_string()));
    let whole = (
        Ok(Some((point(0, 0), point(0, 2)))),
        vec![opens(), opens(), Ok(None), Ok(None)],
    );
    assert_eq!(readings()(&mut em), whole, "on the screen");

    // Its block closes behind the lines after it.
    feed(&mut em, "\r\nx".repeat(300).as_bytes());
    assert!(em.view().live() > LineNo(256), "gone to the history");
    assert_eq!(readings()(&mut em), whole, "in the history");

    let reserve = Reserve {
        session: 1,
        generation: 1,
        id: 1,
    };
    let read_back = let_go(&mut em, reserve);
    let mut waiting = readings();
    let (word, links) = waiting(&mut em);
    assert!(
        matches!(word, Err(Untold::Need(need)) if need.reserve == reserve),
        "the word waits for the record: {word:?}"
    );
    for link in links {
        assert!(
            matches!(link, Err(Untold::Need(need)) if need.reserve == reserve),
            "a link waits for the record: {link:?}"
        );
    }
    read_back(&mut em);
    assert_eq!(waiting(&mut em), whole, "once it is read");
}

/// What is under the pointer on the first two lines of `em`, by the text of
/// each: its link's ends and where it leads, the same for a click there.
fn on_first_lines(em: &mut VtEmulator, what: &str) -> Vec<(TextPoint, TextPoint, String)> {
    let cols = em.view().cols() as u16;
    let first = RowId {
        line: LineNo(0),
        sub: 0,
    };
    let top = || Viewport::At {
        top: first,
        offset_px: 0.0,
    };
    // Cell 3 of either: past the second one's indent.
    let on = [at(13.0, 1.0), at(13.0, 6.0)];
    on.map(|at| {
        let found = hit(em, cols, 3, top(), METRICS, at).link;
        let found = found.unwrap_or_else(|| panic!("a link: {what}"));
        let opened = link(em, cols, 3, top(), METRICS, at);
        assert_eq!(opened.as_ref(), Some(&found.link), "a click: {what}");
        (found.start, found.end, found.link.target)
    })
    .into()
}

#[test]
fn a_path_over_two_lines_is_told_by_the_width_it_was_printed_at_wherever_it_is() {
    let text = b"/aa/bb/ccc\r\n  dd/e.ts";
    // The first line fills 10 columns, and the program wrapped the path there;
    // at 20 they are two paths.
    let whole = (point(0, 0), point(1, 9), "/aa/bb/cccdd/e.ts".to_string());
    let upper = (point(0, 0), point(0, 10), "/aa/bb/ccc".to_string());
    let lower = (point(1, 2), point(1, 9), "dd/e.ts".to_string());
    let cases = [
        ([10, 20, 10], vec![whole.clone(), whole]),
        ([20, 10, 20], vec![upper, lower]),
    ];
    let reserve = Reserve {
        session: 1,
        generation: 1,
        id: 1,
    };
    for (widths, expected) in cases {
        // At which of the widths it leaves the screen, if it does, and whether
        // its record is let go of there until the last of them.
        let gone = (0..3).flat_map(|at| [(Some(at), false), (Some(at), true)]);
        for (leaves, on_disk) in [(None, false)].into_iter().chain(gone) {
            let mut em = screen(widths[0], 3, text);
            let mut read_back = None;
            for (step, cols) in widths.into_iter().enumerate() {
                let what =
                    format!("{widths:?}, gone at {leaves:?}, on disk {on_disk}, step {step}");
                em.resize(cols, 3);
                if leaves == Some(step) {
                    feed(&mut em, "\r\nx".repeat(300).as_bytes());
                    assert!(em.view().live() > LineNo(256), "{what}");
                    read_back = on_disk.then(|| let_go(&mut em, reserve));
                }
                if read_back.is_none() {
                    assert_eq!(on_first_lines(&mut em, &what), expected, "{what}");
                }
            }
            if let Some(read_back) = read_back {
                read_back(&mut em);
                let what = format!("{widths:?}, gone at {leaves:?} and read back");
                assert_eq!(on_first_lines(&mut em, &what), expected, "{what}");
            }
        }
    }
}

#[test]
fn a_link_read_a_cell_from_the_pointer_stands_to_the_end_of_the_scheme_below_it_too() {
    // 9 columns, both lines in the history and two rows in the frame. The
    // scheme that ends the address ends on the second of them, or on the row
    // below the frame.
    for (indent, whole) in [(2, true), (3, false)] {
        let bytes = format!("$http://a\r\n{:indent$}http://b", "");
        let mut em = screen(9, 3, bytes.as_bytes());
        feed(&mut em, "\r\nx".repeat(5).as_bytes());
        assert!(em.view().live() > LineNo(1), "both in the history");
        let top = RowId {
            line: LineNo(0),
            sub: 0,
        };
        let offset_px = 0.0;
        let drawn = drawn(&mut em, 9, 2, Viewport::At { top, offset_px }, METRICS);
        let place = Place::of(&drawn, at(1.0, 1.0)).expect("the first row");
        let now = moment(&drawn);
        // The `$` is in the text read around it and in no link: the cell
        // beside it is looked at in the same text.
        let under = LinkRead::over(&drawn, &place, no_references).step(&mut em, now);
        assert_eq!(under, Ok(None));
        let near = LinkRead::near(&drawn, &place, no_references).step(&mut em, now);
        let near = near.expect("read").expect("a link beside it");
        assert_eq!(near.found.link.target, "http://a");
        assert_eq!(near.whole, whole, "indent {indent}");
    }
}

#[test]
fn a_link_read_on_through_two_records_stands_to_the_end_of_what_tells_it() {
    // 8 columns: the link is on the last line of one record, and the first of
    // the next takes two rows, of which the last is written anew once they are
    // drawn. A scheme there ends an address: on that row, or before it. A
    // reference is no part of an address, which the rest of its word tells:
    // its brackets keep the look for an address off the lines beside it.
    let address = "http://a";
    let cases = [
        (address, "  http:/xb", "/b", None, "another scheme end"),
        (address, "  http://b", "/b", Some(address), "the same row"),
        (address, " http://b", "c", Some(address), "an end above"),
        ("a(j-1)bb", "bb ccccccc", "cc", Some("j-1"), "a reference"),
    ];
    let jobs: FindReferences = |text| {
        let jobs = text.match_indices("j-1");
        jobs.map(|(at, job)| at..at + job.len()).collect()
    };
    let reserve = |id| Reserve {
        session: 1,
        generation: 1,
        id,
    };
    let (upper, lower) = (reserve(1), reserve(2));
    let readings: [fn(&Drawn, &Place, FindReferences) -> LinkRead; 2] =
        [LinkRead::over, LinkRead::near];
    for (link, text, anew, opens, why) in cases {
        for reading in readings {
            let lines = format!("{}{link}\r\n{text}", "x\r\n".repeat(255));
            let mut em = screen(8, 4, lines.as_bytes());
            let drawn = drawn(&mut em, 8, 4, Viewport::Bottom, METRICS);
            let place = Place::of(&drawn, at(9.0, 6.0)).expect("the second row");
            assert_eq!(place.cell, Some(point(255, 2)));
            feed(&mut em, format!("\x1b[4;1H{anew}").as_bytes());
            feed(&mut em, "\r\nx".repeat(300).as_bytes());
            let now = Moment {
                revision: drawn.source.revision + 1,
                ..moment(&drawn)
            };
            let read_upper = written(&mut em, upper);
            let read_lower = let_go(&mut em, lower);

            let mut read = reading(&drawn, &place, jobs);
            let needs = |told: Result<_, Untold>, reserve| {
                let need = matches!(told, Err(Untold::Need(need)) if need.reserve == reserve);
                assert!(need, "{why}: {told:?}");
            };
            // The line below is not in memory.
            needs(read.step(&mut em, now), lower);
            read_lower(&mut em);
            release(&mut em, upper);
            // It is read and kept, but the row above, drawn too, is not in
            // memory to be compared.
            needs(read.step(&mut em, now), upper);
            read_upper(&mut em);
            let told = read.step(&mut em, now);
            let told = told.map(|told| told.map(|told| (told.found.link.target, told.whole)));
            let expected = opens.map(|link| Some((link.to_string(), true)));
            assert_eq!(told, expected.ok_or(Untold::Changed), "{why}");
        }
    }
}

#[test]
fn a_part_of_a_path_is_not_told_on_a_wider_screen_while_its_record_is_on_the_disk() {
    // The last line of the record: 256 rows of 10 columns with the path's
    // start on the last of them. The path's end is on the screen, and stays a
    // line of its own as the screen widens with the record on the disk. At 30
    // columns the start is alone on its row, which it does not fill.
    let line = format!("{} /aa/bb/ccc/dd.ts", "w".repeat(2549));
    let bytes = format!("{}{line}\r\ny\r\nz", "x\r\n".repeat(255));
    let mut em = screen(20, 3, bytes.as_bytes());
    em.resize(10, 3);
    assert_eq!(em.view().live(), LineNo(256), "the start in the history");
    let reserve = Reserve {
        session: 1,
        generation: 1,
        id: 1,
    };
    let read_back = let_go(&mut em, reserve);
    em.resize(30, 3);
    read_back(&mut em);
    assert_eq!(em.view().live(), LineNo(256), "the two apart");

    let top = RowId {
        line: LineNo(255),
        sub: 84,
    };
    let offset_px = 0.0;
    let view = |em: &mut VtEmulator| drawn(em, 30, 3, Viewport::At { top, offset_px }, METRICS);
    let shown = view(&mut em);
    let place = Place::of(&shown, at(1.0, 6.0)).expect("the second row");
    assert_eq!(place.cell, Some(point(255, 2550)));
    let target = |told: Result<Option<LinkTold>, Untold>| {
        told.map(|told| told.map(|told| (told.found.link.target, told.whole)))
    };
    let path = |path: &str| Ok(Some((path.to_string(), true)));
    let told = LinkRead::near(&shown, &place, no_references).step(&mut em, moment(&shown));
    assert_eq!(target(told), path("/aa/bb/ccc/dd.ts"));

    feed(&mut em, b"\x1b[1;1H\x1b[2Ke.ts");
    let now = Moment {
        revision: shown.source.revision + 1,
        ..moment(&shown)
    };
    let told = LinkRead::near(&shown, &place, no_references).step(&mut em, now);
    assert_eq!(target(told), Err(Untold::Changed));
    // The same by a reading that waits for the record.
    release(&mut em, reserve);
    let mut read = LinkRead::near(&shown, &place, no_references);
    let told = read.step(&mut em, now);
    let needs = matches!(told, Err(Untold::Need(need)) if need.reserve == reserve);
    assert!(needs, "{told:?}");
    read_back(&mut em);
    assert_eq!(target(read.step(&mut em, now)), Err(Untold::Changed));

    let anew = view(&mut em);
    let told = LinkRead::near(&anew, &place, no_references).step(&mut em, moment(&anew));
    assert_eq!(target(told), path("/aa/bb/ccc"), "drawn anew");
}

#[test]
fn a_view_with_no_row_or_no_measure_has_nothing_under_it() {
    let mut em = three();
    let unmeasured = Metrics {
        cell: CellMetrics {
            width: 0,
            height: 10,
        },
        ..METRICS
    };
    assert_eq!(
        hit(&mut em, 20, 3, Viewport::Bottom, unmeasured, at(1.0, 1.0)).text,
        None
    );
}

#[test]
fn a_drag_past_the_view_scrolls_one_line_and_up_to_fourteen_more() {
    // A view 100 points tall.
    assert_eq!(drag_scroll(0.0, 100.0), 0);
    assert_eq!(drag_scroll(100.0, 100.0), 0);
    assert_eq!(drag_scroll(f64::NAN, 100.0), 0);
    assert_eq!(drag_scroll(100.1, 100.0), 1);
    assert_eq!(drag_scroll(125.0, 100.0), 8);
    assert_eq!(drag_scroll(150.0, 100.0), 15);
    assert_eq!(drag_scroll(900.0, 100.0), 15);
    assert_eq!(drag_scroll(-0.1, 100.0), -1);
    assert_eq!(drag_scroll(-25.0, 100.0), -8);
    // Halves round up, as JavaScript rounds.
    assert_eq!(drag_scroll(112.5, 100.0), 5);
    assert_eq!(drag_scroll(-12.5, 100.0), -4);
    assert_eq!(drag_scroll(-900.0, 100.0), -15);
}

#[test]
fn the_cursor_is_the_scrollbar_s_then_a_link_s_then_option_s_then_the_mouse_s() {
    use CursorKind::*;
    assert_eq!(cursor(true, true, true, true), Default);
    assert_eq!(cursor(false, true, true, true), Pointer);
    assert_eq!(cursor(false, false, true, true), Crosshair);
    assert_eq!(cursor(false, false, false, true), Default);
    assert_eq!(cursor(false, false, false, false), Text);
}

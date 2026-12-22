//! The pointer over a view, on real threads: what the program hears of it,
//! what a drag selects and a copy of the view reads, the link a click
//! opens, the arrows of an Option+click and the scrollbar a view draws.

use super::*;
use crate::domain::display::ScrollerStyle;
use crate::domain::links::{Link, LinkKind};
use crate::domain::pointer::{Action, Button, CursorKind, Hover, Pointer};
use crate::domain::search::Search;
use crate::domain::selection::Select;

const V: ViewId = ViewId(A.0);

/// The pointer at `x`, `y` points of the view: `button` did `action`,
/// `clicks` in a row, `mods` held. A cell is 4 points wide, a row 5 tall.
fn pointer(action: Action, button: Button, clicks: u32, mods: Mods, x: f64, y: f64) -> Pointer {
    Pointer {
        at: CssPoint { x, y },
        button,
        action,
        clicks,
        mods,
    }
}

pub(super) fn left(action: Action, clicks: u32, mods: Mods, x: f64, y: f64) -> Pointer {
    pointer(action, Button::Left, clicks, mods, x, y)
}

/// `pointer` over view V of A, as the page sends it: through A's input.
pub(super) fn point(terminals: &Terminals, pointer: Pointer) -> Took {
    terminals.input(A, Input::Pointer { view: V, pointer })
}

/// What a copy of `view`'s selection answers.
fn copy_view(terminals: &Terminals, view: ViewId) -> Copied {
    let (done, copied) = mpsc::channel();
    terminals.copy_view(A, view, move |answer| {
        let _ = done.send(answer);
    });
    copied.recv_timeout(WAIT).expect("the copy answers")
}

/// The link a click at `x`, `y` of `view` opens.
fn link(terminals: &Terminals, view: ViewId, x: f64, y: f64) -> Option<Link> {
    let (done, link) = mpsc::channel();
    terminals.link(A, view, CssPoint { x, y }, move |answer| {
        let _ = done.send(answer);
    });
    link.recv_timeout(WAIT).expect("the link answers")
}

/// A shown on a view at `grid`.
pub(super) fn shown(grid: Grid) -> (Terminals, Ears) {
    let (terminals, mut ears) = terminals();
    terminals.open(A, grid, ears.pty(A)).expect("A opens");
    lay(&terminals, &[view(A, grid)]);
    let _ = ears.frame(A);
    (terminals, ears)
}

#[test]
fn the_program_hears_the_pointer_by_its_protocol_unless_shift_is_held() {
    let (terminals, mut ears) = shown(GRID);
    // Presses and releases (1000), in SGR (1006).
    terminals.output(A, bytes("x\x1b[?1000h\x1b[?1006h"));
    let _ = ears.frame(A);
    let none = Mods::default();
    // Cell 2 of row 1.
    let took = point(&terminals, left(Action::Down, 1, none, 10.0, 7.5));
    assert_eq!(took, Took::Taken);
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;3;2M"));
    let free = pointer(Action::Move, Button::None, 0, none, 14.0, 7.5);
    point(&terminals, free);
    point(&terminals, left(Action::Up, 1, none, 10.0, 7.5));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;3;2m"), "no move");
    // Moves with a button held too (1002).
    terminals.output(A, bytes("w\x1b[?1002h"));
    let _ = ears.frame(A);
    point(&terminals, free);
    point(&terminals, left(Action::Down, 1, none, 10.0, 7.5));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;3;2M"), "no free move");
    point(&terminals, left(Action::Move, 1, none, 14.0, 7.5));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<32;4;2M"));
    point(&terminals, left(Action::Up, 1, none, 14.0, 7.5));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;4;2m"));
    // Every move (1003).
    terminals.output(A, bytes("y\x1b[?1003h"));
    let _ = ears.frame(A);
    point(&terminals, free);
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<35;4;2M"));
    // Shift held: the view's, not the program's.
    let shift = Mods {
        shift: true,
        ..none
    };
    point(&terminals, left(Action::Down, 1, shift, 10.0, 7.5));
    point(&terminals, left(Action::Up, 1, shift, 10.0, 7.5));
    assert!(
        matches!(ears.expect(A).said, Said::Shown(_)),
        "its selection drawn"
    );
    ears.silent(A);
}

#[test]
fn a_press_past_the_screen_of_a_frozen_size_is_not_heard_nor_the_rest_of_it() {
    let (terminals, mut ears) = shown(GRID);
    // Moves with a button held (1002), in SGR (1006).
    terminals.output(A, bytes("x\x1b[?1002h\x1b[?1006h"));
    let _ = ears.frame(A);
    // The view grows to 30 columns; the screen keeps its 20.
    terminals.freeze(FreezeBy::Window, true);
    lay(&terminals, &[view(A, Grid { cols: 30, ..GRID })]);
    let _ = ears.frame(A);
    let at = |action, x| left(action, 1, Mods::default(), x, 7.0);
    // Column 25, then column 10 of row 1.
    let (past, inside) = (101.0, 41.0);
    point(&terminals, at(Action::Down, past));
    point(&terminals, at(Action::Move, inside));
    point(&terminals, at(Action::Up, inside));
    ears.silent(A);
    // One inside is heard whole.
    point(&terminals, at(Action::Down, inside));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;11;2M"));
    point(&terminals, at(Action::Move, 45.0));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<32;12;2M"));
    // Pressed again past the screen, it is still held where it was heard.
    point(&terminals, at(Action::Down, past));
    point(&terminals, at(Action::Up, inside));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;11;2m"));
    point(&terminals, at(Action::Up, inside));
    ears.silent(A);
    // Every move (1003): one with no button is heard after a press that was
    // not.
    terminals.output(A, bytes("y\x1b[?1003h"));
    let _ = ears.frame(A);
    point(&terminals, at(Action::Down, past));
    let free = pointer(Action::Move, Button::None, 0, Mods::default(), 45.0, 7.0);
    point(&terminals, free);
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<35;12;2M"));
    ears.silent(A);
}

#[test]
fn a_press_heard_is_let_go_at_the_edge_of_the_screen_of_a_frozen_size() {
    let (terminals, mut ears) = shown(GRID);
    // Moves with a button held (1002), in SGR (1006).
    terminals.output(A, bytes("x\x1b[?1002h\x1b[?1006h"));
    let _ = ears.frame(A);
    // The view grows to 30 × 8; the screen keeps its 20 × 5.
    let grown = Grid { cols: 30, rows: 8 };
    terminals.freeze(FreezeBy::Window, true);
    lay(&terminals, &[view(A, grown)]);
    let _ = ears.frame(A);
    let at = |action, x, y| left(action, 1, Mods::default(), x, y);
    point(&terminals, at(Action::Down, 41.0, 7.0));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;11;2M"));
    // Past both edges: the screen's last cell, told once.
    point(&terminals, at(Action::Move, 101.0, 32.0));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<32;20;5M"));
    point(&terminals, at(Action::Move, 105.0, 37.0));
    point(&terminals, at(Action::Up, 105.0, 37.0));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;20;5m"));
    // It is let go: no other release is told, there or inside.
    point(&terminals, at(Action::Up, 105.0, 37.0));
    point(&terminals, at(Action::Up, 41.0, 7.0));
    ears.silent(A);
    // The size reaches the screen while the button is held: its cells from
    // then on.
    point(&terminals, at(Action::Down, 41.0, 7.0));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;11;2M"));
    terminals.freeze(FreezeBy::Window, false);
    assert_eq!(ears.expect(A).said, Said::Sized(grown));
    let _ = ears.frame(A);
    point(&terminals, at(Action::Move, 101.0, 32.0));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<32;26;7M"));
    point(&terminals, at(Action::Up, 105.0, 37.0));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<0;27;8m"));
    ears.silent(A);
}

#[test]
fn a_drag_past_a_screen_of_the_view_s_size_is_told_at_its_own_pixels() {
    let (terminals, mut ears) = shown(GRID);
    // Moves with a button held (1002), in SGR at the pixel (1016).
    terminals.output(A, bytes("x\x1b[?1002h\x1b[?1016h"));
    let _ = ears.frame(A);
    let at = |action, x| left(action, 1, Mods::default(), x, 7.0);
    // The 20 columns end at 80: both moves past them are told.
    for (action, x, report) in [
        (Action::Down, 41.0, "\x1b[<0;41;7M"),
        (Action::Move, 101.0, "\x1b[<32;101;7M"),
        (Action::Move, 105.0, "\x1b[<32;105;7M"),
        (Action::Up, 105.0, "\x1b[<0;105;7m"),
    ] {
        point(&terminals, at(action, x));
        assert_eq!(ears.expect(A).said, wrote(report.as_bytes()));
    }
    ears.silent(A);
}

#[test]
fn a_program_tracking_without_sgr_hears_nothing_and_a_drag_selects() {
    let (terminals, mut ears) = shown(GRID);
    // Presses and releases (1000), with no SGR.
    terminals.output(A, bytes("hello there\x1b[?1000h"));
    let _ = ears.frame(A);
    let none = Mods::default();
    point(&terminals, left(Action::Down, 1, none, 1.0, 2.0));
    point(&terminals, left(Action::Move, 1, none, 19.0, 2.0));
    point(&terminals, left(Action::Up, 1, none, 19.0, 2.0));
    assert_eq!(
        copy_view(&terminals, V),
        Copied::Text { lines: 1, bytes: 5 }
    );
    while let Some(heard) = ears.next(A, QUIET) {
        assert!(matches!(heard.said, Said::Shown(_)), "{:?}", heard.said);
    }
}

#[test]
fn a_drag_selects_and_a_copy_of_the_view_reads_it() {
    let (terminals, mut ears) = shown(GRID);
    terminals.output(A, bytes("hello there\r\nsecond line"));
    let _ = ears.frame(A);
    assert_eq!(
        copy_view(&terminals, V),
        Copied::Nothing,
        "nothing selected"
    );
    let none = Mods::default();
    // From the first boundary to the one after `o`, past its cell's middle.
    point(&terminals, left(Action::Down, 1, none, 1.0, 2.0));
    point(&terminals, left(Action::Move, 1, none, 19.0, 2.0));
    point(&terminals, left(Action::Up, 1, none, 19.0, 2.0));
    assert_eq!(
        copy_view(&terminals, V),
        Copied::Text { lines: 1, bytes: 5 }
    );
    // A double click takes the word.
    point(&terminals, left(Action::Down, 1, none, 30.0, 2.0));
    point(&terminals, left(Action::Down, 2, none, 30.0, 2.0));
    point(&terminals, left(Action::Up, 2, none, 30.0, 2.0));
    copy_view(&terminals, V);
    // All of it.
    assert_eq!(terminals.select(A, V, Select::All), Took::Taken);
    copy_view(&terminals, V);
    assert_eq!(
        ears.pasteboard.texts(),
        ["hello", "there", "hello there\nsecond line"]
    );
    // The person's input clears it.
    terminals.input(A, paste("z", false));
    assert_eq!(copy_view(&terminals, V), Copied::Nothing);
    // And so does a switch to the other screen.
    terminals.select(A, V, Select::All);
    terminals.output(A, bytes("\x1b[?1049hhello"));
    assert_eq!(copy_view(&terminals, V), Copied::Nothing);
}

#[test]
fn a_click_opens_the_link_under_it_or_a_cell_from_it() {
    let (terminals, mut ears) = shown(GRID);
    terminals.output(A, bytes("see https://a.b/c"));
    let _ = ears.frame(A);
    let url = Some(Link {
        kind: LinkKind::Url,
        target: "https://a.b/c".into(),
    });
    // The URL from cell 4.
    assert_eq!(link(&terminals, V, 18.0, 2.0), url);
    assert_eq!(link(&terminals, V, 13.0, 2.0), url, "a cell before it");
    assert_eq!(link(&terminals, V, 9.0, 2.0), None);
    assert_eq!(link(&terminals, ViewId(9), 18.0, 2.0), None, "no such view");
}

#[test]
fn an_option_click_walks_the_cursor_to_its_cell_with_arrows() {
    let (terminals, mut ears) = shown(GRID);
    terminals.output(A, bytes("abc"));
    let _ = ears.frame(A);
    let option = Mods {
        alt: true,
        ..Mods::default()
    };
    // Cell 0 of row 0, the cursor three cells after it.
    point(&terminals, left(Action::Down, 1, option, 1.0, 2.0));
    point(&terminals, left(Action::Up, 1, option, 1.0, 2.0));
    let arrows = loop {
        match ears.expect(A).said {
            Said::Shown(_) => continue,
            said => break said,
        }
    };
    assert_eq!(arrows, wrote(b"\x1b[D\x1b[D\x1b[D"));
}

#[test]
fn the_thumb_beside_the_grid_drags_the_view_and_one_over_it_hides() {
    let (terminals, mut ears) = shown(GRID);
    terminals.output(A, lines(0..30));
    let (frame, _) = ears.frame(A);
    // 15 points at 2×; the thumb no shorter than 20 of the grid's 25
    // points, at the bottom.
    assert_eq!(frame.bar.track_px, 30);
    let thumb = frame.bar.thumb.expect("a thumb");
    assert!(thumb.shown);
    assert!((thumb.height - 0.8).abs() < 1e-6, "{thumb:?}");
    assert!((thumb.top - 0.2).abs() < 1e-6, "{thumb:?}");
    // Grabbed beside the grid and dragged to the top: the first rows held.
    let none = Mods::default();
    point(&terminals, left(Action::Down, 1, none, 85.0, 20.0));
    point(&terminals, left(Action::Move, 1, none, 85.0, -40.0));
    let top = loop {
        let (frame, _) = ears.frame(A);
        if frame.rows[0].id.line == LineNo(0) {
            break frame;
        }
    };
    assert_eq!(text(&top), "line 0\nline 1\nline 2\nline 3\nline 4");
    point(&terminals, left(Action::Up, 1, none, 85.0, -40.0));
    // Over the grid, it takes no track and shows only a while.
    terminals.scroller(ScrollerStyle::Overlay);
    let overlay = loop {
        let (frame, _) = ears.frame(A);
        if frame.bar.track_px == 0 {
            break frame;
        }
    };
    assert_eq!(overlay.bar.thumb.map(|thumb| thumb.shown), Some(false));
}

#[test]
fn a_view_says_when_it_selects_and_what_the_pointer_shows_over_it() {
    let (terminals, mut ears) = shown(GRID);
    terminals.output(A, bytes("see https://a.b/c"));
    let _ = ears.frame(A);
    let none = Mods::default();
    // Over the URL with no button held, then off it.
    point(
        &terminals,
        pointer(Action::Move, Button::None, 0, none, 18.0, 2.0),
    );
    point(
        &terminals,
        pointer(Action::Move, Button::None, 0, none, 2.0, 2.0),
    );
    // A drag selects; the person's input clears it.
    point(&terminals, left(Action::Down, 1, none, 1.0, 2.0));
    point(&terminals, left(Action::Move, 1, none, 9.0, 2.0));
    point(&terminals, left(Action::Up, 1, none, 9.0, 2.0));
    terminals.input(A, paste("z", false));
    let end = Instant::now() + WAIT;
    while ears.pointed.len() < 4 && Instant::now() < end {
        let _ = ears.next(A, QUIET);
    }
    let hovered = |cursor, link| Out::Hovered {
        view: V,
        hover: Hover { cursor, link },
    };
    assert_eq!(
        ears.pointed,
        [
            hovered(CursorKind::Pointer, true),
            hovered(CursorKind::Text, false),
            Out::Selected { view: V, has: true },
            Out::Selected {
                view: V,
                has: false
            },
        ]
    );
}

/// Lines `rows` of the view whole, top row first: a drag from the first
/// boundary of the first to the end of the last.
fn select_rows(terminals: &Terminals, rows: std::ops::RangeInclusive<u16>) {
    let none = Mods::default();
    let y = |row: u16| f64::from(row) * 5.0 + 2.5;
    point(
        terminals,
        left(Action::Down, 1, none, 1.0, y(*rows.start())),
    );
    point(terminals, left(Action::Move, 1, none, 79.0, y(*rows.end())));
    point(terminals, left(Action::Up, 1, none, 79.0, y(*rows.end())));
}

#[test]
fn a_wipe_of_the_history_whose_lines_are_printed_again_keeps_the_selection() {
    let (terminals, mut ears) = shown(GRID);
    // Lines 0 to 7, the cursor on line 8: the view shows lines 4 to 8.
    terminals.output(A, lines(0..8));
    let _ = ears.frame(A);
    select_rows(&terminals, 0..=1);
    let copied = Copied::Text {
        lines: 2,
        bytes: 13,
    };
    assert_eq!(copy_view(&terminals, V), copied);
    // A redraw as kimi's: the screen and the history wiped, it all printed
    // again.
    let mut redraw = bytes("\x1b[2J\x1b[H\x1b[3J");
    redraw.extend(lines(0..8));
    terminals.output(A, redraw);
    assert_eq!(copy_view(&terminals, V), copied);
    assert_eq!(
        ears.pasteboard.texts(),
        ["line 4\nline 5", "line 4\nline 5"]
    );
}

#[test]
fn eviction_moves_a_selection_to_the_first_line_held_and_drops_one_it_took_whole() {
    let (terminals, mut ears) = shown(GRID);
    terminals.set_history_limit(2);
    // Lines 0 to 4, the cursor on line 5: the view shows lines 1 to 5.
    terminals.output(A, lines(0..5));
    let _ = ears.frame(A);
    select_rows(&terminals, 0..=2);
    // Three lines more: the history holds lines 2 and 3, line 1 is gone.
    terminals.output(A, lines(5..8));
    let _ = ears.frame(A);
    assert_eq!(
        copy_view(&terminals, V),
        Copied::Text {
            lines: 2,
            bytes: 13
        }
    );
    // Two more: lines 2 and 3 are gone too.
    terminals.output(A, lines(8..10));
    let _ = ears.frame(A);
    assert_eq!(copy_view(&terminals, V), Copied::Nothing);
    assert_eq!(ears.pasteboard.texts(), ["line 2\nline 3"]);
    let end = Instant::now() + WAIT;
    while ears.pointed.len() < 2 && Instant::now() < end {
        let _ = ears.next(A, QUIET);
    }
    assert_eq!(
        ears.pointed,
        [
            Out::Selected { view: V, has: true },
            Out::Selected {
                view: V,
                has: false
            },
        ]
    );
}

#[test]
fn output_that_moves_the_text_under_a_still_pointer_takes_the_link_from_it() {
    let (terminals, mut ears) = shown(GRID);
    terminals.output(A, bytes("see https://a.b/c"));
    let _ = ears.frame(A);
    // Over the URL with no button held.
    let still = pointer(Action::Move, Button::None, 0, Mods::default(), 18.0, 2.0);
    point(&terminals, still);
    // Lines that push it up past the view's top.
    terminals.output(A, bytes("\r\n\r\n\r\n\r\n\r\nplain"));
    let end = Instant::now() + WAIT;
    while ears.pointed.len() < 2 && Instant::now() < end {
        let _ = ears.next(A, QUIET);
    }
    let hovered = |cursor, link| Out::Hovered {
        view: V,
        hover: Hover { cursor, link },
    };
    assert_eq!(
        ears.pointed,
        [
            hovered(CursorKind::Pointer, true),
            hovered(CursorKind::Text, false),
        ]
    );
}

#[test]
fn every_door_that_names_a_view_the_page_let_go_refuses_it_and_its_terminal_hears_nothing() {
    let (terminals, mut ears) = shown(GRID);
    terminals.output(A, bytes("hello https://a.b/c"));
    let _ = ears.frame(A);
    assert_eq!(terminals.select(A, V, Select::All), Took::Taken);
    let _ = ears.frame(A);
    assert_eq!(
        copy_view(&terminals, V),
        Copied::Text {
            lines: 1,
            bytes: 19
        }
    );
    // The page lets V go: the display forgets it.
    let mut layout = holes(&[]);
    layout.gone = vec![V];
    terminals.layout(layout, &[]);
    assert_eq!(ears.expect(A).said, Said::Forgot);
    let none = Mods::default();
    for input in [
        key(A, PressKey::Enter),
        Input::Text {
            text: "x".into(),
            submit: true,
            by: Writer::Person,
            view: Some(V),
        },
        Input::Compose {
            view: V,
            text: "x".into(),
        },
        Input::Focus { view: V, on: true },
        Input::Pasteboard { view: Some(V) },
        Input::Pointer {
            view: V,
            pointer: left(Action::Down, 1, none, 1.0, 2.0),
        },
    ] {
        assert_eq!(
            terminals.input(A, input.clone()),
            Took::ViewGone,
            "{input:?}"
        );
    }
    assert_eq!(terminals.select(A, V, Select::All), Took::ViewGone);
    assert_eq!(terminals.search(A, V, Search::End), Took::ViewGone);
    // A copy of its selection and its link answer at once.
    let (done, copied) = mpsc::channel();
    terminals.copy_view(A, V, move |answer| {
        let _ = done.send(answer);
    });
    assert_eq!(copied.try_recv(), Ok(Copied::Nothing));
    let (done, linked) = mpsc::channel();
    terminals.link(A, V, CssPoint { x: 60.0, y: 2.0 }, move |answer| {
        let _ = done.send(answer);
    });
    assert_eq!(linked.try_recv(), Ok(None));
    ears.silent(A);
    assert_eq!(ears.pasteboard.texts(), ["hello https://a.b/c"]);
    assert_eq!(
        ears.pointed,
        [Out::Selected { view: V, has: true }],
        "nothing told of it since"
    );
    // Input that names no view still goes, and so does one through a view
    // no layout listed yet.
    assert_eq!(terminals.input(A, paste("z", false)), Took::Taken);
    assert_eq!(ears.expect(A).said, wrote(b"z"));
    assert_eq!(ears.expect(A).said, entered_text());
    let Input::Key { press, .. } = key(A, PressKey::Enter) else {
        unreachable!()
    };
    let fresh = Input::Key {
        view: ViewId(9),
        press,
    };
    assert_eq!(terminals.input(A, fresh), Took::Taken);
    assert_eq!(ears.expect(A).said, wrote(b"\r"));
}

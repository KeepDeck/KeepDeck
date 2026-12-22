//! ED3 and RIS (`eraseInDisplay` 3, `fullReset`): the history is set aside
//! and the line numbers stay unique; the frame's close matches a program's
//! reprint to it, so the lines printed again keep their numbers. And the
//! history as the screen reads it: a scan through the screen and the
//! history, the rows a view shows kept from packing, and a view of another
//! width than the screen's.

use std::ops::ControlFlow;

use keepdeck_vt::{
    pack, Cell, CursorShape, LineNo, MouseTracking, RenderView, RowId, ShowError, TermColor,
    Toward, VtEmulator,
};

use crate::support::{
    cell, cell_text, cursor, emulator, feed, held_lines, held_text, held_texts, screen, screen_text,
};

#[test]
fn ed3_clear_scrollback_advances_evicted_anchor() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\r\n4");
    assert_eq!(em.view().first(), LineNo(0));
    feed(&mut em, b"\x1b[3J");
    assert_eq!(em.view().first(), LineNo(2));
}

#[test]
fn ed3_drains_history_and_advances_first() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\r\n4");
    feed(&mut em, b"\x1b[3J");
    assert_eq!(held_texts(&em), ["3", "4"], "the screen is untouched");
}

#[test]
fn ed3_in_alt_is_noop() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\x1b[?1049hx");
    let first = em.view().first();
    feed(&mut em, b"\x1b[3J");
    assert_eq!(em.view().first(), first);
    assert_eq!(screen_text(&em), ["", " x"]);
    feed(&mut em, b"\x1b[?1049l");
    assert_eq!(em.view().held(), 3, "the main history stays");
}

#[test]
fn ris_drains_history_and_keeps_line_numbers_unique() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\r\n4");
    feed(&mut em, b"\x1bc");
    assert_eq!(em.view().first(), LineNo(2));
    assert_eq!(held_texts(&em), ["", ""]);
    assert_eq!(cursor(&em), (0, 0));
}

#[test]
fn ris_resets_modes_charsets_pen_and_mouse() {
    let mut em = screen(
        6,
        2,
        0,
        b"\x1b[?1h\x1b[?2004h\x1b[?1004h\x1b[?1003h\x1b[?2026h\x1b(0\x1b[1m\x1b[?7l\x1bc",
    );
    let modes = em.modes();
    assert!(!modes.cursor_keys_app && !modes.bracketed_paste && !modes.focus_reporting);
    assert!(!modes.synchronized_output);
    assert_eq!(modes.mouse.tracking, MouseTracking::Off);
    feed(&mut em, b"qqqqqqq");
    assert_eq!(
        screen_text(&em),
        ["qqqqqq", "q"],
        "US ASCII, wrapping again"
    );
    assert!(!cell(&em, 0, 0).flags().bold());
}

#[test]
fn ris_keeps_lnm_cursor_shape_blink_and_palette() {
    let mut em = screen(6, 2, 0, b"\x1b[20h\x1b[6 q\x1b[?25l\x1bc");
    assert_eq!(em.view().cursor().shape, CursorShape::Bar);
    assert!(
        !em.view().cursor().visible,
        "only DECSTR shows the cursor again"
    );
    feed(&mut em, b"ab\n");
    assert_eq!(cursor(&em), (1, 0), "LNM stays");
}

#[test]
fn ris_leaves_alt_screen() {
    let mut em = screen(6, 2, 0, b"main\x1b[?1049halt\x1bc");
    assert!(!em.modes().alt_screen);
    assert_eq!(screen_text(&em), ["", ""]);
    feed(&mut em, b"\x1b[?1049h\x1b[?1049l");
    assert_eq!(
        screen_text(&em),
        ["", ""],
        "the alternate screen was cleared too"
    );
}

#[test]
fn ed3_and_ris_count_as_wipes_and_eviction_does_not() {
    let numbered: String = (0..20).map(|n| format!("{n}\r\n")).collect();
    let mut em = screen(4, 2, 5, numbered.as_bytes());
    em.close_frame();
    assert_eq!(em.wipes(), 0, "twenty lines through five rows of history");
    em.set_history_limit(1);
    assert_eq!(em.wipes(), 0, "a lower limit evicts");
    feed(&mut em, b"\x1b[3J");
    assert_eq!(em.wipes(), 1);
    feed(&mut em, b"\x1b[3J");
    assert_eq!(em.wipes(), 2, "a history empty already too");
    feed(&mut em, b"\x1bc");
    assert_eq!(em.wipes(), 3, "RIS");
}

#[test]
fn the_alternate_screens_ed3_wipes_nothing_and_its_ris_wipes_the_main_history() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\x1b[3J\r\n4\x1b[?1049hx");
    assert_eq!(em.wipes(), 1, "the main history's, the alternate shown");
    feed(&mut em, b"\x1b[3J");
    assert_eq!(em.wipes(), 1);
    feed(&mut em, b"\x1bc");
    assert_eq!(
        em.wipes(),
        2,
        "RIS takes the main history whichever is shown"
    );
}

/// What a program that redraws its whole output writes first: clear, home,
/// and ED3.
const REDRAW: &[u8] = b"\x1b[2J\x1b[H\x1b[3J";

/// `lines` joined by line breaks.
fn joined(lines: &[String]) -> Vec<u8> {
    lines.join("\r\n").into_bytes()
}

/// One redraw of `bytes`, and the frame's close.
fn cycle(em: &mut VtEmulator, bytes: &[u8]) {
    feed(em, REDRAW);
    feed(em, bytes);
    em.close_frame();
}

/// Held row `anchor`'s index and text.
fn anchored(em: &VtEmulator, anchor: RowId) -> (usize, String) {
    let index = em.view().index_of(anchor);
    (index, held_text(em, index))
}

/// The text from `start` to `end` (each a line and a cell of it), `end` not
/// included, lines joined by a line break: a selection's.
fn selected(em: &mut VtEmulator, start: (u64, u32), end: (u64, u32)) -> String {
    let mut out = String::new();
    em.scan(LineNo(start.0), Toward::Newer, |line, text| {
        if line.0 > end.0 {
            return ControlFlow::Break(());
        }
        let from = if line.0 == start.0 {
            text.byte_at(start.1)
        } else {
            0
        };
        let to = if line.0 == end.0 {
            text.byte_at(end.1)
        } else {
            text.text().len()
        };
        out.push_str(&text.text()[from..to]);
        if line.0 < end.0 {
            out.push('\n');
        }
        ControlFlow::Continue(())
    });
    out
}

/// Where `word` is found: each hit's line and cell.
fn hits(em: &mut VtEmulator, word: &str) -> Vec<(u64, u32)> {
    let mut found = Vec::new();
    em.scan(LineNo(0), Toward::Newer, |line, text| {
        for (byte, _) in text.text().match_indices(word) {
            found.push((line.0, text.cell_at(byte)));
        }
        ControlFlow::Continue(())
    });
    found
}

/// The line holding held row `index`.
fn line_of(em: &VtEmulator, index: usize) -> u64 {
    em.view()
        .rows(index..index + 1)
        .next()
        .expect("a held row")
        .id
        .line
        .0
}

/// The held lines wholly above the screen: the history's.
fn history_lines(em: &mut VtEmulator) -> Vec<(u64, String)> {
    let screen = line_of(em, em.view().visible_start());
    held_lines(em)
        .into_iter()
        .filter(|line| line.0 < screen)
        .collect()
}

/// A styled dialog wider and longer than a 20 × 6 screen: a border, items,
/// wide text, empty lines.
fn dialog() -> Vec<String> {
    let mut lines = vec!["\x1b[36m╭────────────────────────╮\x1b[0m".to_string()];
    for i in 0..26 {
        lines.push(match i % 4 {
            0 => format!("\x1b[1mitem {i}\x1b[0m alpha {}", "x".repeat(i)),
            1 => String::new(),
            2 => format!("\x1b[38;2;10;20;30mline {i} beta alpha\x1b[0m"),
            _ => format!("中文 wide {i} gamma"),
        });
    }
    lines.push("\x1b[36m╰────────────────────────╯\x1b[0m".to_string());
    lines
}

#[test]
fn fifty_kimi_cycles_keep_anchor_selection_and_search() {
    let bytes = joined(&dialog());
    let mut em = emulator(20, 6, 1000);
    feed(&mut em, &bytes);
    em.close_frame();
    let anchor = em.view().rows(3..4).next().expect("a history row").id;
    let selection = ((anchor.line.0, 2), (anchor.line.0 + 3, 5));
    let before = (
        anchored(&em, anchor),
        selected(&mut em, selection.0, selection.1),
        hits(&mut em, "alpha"),
    );
    assert!(
        before.0 .0 < em.view().visible_start(),
        "the anchor is in history"
    );
    assert!(before.1.contains('\n') && before.2.len() > 5, "{before:?}");
    for at in 0..50 {
        cycle(&mut em, &bytes);
        let after = (
            anchored(&em, anchor),
            selected(&mut em, selection.0, selection.1),
            hits(&mut em, "alpha"),
        );
        assert_eq!(after, before, "cycle {at}");
    }
}

/// A dialog whose subagent card — a border, a spinner line, a border — is
/// above a 24 × 5 screen, with lines below it in history and on the screen.
fn card_dialog(spinner: char) -> Vec<String> {
    let mut lines: Vec<String> = (0..6).map(|i| format!("before {i} alpha")).collect();
    lines.push("╭─ agent ─────╮".to_string());
    lines.push(format!("│ {spinner} working    │"));
    lines.push("╰─────────────╯".to_string());
    lines.extend((0..12).map(|i| format!("below {i} alpha")));
    lines
}

#[test]
fn a_spinner_card_in_history_keeps_the_lines_below_it() {
    const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
    let mut em = emulator(24, 5, 1000);
    feed(&mut em, &joined(&card_dialog(FRAMES[0])));
    em.close_frame();
    let before = held_lines(&mut em);
    let spinner = before
        .iter()
        .find(|line| line.1.contains(FRAMES[0]))
        .expect("the spinner line")
        .0;
    let anchor = em.view().rows(11..12).next().expect("a history row").id;
    assert!(anchor.line.0 > spinner, "the anchor is below the card");
    let selection = ((anchor.line.0, 3), (anchor.line.0 + 2, 4));
    let marks = |em: &mut VtEmulator| {
        (
            anchored(em, anchor),
            selected(em, selection.0, selection.1),
            hits(em, "alpha"),
        )
    };
    let kept = marks(&mut em);
    assert!(
        kept.0 .0 < em.view().visible_start(),
        "the anchor is in history"
    );
    for frame in FRAMES.iter().cycle().skip(1).take(10) {
        cycle(&mut em, &joined(&card_dialog(*frame)));
        let after = held_lines(&mut em);
        let expected: Vec<(u64, String)> = before
            .iter()
            .map(|(line, text)| match *line == spinner {
                true => (*line, text.replace(FRAMES[0], &frame.to_string())),
                false => (*line, text.clone()),
            })
            .collect();
        assert_eq!(after, expected, "frame {frame}");
        assert_eq!(marks(&mut em), kept, "frame {frame}");
    }
}

/// A dialog of 150 lines for a 20 × 10 screen: borders, wrapped lines and
/// empty lines among them, and a tail of short lines.
fn long_dialog() -> Vec<String> {
    (0..150)
        .map(|i| match i {
            135.. => format!("tail {i}"),
            _ if i % 10 == 0 => "+------------------+".to_string(),
            _ if i % 10 == 3 => format!("wrapped {i} {}", "w".repeat(20)),
            _ if i % 10 == 5 => String::new(),
            _ => format!("line {i} alpha"),
        })
        .collect()
}

#[test]
fn a_dialog_longer_than_the_limit_keeps_its_history() {
    let dialog = long_dialog();
    let mut em = emulator(20, 10, 40);
    feed(&mut em, &joined(&dialog));
    em.close_frame();
    let first = em.view().first();
    let before = held_lines(&mut em);
    let anchor = em.view().rows(5..6).next().expect("a history row").id;
    let at = anchored(&em, anchor);
    assert!(em.view().visible_start() <= 40);
    for _ in 0..3 {
        cycle(&mut em, &joined(&dialog));
        assert_eq!(em.view().first(), first);
        assert_eq!(held_lines(&mut em), before);
        assert_eq!(anchored(&em, anchor), at);
        assert!(
            em.view().visible_start() <= 40,
            "history rows within the limit"
        );
    }
    // A two-line card on the screen collapses into one line: everything
    // above it comes a row down.
    let history = history_lines(&mut em);
    let mut collapsed = dialog.clone();
    collapsed.splice(145..147, ["card, collapsed".to_string()]);
    cycle(&mut em, &joined(&collapsed));
    let (back, kept) = history.split_last().expect("a history");
    assert_eq!(
        history_lines(&mut em),
        kept,
        "the history keeps its numbers"
    );
    assert_eq!(
        screen_text(&em)[0],
        back.1,
        "the newest went back onto the screen"
    );
    assert_eq!(
        em.view().first(),
        first,
        "the line freed at the top is skipped"
    );
}

/// Twelve numbered lines for a 20 × 4 screen, line `at` in the foreground
/// colour SGR `colour` sets.
fn coloured(at: usize, colour: u8) -> Vec<String> {
    (0..12)
        .map(|i| match i == at {
            true => format!("\x1b[{colour}mline {i}\x1b[0m"),
            false => format!("line {i}"),
        })
        .collect()
}

#[test]
fn a_reprint_that_only_recolours_a_line_gives_it_the_new_style() {
    let mut em = emulator(20, 4, 1000);
    feed(&mut em, &joined(&coloured(3, 31)));
    em.close_frame();
    let before = held_lines(&mut em);
    let row = |at: usize| {
        let (line, _) = &before[at];
        RowId {
            line: LineNo(*line),
            sub: 0,
        }
    };
    let (line, above) = (row(3), row(2));
    let colour = |em: &VtEmulator, line: RowId| {
        let index = em.view().index_of(line);
        assert!(index < em.view().visible_start(), "the line is in history");
        em.view().row(index).cells()[0].fg()
    };
    assert_eq!(colour(&em, line), TermColor::Indexed(1));
    cycle(&mut em, &joined(&coloured(3, 34)));
    assert_eq!(held_lines(&mut em), before, "every line keeps its number");
    assert_eq!(
        colour(&em, line),
        TermColor::Indexed(4),
        "the recoloured line takes its new style"
    );
    assert_eq!(
        colour(&em, above),
        TermColor::Default,
        "the others keep theirs"
    );
}

#[test]
fn a_reprint_where_a_line_no_longer_continues_the_one_before_says_so() {
    // A line of 256 rows and one more: the history keeps its first 256 rows
    // as one line, and its last row as the next, continuing it. The reprint
    // ends the long line after 256 rows: the same text, a line of its own.
    let x = "x".repeat(4 * 256);
    let mut em = emulator(4, 3, 1000);
    feed(
        &mut em,
        format!("P\r\n{x}tail\r\nQ\r\nR\r\nS\r\nT").as_bytes(),
    );
    em.close_frame();
    let continues = |em: &mut VtEmulator| {
        let mut lines = Vec::new();
        em.scan(LineNo(0), Toward::Newer, |line, text| {
            lines.push((line.0, text.text().len(), text.continues()));
            ControlFlow::Continue(())
        });
        lines
    };
    let before = continues(&mut em);
    assert_eq!(
        before[..4],
        [
            (0, 1, false),
            (1, 4 * 256, false),
            (2, 4, true),
            (3, 1, false)
        ]
    );
    cycle(
        &mut em,
        format!("P\r\n{x}\r\ntail\r\nQ\r\nR\r\nS\r\nT").as_bytes(),
    );
    let after: Vec<(u64, usize, bool)> = before
        .iter()
        .map(|&(line, len, continues)| (line, len, continues && line != 2))
        .collect();
    assert_eq!(continues(&mut em), after, "the same numbers, line 2 apart");
    let tail = em.view().index_of(RowId {
        line: LineNo(2),
        sub: 0,
    });
    assert_eq!(held_text(&em, tail), "tail");
    assert!(!em.view().row(tail).wrapped(), "its row starts a line");
}

#[test]
fn close_frame_drops_what_did_not_come_back() {
    let lines: Vec<String> = (0..10).map(|i| format!("l{i}")).collect();
    let mut em = emulator(4, 3, 100);
    feed(&mut em, &joined(&lines));
    cycle(&mut em, &joined(&lines[4..]));
    let expected: Vec<(u64, String)> = (4..10).map(|i| (i, format!("l{i}"))).collect();
    assert_eq!(held_lines(&mut em), expected);
}

#[test]
fn a_frame_closed_without_a_reprint_drops_the_history() {
    let lines: Vec<String> = (0..12).map(|i| format!("l{i}")).collect();
    let mut em = emulator(20, 2, 100);
    feed(&mut em, &joined(&lines));
    em.close_frame();
    assert!(!history_lines(&mut em).is_empty());
    feed(&mut em, REDRAW);
    em.close_frame();
    assert!(history_lines(&mut em).is_empty(), "no old line kept");
}

#[test]
fn a_short_reprint_keeps_the_lines_it_printed_and_their_numbers() {
    let lines: Vec<String> = (0..12).map(|i| format!("l{i}")).collect();
    let mut em = emulator(20, 2, 100);
    feed(&mut em, &joined(&lines));
    em.close_frame();
    cycle(&mut em, &joined(&lines[8..]));
    let expected: Vec<(u64, String)> = (8..12).map(|i| (i, format!("l{i}"))).collect();
    assert_eq!(held_lines(&mut em), expected);
}

#[test]
fn a_full_and_a_changed_reprint_keep_every_number() {
    let lines: Vec<String> = (0..12).map(|i| format!("l{i}")).collect();
    let mut em = emulator(20, 2, 100);
    feed(&mut em, &joined(&lines));
    em.close_frame();
    let before = held_lines(&mut em);
    cycle(&mut em, &joined(&lines));
    assert_eq!(held_lines(&mut em), before, "full reprint");
    let mut changed = lines.clone();
    changed[5] = "changed".to_string();
    cycle(&mut em, &joined(&changed));
    let expected: Vec<(u64, String)> = changed
        .iter()
        .enumerate()
        .map(|(number, text)| (number as u64, text.clone()))
        .collect();
    assert_eq!(held_lines(&mut em), expected, "one changed line");
}

#[test]
fn duplicate_lines_keep_their_numbers_around_a_unique_anchor() {
    let lines = vec![
        "dup".to_string(),
        "anchor".to_string(),
        "dup".to_string(),
        "tail".to_string(),
    ];
    let mut em = emulator(20, 2, 100);
    feed(&mut em, &joined(&lines));
    em.close_frame();
    let before = held_lines(&mut em);
    cycle(&mut em, &joined(&lines));
    assert_eq!(held_lines(&mut em), before);
}

#[test]
fn a_cut_history_reprint_skips_older_lines_and_keeps_the_rest() {
    let lines: Vec<String> = (0..10).map(|i| format!("l{i}")).collect();
    let mut em = emulator(20, 2, 4);
    feed(&mut em, &joined(&lines));
    em.close_frame();
    let before = held_lines(&mut em);
    assert_eq!(
        before.iter().map(|(number, _)| *number).collect::<Vec<_>>(),
        (4..10).collect::<Vec<_>>()
    );
    cycle(&mut em, &joined(&lines));
    assert_eq!(held_lines(&mut em), before);
}

#[test]
fn ris_reconciles_like_ed3() {
    let bytes = joined(&dialog());
    let mut em = emulator(20, 6, 1000);
    feed(&mut em, &bytes);
    em.close_frame();
    let before = held_lines(&mut em);
    feed(&mut em, b"\x1bc");
    feed(&mut em, &bytes);
    em.close_frame();
    assert_eq!(held_lines(&mut em), before);
}

#[test]
fn clear_then_new_output_keeps_the_screen_numbers() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\r\n4");
    feed(&mut em, b"\x1b[3J");
    em.close_frame();
    assert_eq!(
        held_lines(&mut em),
        [(2, "3".to_string()), (3, "4".to_string())]
    );
    feed(&mut em, b"\r\n5");
    assert_eq!(
        held_lines(&mut em),
        [
            (2, "3".to_string()),
            (3, "4".to_string()),
            (4, "5".to_string())
        ]
    );
}

#[test]
fn a_scan_toward_older_reads_the_screen_then_the_history() {
    let lines: Vec<String> = (0..8).map(|i| format!("l{i}")).collect();
    let mut em = screen(4, 3, 100, &joined(&lines));
    let older = |em: &mut VtEmulator, from: u64| {
        let mut seen = Vec::new();
        em.scan(LineNo(from), Toward::Older, |line, text| {
            seen.push((line.0, text.text().trim_end().to_string()));
            ControlFlow::Continue(())
        });
        seen
    };
    let every: Vec<(u64, String)> = (0..8).rev().map(|i| (i, format!("l{i}"))).collect();
    // From screen line `l6`, then from past the newest line.
    assert_eq!(older(&mut em, 6), every[1..]);
    assert_eq!(older(&mut em, u64::MAX), every);
}

#[test]
fn show_keeps_the_history_block_it_shows_from_packing() {
    // Three closed blocks of 256 one-row lines, then the open one, above a
    // screen of three rows.
    let lines: Vec<String> = (0..3 * 256 + 20).map(|i| format!("l{i}")).collect();
    let mut em = screen(8, 3, 10_000, &joined(&lines));
    let row = |em: &VtEmulator, index: usize| em.view().rows(index..index + 1).next().unwrap().id;
    // The view shows the first block's last three rows.
    em.show(1, 8, row(&em, 253), 3);
    let mut jobs = Vec::new();
    while let Some(job) = em.take_pack_job() {
        jobs.push(job);
    }
    assert_eq!(jobs.len(), 2, "every closed block but the shown one");
    for job in &jobs {
        em.install_packed(pack(job));
    }
    // The first block leaves; with the view back at the bottom no block is
    // left to pack: the one held back was the first.
    em.set_history_limit(3 * 256 + 20 - 3 - 256);
    assert_eq!(em.view().first(), LineNo(256));
    let bottom = row(&em, em.view().visible_start());
    em.show(1, 8, bottom, 3);
    assert!(em.take_pack_job().is_none());
}

/// Every row a view holds: its id and its cells.
fn view_rows(view: &RenderView<'_>) -> Vec<(RowId, Vec<Cell>)> {
    view.rows(0..view.held())
        .map(|shown| (shown.id, shown.row.cells().to_vec()))
        .collect()
}

/// Cells as text: spacers skipped, an empty cell a space, trailing spaces
/// cut.
fn cells_text(cells: &[Cell]) -> String {
    let text: String = cells
        .iter()
        .filter(|cell| !cell.flags().wide_char_spacer())
        .map(|cell| cell_text(cell).replace('\0', " "))
        .collect();
    text.trim_end().to_string()
}

fn row_id(line: u64, sub: u32) -> RowId {
    RowId {
        line: LineNo(line),
        sub,
    }
}

#[test]
fn a_view_at_another_width_reflows_the_history_and_cuts_the_screen() {
    // A line of 25 cells in the history; on the screen `x`, `y` and a row
    // with a wide character on columns 5 and 6.
    let long = "a".repeat(25);
    let mut em = screen(
        10,
        3,
        100,
        format!("{long}\r\nx\r\ny\r\nabcde中").as_bytes(),
    );
    let own = view_rows(&em.view());
    assert_eq!(own.len(), 6, "the long line's three rows, then the screen");
    let screen_ids: Vec<RowId> = own[3..].iter().map(|(id, _)| *id).collect();

    let view = em.view_at(6);
    assert_eq!((view.width(), view.cols()), (6, 10));
    let narrow = view_rows(&view);
    let ids: Vec<RowId> = narrow.iter().map(|(id, _)| *id).collect();
    let long_rows: Vec<RowId> = (0..5).map(|sub| row_id(0, sub)).collect();
    assert_eq!(ids[..5], long_rows[..], "the long line in five rows");
    assert_eq!(ids[5..], screen_ids[..], "the screen keeps its ids");
    assert!(narrow.iter().all(|(_, cells)| cells.len() == 6));
    let texts: Vec<String> = narrow.iter().map(|(_, cells)| cells_text(cells)).collect();
    assert_eq!(
        texts,
        ["aaaaaa", "aaaaaa", "aaaaaa", "aaaaaa", "a", "x", "y", "abcde"],
        "the wide character the cut splits is blanked"
    );
    for (at, (id, _)) in narrow.iter().enumerate() {
        assert_eq!(view.index_of(*id), at, "{id:?}");
    }
    assert_eq!(view.visible_start(), 5);

    let view = em.view_at(14);
    let wide = view_rows(&view);
    let ids: Vec<RowId> = wide.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids[..2], [row_id(0, 0), row_id(0, 1)], "two rows");
    assert_eq!(ids[2..], screen_ids[..]);
    assert!(wide.iter().all(|(_, cells)| cells.len() == 14));
    let (_, last) = &wide[4];
    assert_eq!(cells_text(last), "abcde中");
    assert!(
        last[10..].iter().all(|cell| *cell == Cell::default()),
        "filled with empty cells"
    );
    for (at, (id, _)) in wide.iter().enumerate() {
        assert_eq!(view.index_of(*id), at, "{id:?}");
    }

    let same = view_rows(&em.view_at(10));
    assert_eq!(same, own, "at the screen's width, the screen's view");
}

#[test]
fn the_alternate_screen_at_another_width_is_its_screen_cut() {
    let mut em = screen(6, 2, 100, b"1\r\n2\r\n3\r\n4\x1b[?1049h\x1b[Habcdef\r\nghi");
    let view = em.view_at(4);
    assert_eq!(view.held(), 2, "the screen's rows only");
    let rows = view_rows(&view);
    assert!(rows.iter().all(|(_, cells)| cells.len() == 4));
    let texts: Vec<String> = rows.iter().map(|(_, cells)| cells_text(cells)).collect();
    assert_eq!(texts, ["abcd", "ghi"]);
}

#[test]
fn a_frame_s_close_forgets_the_windows() {
    // Two closed blocks of 256 one-row lines, then the open one, above a
    // screen of three rows.
    let lines: Vec<String> = (0..2 * 256 + 20).map(|i| format!("l{i}")).collect();
    let mut em = screen(8, 3, 10_000, &joined(&lines));
    // A view at the screen's width shows the first block, one at 3 columns
    // the second.
    em.show(1, 8, row_id(5, 0), 3);
    em.show(2, 3, row_id(300, 0), 3);
    assert!(em.take_pack_job().is_none(), "each block a window shows");
    em.close_frame();
    let jobs: Vec<_> = std::iter::from_fn(|| em.take_pack_job()).collect();
    assert_eq!(jobs.len(), 2, "both, once the frame closed");
}

#[test]
fn a_view_forgotten_keeps_no_window_while_the_screen_is_silent() {
    // Two closed blocks of 256 one-row lines, then the open one, above a
    // screen of three rows.
    let lines: Vec<String> = (0..2 * 256 + 20).map(|i| format!("l{i}")).collect();
    let mut em = screen(8, 3, 10_000, &joined(&lines));
    em.show(1, 8, row_id(5, 0), 3);
    em.show(2, 3, row_id(300, 0), 3);
    assert!(em.take_pack_job().is_none(), "each block a window shows");
    // View 1 forgotten, no frame closed: its block is offered, view 2's
    // still kept.
    em.forget_view(1);
    let job = em.take_pack_job().expect("the block view 1 showed");
    assert!(em.take_pack_job().is_none(), "view 2 still shows its block");
    em.install_packed(pack(&job));
    // A view with no window changes nothing.
    em.forget_view(1);
    em.forget_view(7);
    assert!(em.take_pack_job().is_none());
}

/// The rows of a new frame begin with a held one and then skip a line: they
/// are refused, and the view's window from before stands as it was, whole.
#[test]
fn a_frame_that_skips_a_line_is_refused_and_leaves_the_window_as_it_was() {
    // Three closed blocks of 256 one-row lines, then the open one, above a
    // screen of three rows.
    let lines: Vec<String> = (0..3 * 256 + 20).map(|i| format!("l{i}")).collect();
    let mut em = screen(8, 3, 10_000, &joined(&lines));
    // The end of the first block and the start of the second.
    let shown = (254..258).map(|line| row_id(line, 0));
    assert_eq!(em.show_prepared(1, shown), Ok(()));
    let before = em.window_signal();

    // In the third block, line 602 left out.
    let skipping = [600, 601, 603].map(|line| row_id(line, 0));
    let refused = em.show_prepared(1, skipping);
    assert_eq!(refused, Err(ShowError::Discontinuous));
    assert_eq!(em.window_signal(), before, "the same lines shown");
    let offered = std::iter::from_fn(|| em.take_pack_job()).count();
    assert_eq!(offered, 1, "the third block alone, which nothing shows");

    // The rows before the skipped line are a window of their own.
    assert_eq!(em.show_prepared(1, skipping[..2].iter().copied()), Ok(()));
    assert_ne!(em.window_signal(), before, "told apart");
}

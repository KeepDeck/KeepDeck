use super::{Print, Screen};
use crate::charset::Charset;
use crate::lines::Uneven;
use crate::parser::Params;
use crate::pen::Pen;
use crate::{LineNo, RowId};

fn printed(screen: &mut Screen, text: &str) {
    let pen = Pen::default();
    let print = Print {
        pen: &pen,
        wraparound: true,
        insert: false,
    };
    let mut join = 0;
    screen.begin_print(&pen);
    for c in text.chars() {
        screen.print(c, &print, &mut join);
    }
}

#[test]
fn printed_space_is_content_erased_cell_is_not() {
    let mut screen = Screen::main(6, 2, 0);
    printed(&mut screen, "a  ");
    assert_eq!(screen.row(0).trimmed_len(), 3);
    assert!(screen.row(0).cells()[2].has_content());
    screen.erase_in_line(0, &Pen::default().erased(), false, false);
    screen.x = 1;
    screen.erase_in_line(0, &Pen::default().erased(), false, false);
    assert_eq!(screen.row(0).trimmed_len(), 1);
    assert!(!screen.row(0).cells()[1].has_content());
}

#[test]
fn a_line_that_leaves_the_screen_whole_goes_to_the_store() {
    let mut screen = Screen::main(4, 2, 10);
    printed(&mut screen, "abcdefgh");
    let blank = Pen::default().erased();
    screen.scroll(&blank, false);
    assert_eq!(
        (screen.history(), screen.held_at(4)),
        (1, 3),
        "the open line"
    );
    screen.scroll(&blank, false);
    assert_eq!((screen.history(), screen.held_at(4)), (0, 4));
    assert_eq!(screen.first_line(), LineNo(0));
    assert_eq!(screen.screen_line(), LineNo(1));
    assert_eq!(
        screen.index_of_at(
            RowId {
                line: LineNo(0),
                sub: 1
            },
            4
        ),
        1
    );
}

/// A screen that took line 0 off the history: it counted one row there and
/// is laid out in two.
fn taken() -> Screen {
    let mut screen = Screen::main(8, 2, 10);
    printed(&mut screen, "abcdefgh");
    let blank = Pen::default().erased();
    screen.line_feed(&blank, false);
    screen.line_feed(&blank, false);
    screen.resize(4, 2);
    assert_eq!((screen.held_at(4), screen.screen_line()), (4, LineNo(1)));
    screen.resize(4, 4);
    assert_eq!((screen.held_at(4), screen.screen_line()), (4, LineNo(0)));
    screen
}

#[test]
fn a_wipe_and_a_new_width_forget_what_the_lines_taken_counted() {
    let weight = taken().taken.leave(0).expect("line 0 is on the screen");
    assert_eq!(weight.rows, 1);

    let mut wiped = taken();
    wiped.clear_history();
    assert_eq!(wiped.taken.leave(0), None);

    let mut wider = taken();
    wider.resize(5, 4);
    assert_eq!(wider.taken.leave(0), None);
}

#[test]
fn a_wipe_and_a_resize_forget_the_lines_that_left_in_other_rows_than_they_count() {
    let left = || {
        let mut screen = taken();
        let blank = Pen::default().erased();
        screen.scroll(&blank, false);
        assert!(
            screen.departed.uneven().is_empty(),
            "its second row is here"
        );
        screen.scroll(&blank, false);
        let line = Uneven {
            line: 0,
            rows: 2,
            counted: 1,
        };
        assert_eq!(screen.departed.uneven(), [line]);
        screen.scroll(&blank, false);
        assert_eq!(screen.departed.uneven(), [line], "one not taken is even");
        screen
    };
    let mut wiped = left();
    wiped.clear_history();
    assert!(wiped.departed.uneven().is_empty());

    for (cols, rows) in [(4, 3), (4, 5), (5, 4)] {
        let mut resized = left();
        resized.resize(cols, rows);
        assert!(resized.departed.uneven().is_empty(), "{cols}×{rows}");
    }
}

#[test]
fn take_changes_names_logical_lines() {
    let mut screen = Screen::main(4, 2, 10);
    let mut lines = Vec::new();
    screen.take_changes(&mut lines);
    assert_eq!(lines, [LineNo(0), LineNo(1)], "a new screen's rows are new");
    lines.clear();
    printed(&mut screen, "abcdefghijkl");
    screen.take_changes(&mut lines);
    assert_eq!(lines, [LineNo(0)], "one line of three rows");
}

#[test]
fn nothing_is_recorded_until_the_first_take() {
    // A terminal nobody takes changes from: 20 000 lines go past a limit of
    // 100 rows, and the record of stored lines does not grow with them.
    let mut screen = Screen::main(4, 2, 100);
    let blank = Pen::default().erased();
    for _ in 0..20_000 {
        screen.x = 0;
        printed(&mut screen, "ab");
        screen.scroll(&blank, false);
    }
    assert_eq!(screen.stored_changes, None);
    let mut lines = Vec::new();
    assert!(
        screen.take_changes(&mut lines),
        "the first take is every line"
    );
    screen.x = 0;
    printed(&mut screen, "ab");
    screen.scroll(&blank, false);
    assert_eq!(
        screen.stored_changes,
        Some(vec![LineNo(20_000)]),
        "recorded once taken"
    );
}

#[test]
fn has_scrollback_is_main_with_a_limit() {
    assert!(Screen::main(4, 2, 1).has_scrollback());
    assert!(!Screen::main(4, 2, 0).has_scrollback());
    assert!(!Screen::alt(4, 2).has_scrollback());
}

/// A sequence of choices, the same on every run.
struct Choices(u64);

impl Choices {
    /// A number below `n`.
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// A screen in a chosen state, and the join state its printing left.
fn chosen_screen(choices: &mut Choices, pen: &Pen) -> (Screen, usize) {
    let (cols, rows) = (2 + choices.below(9), 1 + choices.below(4));
    let mut screen = Screen::main(cols, rows, choices.below(3));
    let print = Print {
        pen,
        wraparound: choices.below(4) > 0,
        insert: false,
    };
    let mut join = 0;
    screen.begin_print(pen);
    for _ in 0..choices.below(20) {
        let piece = choices.pick(&["a", "漢", "\u{600}", "e\u{301}", " ", "\u{200b}", "👍🏽", "~"]);
        for c in piece.chars() {
            screen.print(c, &print, &mut join);
        }
    }
    // The cursor moved elsewhere, as a CUP leaves it: onto a wide pair's
    // spacer, into the pending-wrap column, anywhere.
    if choices.below(2) == 0 {
        screen.x = choices.below(cols + 1);
        screen.y = choices.below(rows);
        join = 0;
    }
    (screen, join)
}

#[test]
fn print_ascii_equals_print_by_char() {
    let mut choices = Choices(7);
    let mut coloured = Pen::default();
    let mut params = Params::new();
    params.add_param(41);
    coloured.sgr(&params);
    let charsets = [
        Charset::Us,
        Charset::Us,
        Charset::DecSpecial,
        Charset::Swiss,
    ];
    for case in 0..4_000 {
        let pen = if choices.below(2) == 0 {
            Pen::default()
        } else {
            coloured.clone()
        };
        let state = choices.0;
        let (mut by_run, mut run_join) = chosen_screen(&mut choices, &pen);
        choices.0 = state;
        let (mut by_char, mut char_join) = chosen_screen(&mut choices, &pen);
        let print = Print {
            pen: &pen,
            wraparound: choices.below(4) > 0,
            insert: choices.below(3) == 0,
        };
        let charset = choices.pick(&charsets);
        let run: Vec<u8> = (0..choices.below(25))
            .map(|_| choices.pick(b" a1`f}~#[Zz"))
            .collect();

        by_run.begin_print(&pen);
        by_run.print_ascii(&run, charset, &print, &mut run_join);
        by_char.begin_print(&pen);
        for &byte in &run {
            by_char.print(charset.map(char::from(byte)), &print, &mut char_join);
        }

        let what = format!(
            "case {case}: {:?} under {charset:?}",
            String::from_utf8_lossy(&run)
        );
        assert_eq!(by_run.ring.lines, by_char.ring.lines, "{what}");
        assert_eq!((by_run.x, by_run.y), (by_char.x, by_char.y), "{what}");
        assert_eq!(run_join, char_join, "{what}");
        assert_eq!(by_run.first_line(), by_char.first_line(), "{what}");
    }
}

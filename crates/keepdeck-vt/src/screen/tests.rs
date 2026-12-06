use super::{Print, Screen};
use crate::pen::Pen;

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
fn a_scroll_at_the_end_of_a_full_ring_reuses_the_evicted_row() {
    let mut screen = Screen::main(4, 2, 1);
    printed(&mut screen, "abcdefghijkl");
    assert_eq!(screen.held(), 3);
    assert_eq!(screen.evicted(), 0);
    let blank = Pen::default().erased();
    screen.scroll(&blank, false);
    assert_eq!((screen.held(), screen.evicted()), (3, 1));
}

#[test]
fn take_changes_starts_at_the_mark() {
    let mut screen = Screen::main(4, 2, 10);
    let mut lines = Vec::new();
    screen.take_changes(crate::LineNo(0), &mut lines);
    assert_eq!(lines.len(), 2, "a new screen's rows are new");
    lines.clear();
    printed(&mut screen, "abcdefghijkl");
    screen.take_changes(crate::LineNo(0), &mut lines);
    assert_eq!(
        lines.iter().map(|line| line.0).collect::<Vec<_>>(),
        [0, 1, 2]
    );
}

#[test]
fn has_scrollback_is_main_with_a_limit() {
    assert!(Screen::main(4, 2, 1).has_scrollback());
    assert!(!Screen::main(4, 2, 0).has_scrollback());
    assert!(!Screen::alt(4, 2).has_scrollback());
}

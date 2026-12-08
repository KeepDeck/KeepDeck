use super::Buffers;
use crate::{Cell, LineNo};

#[test]
fn resize_reaches_the_buffer_not_shown() {
    let mut buffers = Buffers::new(4, 2, 10);
    buffers.enter_alt(&Cell::default());
    buffers.resize(6, 3);
    buffers.leave_alt();
    let main = buffers.active();
    assert_eq!((main.cols(), main.rows()), (6, 3));
    assert_eq!(main.row(2).cells().len(), 6);
}

#[test]
fn switching_copies_the_cursor_both_ways() {
    let mut buffers = Buffers::new(4, 3, 10);
    buffers.active_mut().x = 2;
    buffers.active_mut().y = 1;
    buffers.enter_alt(&Cell::default());
    assert_eq!((buffers.active().x, buffers.active().y), (2, 1));
    buffers.active_mut().x = 3;
    buffers.leave_alt();
    assert_eq!((buffers.active().x, buffers.active().y), (3, 1));
}

#[test]
fn alt_first_line_follows_the_main_history() {
    let mut buffers = Buffers::new(4, 2, 10);
    let fill = Cell::default();
    buffers.active_mut().y = 1;
    buffers.active_mut().scroll(&fill, false);
    buffers.enter_alt(&fill);
    assert_eq!(buffers.active().first_line(), LineNo(1));
}

#[test]
fn reset_sets_the_history_aside_and_shows_main() {
    let mut buffers = Buffers::new(4, 2, 10);
    let fill = Cell::default();
    buffers.active_mut().scroll(&fill, false);
    buffers.enter_alt(&fill);
    buffers.reset();
    assert!(!buffers.alt_active());
    assert_eq!(
        (
            buffers.active().first_line(),
            buffers.active().held_at(buffers.active().cols())
        ),
        (LineNo(1), 2)
    );
}

//! The accounts of running totals as the machine keeps them: at a batch's
//! last try.

use super::*;

/// Where no amounts are known the first batch of a session works its amounts out: that
/// alone is nothing a person could miss.
#[test]
fn a_batch_that_only_works_amounts_out_is_not_set_aside_when_it_cannot_be_written() {
    let (mut run, mut disk) = bound("s");
    run.send(batch("s", AT, vec![total(AT, MADE, 100.0)]));
    run.settle(&mut disk);
    disk.empty_amounts();
    let mut run = restarted(&mut disk);
    run.send(batch("s", AT + MINUTE, vec![total(AT, MADE, 100.0)]));
    run.send(batch("s", AT + MINUTE, vec![call("a", AT + MINUTE, 7.0)]));
    let books_nothing = writes(|write| matches!(write, Write::Book(booking) if booking.changes.entries.is_empty()));
    assert_eq!(run.settle_but(&mut disk, None, &books_nothing), 3);
    assert_eq!(run.rest_over(), 1);
    assert_eq!(run.settle_but(&mut disk, None, &books_nothing), 1);
    assert_eq!((disk.aside.len(), run.state.status().waiting, disk.output("s")), (0, 0, 107.0));
}

//! The accounts of running totals as the machine keeps them: through a
//! recount, without a good copy, and at a batch's last try.

use super::*;
use crate::domain::booking::{Kept, KnownTotal};
use crate::domain::model::TokenCounts;

fn output_of(output: f64) -> TokenCounts {
    TokenCounts { output: Some(output), ..TokenCounts::default() }
}

/// 100 booked from a total, a call of 80 after it that no total ever held,
/// its process killed. An older build then took a total of 110 and booked 10,
/// and left the account as it was.
fn an_older_build_took_a_total() -> Disk {
    let (mut run, mut disk) = bound("s");
    run.send(batch("s", AT, vec![total(AT, MADE, 100.0)]));
    run.send(batch("s", AT + MINUTE, vec![call("lost", AT + MINUTE, 80.0)]));
    run.settle(&mut disk);
    let (_, account) = disk.accounts.values_mut().next().unwrap();
    let last = account.last.as_mut().unwrap();
    *last = KnownTotal { at: AT + 2.0 * MINUTE, tokens: Kept::Whole(output_of(110.0)) };
    let bucket = disk.buckets.values_mut().next().unwrap();
    bucket.tokens.output = Some(190.0);
    bucket.count += 1;
    disk.version += 1;
    disk
}

#[test]
fn while_a_recount_is_owed_a_total_waits_and_calls_go_on() {
    let mut disk = an_older_build_took_a_total();
    let mut run = Run::started();
    run.send(Event::Bound { session: session("t"), at: MADE });
    // The totals held it: 110 of them are not explained by any call, and not
    // the 100 that the store says.
    run.send(batch("s", AT + 3.0 * MINUTE, vec![call("late", AT - MINUTE, 110.0)]));
    run.send(batch("s", AT + 3.0 * MINUTE, vec![total(AT + 3.0 * MINUTE, MADE, 120.0)]));
    run.send(batch("s", AT + 4.0 * MINUTE, vec![call("behind it", AT + 4.0 * MINUTE, 7.0)]));
    run.send(batch("t", AT + 4.0 * MINUTE, vec![call("t", AT + 4.0 * MINUTE, 5.0)]));
    let recount = |write: &Write| matches!(write, Write::Recount);
    assert_eq!(run.settle_but(&mut disk, None, writes(recount)), 3);
    assert_eq!((disk.output("s"), disk.output("t")), (190.0, 5.0));
    assert_eq!((run.state.status().waiting, run.state.status().delayed), (2, 2), "the total, and what came behind it");
    run.matches(&disk);
    run.rest_over();
    run.settle(&mut disk);
    run.matches(&disk);
    assert_eq!((disk.output("s"), run.state.status().waiting), (207.0, 0), "10 of the total, and the call");
    assert_eq!(disk.count_sum, Some(disk.contents().counted()));
}

/// Then nobody can say later that another build booked: whatever the sum
/// was, only its absence tells the next start to work the amounts out anew.
#[test]
fn without_a_good_copy_every_batch_takes_the_sum_away_and_nothing_else_does() {
    let (_, mut disk) = bound("s");
    let mut run = limited(&mut disk);
    let sum = |disk: &mut Disk| disk.count_sum.replace(99);
    run.send(Event::Bound { session: session("t"), at: AT });
    run.send(Event::PricesLooked { entries: Some(Vec::new()), etag: Some("new".into()), at: AT });
    run.settle(&mut disk);
    assert_eq!((disk.seen.len(), disk.looked.etag.as_deref()), (2, Some("new")), "both were written");
    assert_eq!(sum(&mut disk), Some(0));
    run.send(batch("s", AT, vec![total(AT, MADE, 100.0)]));
    run.settle(&mut disk);
    assert_eq!((sum(&mut disk), disk.output("s")), (None, 100.0));
    run.send(batch("s", AT + MINUTE, vec![call("late", AT - MINUTE, 60.0)]));
    run.settle(&mut disk);
    assert_eq!((sum(&mut disk), disk.output("s")), (None, 100.0), "it books nothing, and changes the account");
}

#[test]
fn without_a_good_copy_no_recount_is_owed_and_no_total_waits_for_one() {
    let mut disk = an_older_build_took_a_total();
    let mut run = limited(&mut disk);
    let (before, pruned) = (disk.revision, disk.pruned.len());
    run.send(batch("s", AT + 3.0 * MINUTE, vec![total(AT + 3.0 * MINUTE, MADE, 120.0)]));
    let recount = |write: &Write| matches!(write, Write::Recount);
    assert_eq!(run.settle_but(&mut disk, None, writes(recount)), 0);
    assert_eq!((disk.output("s"), run.state.status().waiting), (200.0, 0));
    assert_eq!((disk.revision, disk.pruned.len()), (before + 2, pruned + 1), "the total, and the first pruning of a run");
}

/// After a recount the first batch of a session works its amounts out: that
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

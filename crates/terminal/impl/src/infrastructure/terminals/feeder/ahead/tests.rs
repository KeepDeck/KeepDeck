//! The replies put ahead of an inbox, and the nudges that wake its reader,
//! with the inbox read here as the feeder reads it.

use std::sync::mpsc::{self, Receiver};

use super::Ahead;
use crate::domain::clipboard::Turns;
use crate::domain::packing::Kind;
use crate::infrastructure::terminals::feeder::Inbound;

/// The kinds of the wakes in `replies`, in order; a message of another kind
/// fails the test.
fn wakes(replies: &[Inbound]) -> Vec<Kind> {
    replies
        .iter()
        .map(|reply| match reply {
            Inbound::Wake(kind) => *kind,
            _ => panic!("only wakes were put ahead"),
        })
        .collect()
}

/// How many nudges wait in `inbound`, every message read.
fn nudges(inbound: &Receiver<Inbound>) -> usize {
    inbound
        .try_iter()
        .filter(|message| matches!(message, Inbound::Ahead))
        .count()
}

#[test]
fn replies_wait_ahead_behind_one_nudge_in_their_order() {
    let (inbox, inbound) = mpsc::channel();
    let ahead = Ahead::new(inbox);
    for kind in [Kind::Packing, Kind::Write, Kind::Read] {
        assert!(ahead.send(Inbound::Wake(kind)));
    }
    let nudge = inbound.try_recv().expect("a nudge");
    assert!(matches!(nudge, Inbound::Ahead));
    assert!(inbound.try_recv().is_err(), "one nudge for all three");
    let mut taken = Vec::new();
    ahead.take(&mut taken, true);
    assert_eq!(wakes(&taken), [Kind::Packing, Kind::Write, Kind::Read]);
}

#[test]
fn other_messages_keep_their_place_in_the_inbox() {
    let (inbox, inbound) = mpsc::channel();
    let ahead = Ahead::new(inbox);
    assert!(ahead.send(Inbound::RoomFreed));
    assert!(ahead.send(Inbound::Wake(Kind::Write)));
    assert!(matches!(inbound.try_recv(), Ok(Inbound::RoomFreed)));
    assert!(matches!(inbound.try_recv(), Ok(Inbound::Ahead)));
    let mut taken = Vec::new();
    ahead.take(&mut taken, true);
    assert_eq!(wakes(&taken), [Kind::Write]);
}

#[test]
fn a_reply_after_the_nudge_is_taken_nudges_again() {
    let (inbox, inbound) = mpsc::channel();
    let ahead = Ahead::new(inbox);
    assert!(ahead.send(Inbound::Wake(Kind::Packing)));
    assert!(matches!(inbound.try_recv(), Ok(Inbound::Ahead)));
    let mut taken = Vec::new();
    ahead.take(&mut taken, true);
    taken.clear();
    // While those are handled, another comes: the inbox may be empty, so it
    // wakes the reader itself.
    assert!(ahead.send(Inbound::Wake(Kind::Write)));
    assert!(matches!(inbound.try_recv(), Ok(Inbound::Ahead)), "not lost");
    ahead.take(&mut taken, true);
    assert_eq!(wakes(&taken), [Kind::Write]);
}

#[test]
fn under_steady_output_one_nudge_waits_at_most_and_no_reply_is_lost() {
    let (inbox, inbound) = mpsc::channel();
    let ahead = Ahead::new(inbox.clone());
    // A backlog of output, and a reply after each piece of it is read: each
    // reply is taken before the next piece, and the one nudge sent waits in
    // the inbox until it is read.
    for _ in 0..100 {
        let output = Inbound::Output(Turns::default().issue(), Vec::new());
        inbox.send(output).expect("the inbox is open");
    }
    let (mut sent, mut taken_all, mut read, mut taken) = (0, 0, 0, Vec::new());
    while let Ok(message) = inbound.try_recv() {
        let nudge = matches!(message, Inbound::Ahead);
        read += usize::from(nudge);
        ahead.take(&mut taken, nudge);
        taken_all += taken.len();
        taken.clear();
        if sent < 1_000 {
            assert!(ahead.send(Inbound::Wake(Kind::Packing)));
            sent += 1;
        }
    }
    ahead.take(&mut taken, false);
    taken_all += taken.len();
    assert_eq!(taken_all, sent, "every reply taken");
    assert_eq!(sent, 1_000);
    // One nudge behind the whole backlog of 100, then one for each reply
    // sent as a nudge was read.
    assert_eq!(read, sent - 99, "no nudge piled up behind the output");
    assert_eq!(nudges(&inbound), 0, "every nudge read");
}

#[test]
fn a_closed_reader_takes_no_reply_and_drops_those_waiting() {
    let (inbox, inbound) = mpsc::channel();
    let ahead = Ahead::new(inbox);
    assert!(ahead.send(Inbound::Wake(Kind::Packing)));
    ahead.close();
    assert!(!ahead.send(Inbound::Wake(Kind::Write)), "too late");
    let mut taken = Vec::new();
    ahead.take(&mut taken, true);
    assert!(taken.is_empty(), "the reply waiting was dropped");
    assert_eq!(nudges(&inbound), 1, "the one nudge sent before");
}

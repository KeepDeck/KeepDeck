//! A feeder handed its messages one by one on the test's thread, with a real
//! emulator and the real packer: what it owes the history, and the bytes it
//! tells the machine it read.

use std::ops::ControlFlow;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use keepdeck_vt::{LineNo, RowId, Toward};

use super::{Feeder, Inbound};
use crate::domain::terminal::{self, Grid, PtyWriter, HOLD_BYTES};
use crate::infrastructure::packer::Packer;
use crate::infrastructure::terminals::tests::{lines, theme, Pasteboard, A, GRID, OPEN, WAIT};
use crate::infrastructure::terminals::{Common, Credit, Out};

/// A PTY that takes everything and keeps nothing: these tests ask no
/// answer.
struct NoPty;

impl PtyWriter for NoPty {
    fn write(&self, _: Vec<u8>) {}

    fn resize(&self, _: Grid) {}
}

/// A's feeder with its screen built, its inbox, and what it hands out.
fn feeder() -> (Feeder, Receiver<Inbound>, Receiver<Out>) {
    let (inbox, inbound) = mpsc::channel();
    let (tell, heard) = mpsc::channel();
    let mut feeder = Feeder::new(
        A,
        GRID,
        Box::new(NoPty),
        inbox,
        Arc::new(Credit::default()),
        Common {
            theme: theme(),
            packer: Arc::new(Packer::start().expect("the packer's thread")),
            out: Arc::new(move |_, out| {
                let _ = tell.send(out);
            }),
            clipboard: Arc::new(Pasteboard::default()),
            closing: Arc::new(AtomicBool::new(false)),
        },
    );
    feeder.build(terminal::setup(GRID, 10_000, &theme()));
    (feeder, inbound, heard)
}

/// The next reply of the packer, handed to the feeder.
fn reply(feeder: &mut Feeder, inbound: &Receiver<Inbound>) {
    let packed = inbound.recv_timeout(WAIT).expect("a packer's reply");
    assert!(matches!(packed, Inbound::Packed(_)), "a packer's reply");
    feeder.handle(packed);
}

#[test]
fn every_closed_block_goes_to_the_packer_and_every_reply_to_the_history() {
    let (mut feeder, inbound, _) = feeder();
    // 596 lines leave the screen: two closed blocks of 256, both sent.
    feeder.handle(Inbound::Output(lines(0..600)));
    // The view moves onto the oldest block while both are out.
    let screen = feeder.screen.as_mut().expect("the screen");
    let oldest = RowId {
        line: screen.view().first(),
        sub: 0,
    };
    screen.show(oldest, usize::from(GRID.rows));
    reply(&mut feeder, &inbound);
    reply(&mut feeder, &inbound);
    // Back at the bottom with the next piece: the history offers again the
    // block whose reply came while it was shown — only a reply it took.
    feeder.handle(Inbound::Output(lines(600..601)));
    reply(&mut feeder, &inbound);
    let screen = feeder.screen.as_mut().expect("the screen");
    assert!(
        screen.take_pack_job().is_none(),
        "every closed block packed"
    );
    let mut texts = Vec::new();
    screen.scan(LineNo(0), Toward::Newer, |_, text| {
        texts.push(text.text().to_string());
        ControlFlow::Continue(())
    });
    let fed: Vec<String> = (0..601).map(|n| format!("line {n}")).collect();
    assert_eq!(texts[..fed.len()], fed[..], "every line as it was fed");
}

#[test]
fn an_update_ends_once_the_bytes_read_inside_it_reach_the_limit() {
    let (mut feeder, _inbound, heard) = feeder();
    feeder.handle(Inbound::Output(OPEN.as_bytes().to_vec()));
    assert!(
        matches!(heard.try_iter().collect::<Vec<_>>()[..], [Out::Frame(_)]),
        "what stood before the opening"
    );
    // No timer runs here: only the count can end the update.
    feeder.handle(Inbound::Output(vec![0; HOLD_BYTES - 1]));
    assert_eq!(heard.try_iter().count(), 0, "one byte short: still held");
    feeder.handle(Inbound::Output(vec![0]));
    assert!(
        matches!(heard.try_iter().collect::<Vec<_>>()[..], [Out::Frame(_)]),
        "the limit ends it"
    );
}

#[test]
fn a_feeders_end_closes_its_output_in_flight() {
    let (feeder, _inbound, _heard) = feeder();
    let credit = Arc::clone(&feeder.credit);
    drop(feeder);
    assert!(
        !credit.take(1),
        "no output waits on a feeder gone, or is let in"
    );
}

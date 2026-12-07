//! The ordered write on its real thread, into a sink that holds its first
//! buffer at a gate: what reaches the PTY, in what order, and that nobody
//! waits for it.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use super::OrderedWrite;
use crate::domain::terminal::{Grid, PtyWriter};

/// How long something expected may take, and how long the gate holds at
/// most.
const WAIT: Duration = Duration::from_secs(2);
const GRID: Grid = Grid { cols: 30, rows: 6 };

/// What the PTY took.
#[derive(Debug, PartialEq)]
enum Took {
    Bytes(Vec<u8>),
    Size(Grid),
}

/// An ordered write whose sink holds its first buffer until the gate opens
/// (or [`WAIT`] passes); the gate, and what the PTY took, in order.
fn gated() -> (OrderedWrite, Sender<()>, Receiver<Took>) {
    let (open, gate) = mpsc::channel();
    let (tell, took) = mpsc::channel();
    let sized = tell.clone();
    let mut gate = Some(gate);
    let writer = OrderedWrite::new(
        move |bytes| {
            if let Some(gate) = gate.take() {
                let _ = gate.recv_timeout(WAIT);
            }
            let _ = tell.send(Took::Bytes(bytes.to_vec()));
        },
        move |grid| {
            let _ = sized.send(Took::Size(grid));
        },
    )
    .expect("the writer's thread");
    (writer, open, took)
}

fn bytes(text: &str) -> Took {
    Took::Bytes(text.as_bytes().to_vec())
}

#[test]
fn writes_never_wait_and_come_out_whole_in_order_and_a_size_goes_at_once() {
    let (writer, open, took) = gated();
    let start = Instant::now();
    for text in ["one", "two", "three"] {
        writer.write(text.as_bytes().to_vec());
    }
    assert!(
        start.elapsed() < WAIT / 2,
        "no write waits for the PTY: {:?}",
        start.elapsed()
    );
    writer.resize(GRID);
    assert_eq!(
        took.recv_timeout(WAIT),
        Ok(Took::Size(GRID)),
        "the size, not behind the writes"
    );
    open.send(()).expect("the gate");
    for text in ["one", "two", "three"] {
        assert_eq!(took.recv_timeout(WAIT), Ok(bytes(text)));
    }
}

#[test]
fn dropped_it_writes_what_is_queued_then_ends() {
    let (writer, open, took) = gated();
    writer.write(b"one".to_vec());
    writer.write(b"two".to_vec());
    drop(writer);
    open.send(()).expect("the gate");
    assert_eq!(took.recv_timeout(WAIT), Ok(bytes("one")));
    assert_eq!(took.recv_timeout(WAIT), Ok(bytes("two")));
    assert_eq!(
        took.recv_timeout(WAIT),
        Err(RecvTimeoutError::Disconnected),
        "its thread ended, the sink with it"
    );
}

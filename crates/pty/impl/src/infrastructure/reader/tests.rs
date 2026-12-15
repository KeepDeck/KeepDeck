//! The reader's loop over a read the test scripts: what it hands on, and how
//! it ends.

use std::collections::VecDeque;
use std::io;
use std::time::Duration;

use super::{pump, Pumped};
use crate::domain::mode::WhenFull;
use crate::infrastructure::output::{OutputQueue, PtyEvent, OUTPUT_CAP_BYTES};

/// A read that answers `script` in order, each `Ok` with its bytes, then
/// the end of the output.
fn scripted(script: Vec<io::Result<&'static [u8]>>) -> impl FnMut(&mut [u8]) -> io::Result<usize> {
    let mut script: VecDeque<_> = script.into();
    move |buf| match script.pop_front() {
        Some(Ok(bytes)) => {
            buf[..bytes.len()].copy_from_slice(bytes);
            Ok(bytes.len())
        }
        Some(Err(error)) => Err(error),
        None => Ok(0),
    }
}

/// The output `pump` handed on to a queue, as one run of bytes, and how it
/// ended.
fn pumped(script: Vec<io::Result<&'static [u8]>>) -> (Pumped, Vec<u8>) {
    let (producer, consumer) = OutputQueue::new(OUTPUT_CAP_BYTES, WhenFull::Drop).split();
    let end = pump(scripted(script), &producer);
    drop(producer);
    let mut bytes = Vec::new();
    while let Some(PtyEvent::Output(chunk)) = consumer.recv_timeout(Duration::from_millis(50)) {
        bytes.extend(chunk);
    }
    (end, bytes)
}

#[test]
fn a_read_a_signal_interrupted_is_read_again_and_the_rest_of_the_output_comes() {
    let interrupted = io::Error::from(io::ErrorKind::Interrupted);
    let (end, bytes) = pumped(vec![Ok(b"head "), Err(interrupted), Ok(b"tail")]);
    assert_eq!(end, Pumped::End);
    assert_eq!(bytes, b"head tail");
}

#[test]
fn a_read_that_fails_otherwise_ends_the_output_with_what_came_before_it() {
    let (end, bytes) = pumped(vec![
        Ok(b"head"),
        Err(io::Error::other("gone")),
        Ok(b"never"),
    ]);
    assert_eq!(end, Pumped::End);
    assert_eq!(bytes, b"head");
}

#[test]
fn a_push_nobody_takes_ends_the_reading() {
    let (producer, consumer) = OutputQueue::new(OUTPUT_CAP_BYTES, WhenFull::Drop).split();
    drop(consumer);
    assert_eq!(
        pump(scripted(vec![Ok(b"lost"), Ok(b"never")]), &producer),
        Pumped::ConsumerGone
    );
}

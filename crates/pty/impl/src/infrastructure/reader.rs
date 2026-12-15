//! A session's reader: the one thread that reads its PTY, pushes each read
//! onto the session's queue as it comes and, once the output is read to the
//! end, reaps the child and pushes its exit last. It owns both the output and
//! the child, so every output byte precedes the exit.

use std::io;
use std::thread;
use std::time::Duration;

use keepdeck_pty::PtyOutput;

use super::output::{Producer, PtyEvent, PushOutcome};

#[cfg(test)]
mod tests;

/// The most one read takes off the PTY.
const READ_BYTES: usize = 4096;

/// Where the log says why a session's output ended early.
const LOG: &str = "pty-reader";

/// Start the reader of `output`, pushing onto `producer`. A queue whose
/// consumer is gone has nobody to deliver to: the reader then lets the
/// session go — its tree stopped, `grace` between the TERM and the KILL, its
/// terminal drained — and pushes no exit.
pub fn start(mut output: PtyOutput, producer: Producer, grace: Duration) {
    thread::Builder::new()
        .name("keepdeck-pty-reader".into())
        .spawn(move || match pump(|buf| output.read(buf), &producer) {
            Pumped::End => {
                producer.push(PtyEvent::Exited(output.wait()));
            }
            Pumped::ConsumerGone => output.abandon(grace),
        })
        .expect("start a PTY reader thread");
}

/// How a session's output was read out.
#[derive(Debug, PartialEq, Eq)]
enum Pumped {
    /// To its end: the terminal closed, or a read failed for good.
    End,
    /// Up to a push nobody was left to take.
    ConsumerGone,
}

/// Read the output `read` gives onto `producer`, each read as it comes,
/// until it ends or the queue's consumer is gone. A read a signal
/// interrupted is read again — what is left of the output is not lost to
/// it; a read that fails otherwise ends the output, said in the log.
fn pump(mut read: impl FnMut(&mut [u8]) -> io::Result<usize>, producer: &Producer) -> Pumped {
    let mut buf = [0u8; READ_BYTES];
    loop {
        match read(&mut buf) {
            Ok(0) => return Pumped::End,
            Ok(n) => {
                if producer.push(PtyEvent::Output(buf[..n].to_vec())) == PushOutcome::ConsumerGone {
                    return Pumped::ConsumerGone;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                log::warn!(target: LOG, "the output ended on a failed read: {error}");
                return Pumped::End;
            }
        }
    }
}

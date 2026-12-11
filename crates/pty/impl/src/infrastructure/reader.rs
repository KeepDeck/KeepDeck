//! A session's reader: the one thread that reads its PTY, pushes each read
//! onto the session's queue as it comes and, once the output is read to the
//! end, reaps the child and pushes its exit last. It owns both the output and
//! the child, so every output byte precedes the exit.

use std::thread;
use std::time::Duration;

use keepdeck_pty::PtyOutput;

use super::output::{Producer, PtyEvent, PushOutcome};

/// The most one read takes off the PTY.
const READ_BYTES: usize = 4096;

/// Start the reader of `output`, pushing onto `producer`. A queue whose
/// consumer is gone has nobody to deliver to: the reader then lets the
/// session go — its tree stopped, `grace` between the TERM and the KILL, its
/// terminal drained — and pushes no exit.
pub fn start(mut output: PtyOutput, producer: Producer, grace: Duration) {
    thread::Builder::new()
        .name("keepdeck-pty-reader".into())
        .spawn(move || {
            let mut buf = [0u8; READ_BYTES];
            loop {
                match output.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let pushed = producer.push(PtyEvent::Output(buf[..n].to_vec()));
                        if pushed == PushOutcome::ConsumerGone {
                            output.abandon(grace);
                            return;
                        }
                    }
                }
            }
            producer.push(PtyEvent::Exited(output.wait()));
        })
        .expect("start a PTY reader thread");
}

//! A session's output for the tests, read to the end on a thread of its own:
//! a test waits for what it expects with a deadline, which a blocking read
//! cannot give it.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use keepdeck_pty::{ExitInfo, PtyOutput};

/// What the reading thread saw, in order: output, then the exit.
#[derive(Debug)]
pub enum Seen {
    Output(Vec<u8>),
    Exited(ExitInfo),
}

/// Read `output` to the end on a thread of its own, then reap the child.
pub fn read(mut output: PtyOutput) -> Receiver<Seen> {
    let (tell, seen) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = output.read(&mut buf) {
            let _ = tell.send(Seen::Output(buf[..n].to_vec()));
        }
        let _ = tell.send(Seen::Exited(output.wait().expect("reap test child")));
    });
    seen
}

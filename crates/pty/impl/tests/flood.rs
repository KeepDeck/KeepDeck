//! The reader thread of a Bytes session must never be the thing that stops a
//! child; a Pane session's must, rather than lose a byte.
//!
//! A PTY master that stops being read fills its kernel buffer within about a
//! kilobyte, and the child blocks mid-write — alive, silent, and looking
//! exactly like a hang. So anything that can pause the reader can freeze a
//! working agent: for a Bytes session nothing may, and these tests spawn real
//! processes to prove it cannot. A Pane session's screen must see every byte,
//! so there the program waits for it, as in any terminal that is behind.

#![cfg(unix)]

use std::thread;
use std::time::{Duration, Instant};

use keepdeck_pty::{ExitInfo, PtySession, PtySpec, TermSize};
use keepdeck_pty_sessions::domain::mode::WhenFull;
use keepdeck_pty_sessions::domain::sessions::STOP_GRACE;
use keepdeck_pty_sessions::infrastructure::output::{
    parse_drop_marker, Consumer, OutputQueue, PtyEvent, OUTPUT_CAP_BYTES,
};
use keepdeck_pty_sessions::infrastructure::reader;

fn spawn_sh(script: &str, when_full: WhenFull) -> (PtySession, Consumer) {
    let (session, output) = PtySession::spawn(PtySpec {
        command: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        env: Vec::new(),
        env_defaults: Vec::new(),
        cwd: None,
        size: TermSize::default(),
    })
    .expect("spawn sh");
    let (producer, consumer) = OutputQueue::new(OUTPUT_CAP_BYTES, when_full).split();
    reader::start(output, producer, STOP_GRACE);
    (session, consumer)
}

/// Wait for the child to be reaped, or give up at `deadline`.
fn reaped_within(session: &PtySession, deadline: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < deadline {
        if session.has_exited() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

/// A script writing `bytes` of output — comfortably past the queue's cap, so
/// the child cannot possibly finish while anything downstream is buffering it.
fn flooder(bytes: usize) -> String {
    format!("head -c {bytes} /dev/zero | tr '\\0' 'x'")
}

#[test]
fn a_flooding_child_finishes_while_nobody_drains() {
    let (session, consumer) = spawn_sh(&flooder(OUTPUT_CAP_BYTES * 2), WhenFull::Drop);
    // `consumer` is held and never read — that is the whole scenario. Held,
    // because dropping it would stop the child for an unrelated reason.

    assert!(
        reaped_within(&session, Duration::from_secs(30)),
        "the child never finished: the reader stalled and the PTY stopped being drained"
    );

    // The bytes that had to go are accounted for rather than silently missing.
    let mut announced = 0;
    while let Some(event) = consumer.recv_timeout(Duration::from_millis(200)) {
        match event {
            PtyEvent::Output(bytes) => announced += parse_drop_marker(&bytes).unwrap_or(0),
            PtyEvent::Exited(_) => break,
        }
    }
    assert!(
        announced > 0,
        "output was dropped to stay under the cap, so the gap must be announced"
    );
}

#[test]
fn a_dropped_consumer_stops_a_child_with_a_backlog() {
    let (session, consumer) = spawn_sh(&flooder(OUTPUT_CAP_BYTES * 2), WhenFull::Drop);
    // Take one event so the session is unmistakably running, then walk away
    // mid-flood: megabytes are still queued and the child is still writing.
    assert!(
        consumer.recv_timeout(Duration::from_secs(10)).is_some(),
        "expected the flood to start"
    );
    drop(consumer);

    assert!(
        reaped_within(&session, Duration::from_secs(30)),
        "a child nobody is listening to must be stopped and reaped, backlog or not"
    );
}

/// A Pane session's program writing past twice its queue's cap cannot finish
/// while nobody drains: it waits for its screen. Once drained, every byte it
/// wrote has arrived, in order, and it ended well.
#[test]
fn a_pane_sessions_child_waits_for_its_screen_and_loses_nothing() {
    // Numbers apart by spaces, with no line end: macOS's terminal driver
    // writes a line end as "\r\n", and as "\r\r\n" when its output ring has
    // one byte left, so only bytes it passes as they are say what the queue
    // kept.
    let written: Vec<u8> = (1..=1_300_000)
        .flat_map(|n| format!("{n} ").into_bytes())
        .collect();
    assert!(
        written.len() > 2 * OUTPUT_CAP_BYTES,
        "the flood is past the cap"
    );
    let dir = tempfile::tempdir().expect("a temporary folder");
    let file = dir.path().join("numbers");
    std::fs::write(&file, &written).expect("the numbers are written");
    // `cat` writes the file in large pieces: not held, it is done in a
    // fraction of the second nobody reads (about a tenth, on an M2 Pro).
    let (session, consumer) = spawn_sh(&format!("cat '{}'", file.display()), WhenFull::Wait);
    thread::sleep(Duration::from_secs(1));
    assert!(
        !session.has_exited(),
        "the program ended while nobody read: it did not wait for its screen"
    );

    let mut seen = Vec::new();
    let exit = loop {
        match consumer.recv_timeout(Duration::from_secs(10)) {
            Some(PtyEvent::Output(bytes)) => seen.extend_from_slice(&bytes),
            Some(PtyEvent::Exited(exit)) => break exit,
            None => panic!("the flood stopped short at {} bytes", seen.len()),
        }
    };
    assert_eq!(
        exit,
        ExitInfo {
            success: true,
            code: Some(0)
        },
        "the program ended cleanly"
    );
    let apart = seen
        .iter()
        .zip(&written)
        .position(|(seen, written)| seen != written);
    assert!(
        seen == written,
        "{} bytes arrived of {}, first apart at {apart:?}",
        seen.len(),
        written.len()
    );
}

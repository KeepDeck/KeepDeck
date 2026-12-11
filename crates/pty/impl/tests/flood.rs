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

use keepdeck_pty::{PtySession, PtySpec, TermSize};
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

/// A Pane session's program writing 8 MiB cannot finish while nobody drains:
/// it waits for its screen. Once drained, every byte has arrived, in order.
#[test]
fn a_pane_sessions_child_waits_for_its_screen_and_loses_nothing() {
    // Numbered lines, about 8 MiB of them, as the terminal hands them over.
    let lines = 1_100_000;
    let (session, consumer) = spawn_sh(
        &format!("awk 'BEGIN {{ for (n = 1; n <= {lines}; n++) print n }}'"),
        WhenFull::Wait,
    );
    thread::sleep(Duration::from_secs(1));
    assert!(
        !session.has_exited(),
        "the child finished with nobody draining: its output went somewhere else"
    );

    let mut seen = Vec::new();
    loop {
        match consumer.recv_timeout(Duration::from_secs(10)) {
            Some(PtyEvent::Output(bytes)) => seen.extend_from_slice(&bytes),
            Some(PtyEvent::Exited(_)) => break,
            None => panic!("the flood stopped short at {} bytes", seen.len()),
        }
    }
    let expected: Vec<u8> = (1..=lines)
        .flat_map(|n| format!("{n}\r\n").into_bytes())
        .collect();
    assert!(
        expected.len() > 2 * OUTPUT_CAP_BYTES,
        "the flood is past the cap"
    );
    assert_eq!(seen.len(), expected.len(), "every byte arrived");
    assert!(seen == expected, "in order, byte for byte");
    assert!(reaped_within(&session, Duration::from_secs(5)));
}

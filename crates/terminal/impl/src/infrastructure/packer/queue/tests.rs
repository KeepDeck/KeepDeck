use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use keepdeck_lifecycle_api::SessionId;

use super::*;

/// The longest a test waits for another thread.
const WAIT: Duration = Duration::from_secs(5);

fn sender(session: u64, generation: u64) -> Sender {
    Sender {
        session: SessionId(session),
        generation,
    }
}

/// What comes out next, in a word.
fn next(queue: &Queue<&'static str>) -> String {
    match queue.pop() {
        Some(QueueEvent::Open(sender)) => format!("open {}", sender.generation),
        Some(QueueEvent::Close(sender)) => format!("close {}", sender.generation),
        Some(QueueEvent::History(_)) => "path".into(),
        Some(QueueEvent::Work(work)) => work.into(),
        None => "end".into(),
    }
}

/// Everything waits already, told in the order least like the one it is taken
/// in: a pair's opening comes before its closing and all work.
#[test]
fn an_opening_is_taken_before_a_closing_the_path_and_the_work_that_wait() {
    let queue = Queue::new();
    assert!(queue.push(Priority::Background, "background"));
    assert!(queue.push(Priority::Visible, "visible"));
    assert!(queue.publish_history(PathBuf::from("history")));
    assert!(queue.close_session(sender(1, 1)));
    queue.open_session(sender(1, 2));
    queue.open_session(sender(1, 1));
    queue.close();
    let taken: Vec<String> = (0..7).map(|_| next(&queue)).collect();
    assert_eq!(
        taken,
        [
            "open 1",
            "open 2",
            "close 1",
            "path",
            "visible",
            "background",
            "end"
        ]
    );
}

#[test]
fn no_opening_is_taken_once_the_queue_is_closed() {
    let queue: Queue<&str> = Queue::new();
    queue.close();
    queue.open_session(sender(1, 1));
    assert_eq!(next(&queue), "end");
}

/// The key of the read [`among_others`] is about.
fn key() -> WorkKey {
    (sender(1, 1), AttemptId(2))
}

/// `read` waiting in the background by [`key`], behind reads whose keys differ
/// from it by the session, the generation or the attempt alone, and ahead of
/// two works with no key.
fn among_others(read: &'static str) -> Queue<&'static str> {
    let queue = Queue::new();
    for (key, read) in [
        ((sender(2, 1), AttemptId(2)), "another session's"),
        ((sender(1, 2), AttemptId(2)), "another opening's"),
        ((sender(1, 1), AttemptId(1)), "another attempt"),
        (key(), read),
    ] {
        assert_eq!(queue.push_keyed(Priority::Background, key, read), Ok(()));
    }
    assert!(queue.push(Priority::Background, "packing"));
    assert!(queue.push(Priority::Background, "last"));
    queue
}

/// A read raised goes behind the visible work that waits by then, and raised
/// again it stays there, ahead of what came after it. The background work it
/// leaves keeps its order.
#[test]
fn a_read_raised_twice_goes_behind_the_visible_work_of_the_first_time() {
    let queue = among_others("raised");
    assert!(queue.push(Priority::Visible, "visible before"));
    queue.promote(key());
    assert!(queue.push(Priority::Visible, "visible after"));
    queue.promote(key());
    queue.close();
    let taken: Vec<String> = (0..9).map(|_| next(&queue)).collect();
    assert_eq!(
        taken,
        [
            "visible before",
            "raised",
            "visible after",
            "another session's",
            "another opening's",
            "another attempt",
            "packing",
            "last",
            "end"
        ]
    );
}

/// A read is cancelled by its whole key, and only while it waits: cancelled
/// again, or once taken, it brings nothing, and the others keep their order.
#[test]
fn a_read_is_cancelled_alone_and_not_once_it_is_taken() {
    let queue = among_others("cancelled");
    assert_eq!(queue.cancel(key()), Some("cancelled"));
    assert_eq!(queue.cancel(key()), None, "cancelled already");
    queue.close();
    assert_eq!(next(&queue), "another session's");
    let taken = (sender(2, 1), AttemptId(2));
    assert_eq!(queue.cancel(taken), None, "taken already");
    let rest: Vec<String> = (0..5).map(|_| next(&queue)).collect();
    assert_eq!(
        rest,
        [
            "another opening's",
            "another attempt",
            "packing",
            "last",
            "end"
        ]
    );
}

/// A read whose key waits already, in the background or raised, is handed
/// back: the first one waits on and is taken once.
#[test]
fn a_read_by_a_key_that_waits_is_handed_back_and_the_first_is_taken_once() {
    let queue = among_others("first");
    let again = queue.push_keyed(Priority::Visible, key(), "second");
    assert_eq!(again, Err("second"), "the first in the background");
    queue.promote(key());
    let again = queue.push_keyed(Priority::Background, key(), "third");
    assert_eq!(again, Err("third"), "the first raised");
    queue.close();
    let taken: Vec<String> = (0..7).map(|_| next(&queue)).collect();
    assert_eq!(
        taken,
        [
            "first",
            "another session's",
            "another opening's",
            "another attempt",
            "packing",
            "last",
            "end"
        ]
    );
}

/// Whether the worker comes to sleep on `queue`: told under its lock, so by
/// then the worker waits to be woken.
fn falls_asleep(queue: &Queue<&'static str>) -> bool {
    let end = Instant::now() + WAIT;
    while !lock(&queue.gate).sleeping {
        if Instant::now() >= end {
            return false;
        }
        thread::yield_now();
    }
    true
}

#[test]
fn work_with_a_key_or_none_wakes_the_worker_asleep_which_takes_it() {
    for keyed in [false, true] {
        let queue = Queue::new();
        let (taken, heard) = mpsc::channel();
        let (asleep, woken) = thread::scope(|scope| {
            let queue = &queue;
            scope.spawn(move || taken.send(next(queue)));
            let asleep = falls_asleep(queue);
            let woken = asleep.then(|| {
                let queued = if keyed {
                    queue.push_keyed(Priority::Background, key(), "work") == Ok(())
                } else {
                    queue.push(Priority::Background, "work")
                };
                (queued, heard.recv_timeout(WAIT))
            });
            // The scope waits for the worker to end. `close` wakes only one it
            // holds to be asleep, so one left asleep by mistake is woken here.
            lock(&queue.gate).closed = true;
            queue.wake.notify_all();
            (asleep, woken)
        });
        assert!(asleep, "keyed: {keyed}");
        let work = Ok("work".to_string());
        assert_eq!(woken, Some((true, work)), "keyed: {keyed}");
    }
}

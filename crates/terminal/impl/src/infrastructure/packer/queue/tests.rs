use keepdeck_lifecycle_api::SessionId;

use super::*;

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

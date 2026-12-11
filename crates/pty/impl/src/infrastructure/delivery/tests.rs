//! The delivery on real queues: what crosses, in what pieces, in what order.

use super::*;
use crate::domain::mode::WhenFull;
use crate::infrastructure::output::OutputQueue;

fn decoded(events: &[SessionEvent]) -> Vec<u8> {
    events
        .iter()
        .flat_map(|event| match event {
            SessionEvent::Output { data } => BASE64.decode(data).expect("base64 output"),
            SessionEvent::Exit { .. } => Vec::new(),
        })
        .collect()
}

/// The most the output queue ever hands over in one chunk is 64 KiB.
#[test]
fn no_output_message_reaches_the_channel_queue_threshold() {
    let run: Vec<u8> = (0..64 * 1024).map(|i| (i % 251) as u8).collect();
    let messages: Vec<SessionEvent> = output_messages(&run).collect();
    assert!(messages.len() > 1, "a long run is split");
    for message in &messages {
        let json = serde_json::to_string(message).expect("serialises");
        assert!(
            json.len() < 8192,
            "a {}-byte message would be queued",
            json.len()
        );
    }
    assert_eq!(
        decoded(&messages),
        run,
        "splitting loses and reorders nothing"
    );
}

#[test]
fn output_crosses_as_base64() {
    let json = serde_json::to_string(&output_messages(b"hi").next().unwrap()).unwrap();
    assert_eq!(json, r#"{"type":"output","data":"aGk="}"#);
}

fn queue_of(events: Vec<PtyEvent>) -> Consumer {
    let (producer, consumer) = OutputQueue::new(1 << 20, WhenFull::Drop).split();
    for event in events {
        producer.push(event);
    }
    consumer
}

#[test]
fn held_output_goes_out_before_the_exit() {
    let consumer = queue_of(vec![
        PtyEvent::Output(b"a".to_vec()),
        PtyEvent::Output(b"b".to_vec()),
        PtyEvent::Exited(ExitInfo {
            success: true,
            code: Some(0),
        }),
    ]);
    let mut sent = Vec::new();
    let end = deliver(&consumer, "s", |event| {
        sent.push(event);
        true
    });
    assert_eq!(end, DeliveryEnd::Exited);
    assert_eq!(decoded(&sent), b"ab");
    assert_eq!(
        sent.last(),
        Some(&SessionEvent::Exit {
            success: true,
            code: Some(0)
        })
    );
}

#[test]
fn output_held_when_the_producer_leaves_is_still_sent() {
    let consumer = queue_of(vec![PtyEvent::Output(b"tail".to_vec())]);
    let mut sent = Vec::new();
    let end = deliver(&consumer, "s", |event| {
        sent.push(event);
        true
    });
    assert_eq!(end, DeliveryEnd::ProducerGone);
    assert_eq!(decoded(&sent), b"tail");
}

#[test]
fn a_gone_channel_ends_delivery() {
    let consumer = queue_of(vec![
        PtyEvent::Output(b"x".to_vec()),
        PtyEvent::Exited(ExitInfo {
            success: true,
            code: Some(0),
        }),
    ]);
    let mut attempts = 0;
    let end = deliver(&consumer, "s", |_| {
        attempts += 1;
        false
    });
    assert_eq!(end, DeliveryEnd::ChannelGone);
    assert_eq!(attempts, 1, "nothing is sent after the channel is gone");
}

#[test]
fn output_apart_by_more_than_the_window_goes_as_separate_messages() {
    let (producer, consumer) = OutputQueue::new(1 << 20, WhenFull::Drop).split();
    let writer = std::thread::spawn(move || {
        producer.push(PtyEvent::Output(b"first".to_vec()));
        std::thread::sleep(OUTPUT_COALESCE * 12);
        producer.push(PtyEvent::Output(b"second".to_vec()));
    });
    let mut sent = Vec::new();
    let end = deliver(&consumer, "s", |event| {
        sent.push(event);
        true
    });
    writer.join().unwrap();
    assert_eq!(end, DeliveryEnd::ProducerGone);
    assert_eq!(sent.len(), 2, "the first burst did not wait for the second");
    assert_eq!(decoded(&sent), b"firstsecond");
}

//! A session's delivery, one thread per session. A Bytes session's goes to
//! the page: what its queue hands over crosses to the session's channel as
//! base64 messages small enough to go straight to the page, held a moment so
//! a burst of reads crosses as one message, and the exit after everything
//! before it. A Pane session's goes to its screen, and the page hears only
//! its exit.

use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use keepdeck_pty::ExitInfo;

use super::output::{parse_drop_marker, Consumer, PtyEvent};
use crate::domain::mode::SessionMode;
use crate::domain::screens::Screens;
use crate::domain::wire::SessionEvent;
use keepdeck_lifecycle_api::SessionId;

/// Largest slice of terminal output one channel message carries.
///
/// Tauri runs a channel message whose JSON is under 8192 bytes straight in the
/// page, and parks anything bigger in a queue in this process — one with no
/// bound, emptied only when the page fetches each entry back
/// (`ChannelDataIpcQueue`). 5 632 bytes encode to 7 512 base64 characters,
/// which with the event's framing stays under that line, so terminal output
/// never takes the queued path: a larger run is split across messages.
const OUTPUT_MESSAGE_BYTES: usize = 5632;

/// How long delivery holds output for more before sending it. A repaint
/// arrives as a burst of small reads; sent as one message instead of one per
/// read, its bytes cost the page about half the garbage (~5 bytes per byte in
/// a 512-byte message, ~2.7 in a 4 KB one). Eight milliseconds is half a
/// frame, under what a keystroke's echo can be felt to lag by.
const OUTPUT_COALESCE: Duration = Duration::from_millis(8);

/// The messages one run of output crosses as.
fn output_messages(bytes: &[u8]) -> impl Iterator<Item = SessionEvent> + '_ {
    bytes
        .chunks(OUTPUT_MESSAGE_BYTES)
        .map(|chunk| SessionEvent::Output {
            data: BASE64.encode(chunk),
        })
}

/// Why a session's delivery stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum DeliveryEnd {
    /// The child exited; its exit was the last event sent.
    Exited,
    /// The page dropped the channel (reload, close).
    ChannelGone,
    /// The process layer closed without reporting an exit.
    ProducerGone,
    /// A panic stopped it: nothing more reached the page or the screen,
    /// the end included.
    Fell,
}

/// Forward a session's events to `send` until it ends.
///
/// Output is held for up to [`OUTPUT_COALESCE`] from its first byte, or until
/// a message's worth has gathered, then sent as [`output_messages`]; whatever
/// is held goes out before the exit, so output always precedes it. `send`
/// answers `false` once the channel is gone. The drop marker is read per
/// chunk as the queue hands it over — it travels as a chunk of its own there —
/// before any merging.
pub fn deliver(
    events: &Consumer,
    session_id: &str,
    mut send: impl FnMut(SessionEvent) -> bool,
) -> DeliveryEnd {
    let mut held: Vec<u8> = Vec::new();
    let mut held_since = Instant::now();
    loop {
        let next = if held.is_empty() {
            events.recv()
        } else {
            match OUTPUT_COALESCE.checked_sub(held_since.elapsed()) {
                Some(left) if !left.is_zero() => events.recv_timeout(left),
                _ => None,
            }
        };
        match next {
            Some(PtyEvent::Output(bytes)) => {
                // The queue marks output it had to drop; this is the one place
                // that reads the mark, so a stall long enough to lose bytes
                // leaves a trace in the log and not only on the screen. It
                // arrives when the mark is finally drained — i.e. once
                // delivery is moving again.
                if let Some(lost) = parse_drop_marker(&bytes) {
                    log::warn!(
                        "session {session_id}: output dropped — {lost} bytes lost to a stalled consumer"
                    );
                }
                if held.is_empty() {
                    held_since = Instant::now();
                }
                held.extend_from_slice(&bytes);
                if held.len() >= OUTPUT_MESSAGE_BYTES && !send_held(&mut held, &mut send) {
                    return DeliveryEnd::ChannelGone;
                }
            }
            Some(PtyEvent::Exited(info)) => {
                if !send_held(&mut held, &mut send) || !send(exit(info)) {
                    return DeliveryEnd::ChannelGone;
                }
                return DeliveryEnd::Exited;
            }
            // Nothing held means `recv` waited and the producer is gone.
            None if held.is_empty() => return DeliveryEnd::ProducerGone,
            // The window closed (or the producer left — the next `recv` says).
            None => {
                if !send_held(&mut held, &mut send) {
                    return DeliveryEnd::ChannelGone;
                }
            }
        }
    }
}

/// Forward a Pane session's events until it ends: its output to its screen,
/// in order — the screen may make this wait, and the program with it — then
/// the end to the screen, after all of it, and the exit to the page. The
/// page hears nothing before the exit, so only the exit finds it gone.
pub fn forward(
    events: &Consumer,
    session: SessionId,
    screens: &dyn Screens,
    mut page: impl FnMut(SessionEvent) -> bool,
) -> DeliveryEnd {
    loop {
        match events.recv() {
            Some(PtyEvent::Output(bytes)) => screens.output(session, bytes),
            Some(PtyEvent::Exited(info)) => {
                screens.exited(session);
                return if page(exit(info)) {
                    DeliveryEnd::Exited
                } else {
                    DeliveryEnd::ChannelGone
                };
            }
            // The reader went without an exit: the screen still hears the
            // end, and the page has no exit to hear.
            None => {
                screens.exited(session);
                return DeliveryEnd::ProducerGone;
            }
        }
    }
}

/// What is left of a session's events after its delivery stopped, read to
/// the end and let go: its exit, if the reader saw one.
pub fn drain(events: &Consumer) -> Option<ExitInfo> {
    loop {
        match events.recv()? {
            PtyEvent::Output(_) => {}
            PtyEvent::Exited(info) => return Some(info),
        }
    }
}

/// The end a delivery that fell never told, told once the session is over:
/// a Pane session's screen hears it, then the page hears the exit, if there
/// was one.
pub fn end_after_fall(
    mode: SessionMode,
    session: SessionId,
    screens: &dyn Screens,
    exited: Option<ExitInfo>,
    mut page: impl FnMut(SessionEvent) -> bool,
) {
    if mode == SessionMode::Pane {
        screens.exited(session);
    }
    if let Some(info) = exited {
        page(exit(info));
    }
}

/// The page's word for how the child ended.
fn exit(info: ExitInfo) -> SessionEvent {
    SessionEvent::Exit {
        success: info.success,
        code: info.code,
    }
}

/// Send what delivery holds and empty it; `false` once the channel is gone.
fn send_held(held: &mut Vec<u8>, send: &mut impl FnMut(SessionEvent) -> bool) -> bool {
    let delivered = output_messages(held).all(send);
    held.clear();
    delivered
}

#[cfg(test)]
mod tests;

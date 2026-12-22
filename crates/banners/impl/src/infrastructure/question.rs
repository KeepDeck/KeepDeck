//! The question whether the app may show banners, asked of macOS by one
//! request at a time: what macOS does with a second one while the person has
//! not answered the first is not known.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::domain::Answer;

#[derive(Clone, Default)]
pub(super) struct Question(Arc<Mutex<Asked>>);

#[derive(Default)]
struct Asked {
    /// Until when the request macOS has not answered yet is waited for; none
    /// while no request is open.
    open_until: Option<Instant>,
    /// Everyone waiting for that answer.
    waiting: Vec<Sender<Answer>>,
}

impl Question {
    /// macOS's answer. The first to ask makes the `request`, and whoever asks
    /// within `limit` of it waits with them. Past that everyone hears
    /// `Unanswered`, and so does, at once, whoever asks before macOS has
    /// answered: the person who left the question alone is not asked again.
    pub(super) fn ask(&self, limit: Duration, request: impl FnOnce(Question)) -> Answer {
        let (tell, heard) = mpsc::channel();
        let mut asked = self.asked();
        let open_until = asked.open_until;
        let until = open_until.unwrap_or_else(|| Instant::now() + limit);
        asked.open_until = Some(until);
        asked.waiting.push(tell);
        // Let go before the request: its answer may come within the call.
        drop(asked);
        if open_until.is_none() {
            request(self.clone());
        }
        // Nothing is left to wait once the request's limit has passed.
        heard
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .unwrap_or(Answer::Unanswered)
    }

    /// macOS has answered, however late: everyone waiting hears it, and the
    /// next to ask makes a request again.
    pub(super) fn answered(&self, answer: Answer) {
        let mut asked = self.asked();
        asked.open_until = None;
        for waiting in asked.waiting.drain(..) {
            // One whose limit has passed hears nothing any more.
            let _ = waiting.send(answer);
        }
    }

    /// Nothing panics while it is held, and nothing half done could be left.
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;

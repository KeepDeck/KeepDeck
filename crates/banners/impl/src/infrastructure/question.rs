//! The question whether the app may show banners, asked of macOS by one
//! request at a time: what macOS does with a second one while the person has
//! not answered the first is not known. What a banner does as it comes is the
//! domain's to say ([`arrival`]); here are the lock, the clock and the wait.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::domain::{arrival, Answer, Arrival, Banner, Request};

#[derive(Clone, Default)]
pub(super) struct Question(Arc<Mutex<Asked>>);

#[derive(Default)]
struct Asked {
    /// Until when the request macOS has not answered yet is waited for; none
    /// while no request is open.
    open_until: Option<Instant>,
    /// Everyone waiting for that answer. Whoever stops waiting leaves.
    waiting: Vec<Waiting>,
    /// How many have ever waited, which numbers them.
    waited: u64,
}

struct Waiting {
    number: u64,
    /// None is the person's own wish to be asked: no banner is a copy of it.
    banner: Option<Banner>,
    tell: Sender<Answer>,
}

impl Question {
    /// macOS's answer for `banner`. A banner that finds no request open makes
    /// the `request`, waited for no longer than `limit`; one that joins it
    /// waits for what is left of that.
    pub(super) fn ask(&self, banner: &Banner, limit: Duration, request: impl FnOnce(Question)) -> Answer {
        let now = Instant::now();
        let mut asked = self.asked();
        let waiting = asked.waiting.iter().filter_map(|one| one.banner.as_ref());
        let does = arrival(asked.request(now), waiting, banner);
        if let Arrival::Hears(answer) = does {
            return answer;
        }
        let until = *asked.open_until.get_or_insert(now + limit);
        let request = (does == Arrival::Asks).then_some(request);
        self.wait(asked, Some(banner.clone()), until, request)
    }

    /// macOS's answer to a `request` made whatever stands open: the person
    /// themselves wants to be asked. Banners that come meanwhile wait with it.
    pub(super) fn ask_anew(&self, limit: Duration, request: impl FnOnce(Question)) -> Answer {
        let until = Instant::now() + limit;
        let mut asked = self.asked();
        asked.open_until = Some(until);
        self.wait(asked, None, until, Some(request))
    }

    fn wait(
        &self,
        mut asked: MutexGuard<'_, Asked>,
        banner: Option<Banner>,
        until: Instant,
        request: Option<impl FnOnce(Question)>,
    ) -> Answer {
        asked.waited += 1;
        let number = asked.waited;
        let (tell, heard) = mpsc::channel();
        asked.waiting.push(Waiting { number, banner, tell });
        // Let go before the request: its answer may come within the call.
        drop(asked);
        if let Some(request) = request {
            request(self.clone());
        }
        heard.recv_timeout(until.saturating_duration_since(Instant::now())).unwrap_or_else(|_| {
            self.asked().waiting.retain(|one| one.number != number);
            Answer::Unanswered
        })
    }

    /// macOS has answered, however late: everyone waiting hears it, and the
    /// next to ask makes a request again.
    pub(super) fn answered(&self, answer: Answer) {
        let mut asked = self.asked();
        asked.open_until = None;
        for waiting in asked.waiting.drain(..) {
            // One whose limit has just passed hears nothing any more.
            let _ = waiting.tell.send(answer.clone());
        }
    }

    /// Nothing panics while it is held, and nothing half done could be left.
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Asked {
    fn request(&self, now: Instant) -> Request {
        match self.open_until {
            None => Request::Closed,
            Some(until) if now < until => Request::Open,
            Some(_) => Request::Overdue,
        }
    }
}

#[cfg(test)]
mod tests;

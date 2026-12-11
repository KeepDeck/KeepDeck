//! The window's scroll gesture, run on a thread of its own: the scroll
//! source's inputs and the page's claims reach the gesture's machine
//! ([`crate::domain::gesture`]) in the order they come, its timers fire on
//! that thread, and what it asks of a view goes, as that view's own event,
//! to whoever delivers it — the feeder of the terminal the view is routed
//! to. A step that panics loses its event alone: the machine was assigned
//! before its effects ran. It decides nothing.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use keepdeck_fsm::Next;
use keepdeck_fsm_runtime::Timers;

use crate::domain::gesture::{self, Effect, Event, Gesture};
use crate::domain::layout::ViewId;
use crate::domain::views;

/// The gesture's thread. Dropping it stops the thread and waits for it.
pub(super) struct Runner {
    inbox: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

enum Message {
    Event(Event),
    Stop,
}

impl Runner {
    /// The gesture's thread started, what it asks of a view handed to
    /// `deliver`; an error if the thread does not start.
    pub fn start(deliver: impl Fn(ViewId, views::Event) + Send + 'static) -> io::Result<Runner> {
        let (inbox, inbound) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("keepdeck-terminal-gesture".into())
            .spawn(move || run(&inbound, &deliver))?;
        Ok(Runner {
            inbox,
            thread: Some(thread),
        })
    }

    /// `event` for the gesture, after every one given before.
    pub fn send(&self, event: Event) {
        let _ = self.inbox.send(Message::Event(event));
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        let _ = self.inbox.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Until it is stopped: the timers due by now stepped, then the next
/// message — waiting for it, or for the next timer.
fn run(inbound: &Receiver<Message>, deliver: &dyn Fn(ViewId, views::Event)) {
    let mut gesture = Gesture::default();
    let mut timers = Timers::default();
    loop {
        while let Some(event) = timers.due(Instant::now()) {
            step(&mut gesture, &mut timers, event, deliver);
        }
        let message = match timers.next() {
            Some(at) => match inbound.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(message) => message,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match inbound.recv() {
                Ok(message) => message,
                Err(_) => return,
            },
        };
        match message {
            Message::Event(event) => step(&mut gesture, &mut timers, event, deliver),
            Message::Stop => return,
        }
    }
}

/// `event` told to the gesture, under a guard: its state taken, its timers
/// owed, and each view's event delivered in order.
fn step(
    gesture: &mut Gesture,
    timers: &mut Timers<Event>,
    event: Event,
    deliver: &dyn Fn(ViewId, views::Event),
) {
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        let Next { state, effects } = gesture::update(gesture, event);
        if let Some(state) = state {
            *gesture = state;
        }
        timers.owe(gesture::work(gesture), Instant::now());
        for effect in effects {
            let (view, event) = heard(effect);
            deliver(view, event);
        }
    }));
}

/// What the gesture asks of a view, as the view's own event.
fn heard(effect: Effect) -> (ViewId, views::Event) {
    match effect {
        Effect::Scroll {
            view,
            by,
            point,
            mods,
            at,
        } => (
            view,
            views::Event::Wheel {
                view,
                by,
                point,
                mods,
                at,
            },
        ),
        Effect::Glide { view, v, at } => (view, views::Event::Glided { view, v, at }),
        Effect::Halt { view, at } => (view, views::Event::Halted { view, at }),
    }
}

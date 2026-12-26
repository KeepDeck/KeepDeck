//! The display's port: its one way in, from any thread.
//!
//! A Frame shown goes straight into the render thread's table of Frames, and
//! the render thread is told: it draws the Frame on the display's next tick
//! if it differs from the one shown, by the render loop's own rule. The main
//! thread is woken for a Frame only when it has something to do there: the
//! view's first Frame, which its panes are made from, and a new background,
//! which its panes' layers show beyond the grid. Once a view has a Frame, the
//! stage makes its panes itself whenever a layout lists it.
//!
//! A new page life forgets every Frame of the old one at once — its views
//! are not the new page's, and a view the new page names alike gets no pane
//! from another life's Frame; the old panes keep what they drew until the
//! stage takes them away.
//!
//! A new page life, a layout and a view gone with its terminal are the
//! stage's: they wait in the mailbox, in order, with the views whose Frame
//! has something for the main thread, and the main run loop is woken. A
//! view the page let go leaves the stage nothing: its Frame is forgotten,
//! and its panes go with the layouts that list it. The stage takes them at the
//! start of its next pass, before Core Animation's commit — for a call made
//! on the main thread, the pass of the same turn.

use std::collections::BTreeSet;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use super::wake_main;
use crate::domain::display::{Drawn, FrameSource, TerminalDisplay};
use crate::domain::frame::Frame;
use crate::domain::layout::{Layout, ViewId};
use crate::infrastructure::lock;
use crate::infrastructure::render_loop::{Input, Shared};

/// The port of one display.
pub(super) struct Port {
    shared: Arc<Shared>,
    /// The render thread's.
    input: Sender<Input>,
    mailbox: Arc<Mailbox>,
}

/// What the port leaves for the stage, between two of its passes.
#[derive(Default)]
pub(super) struct Mailbox(Mutex<Mail>);

/// What the stage takes from the mailbox at once.
#[derive(Default)]
pub(super) struct Mail {
    /// The stage's calls, in the order they were made.
    pub calls: Vec<Call>,
    /// The views whose latest Frame has something for the main thread.
    pub noted: BTreeSet<ViewId>,
}

/// A call the stage carries out.
pub(super) enum Call {
    /// A new page life.
    Connect,
    /// The page's layout.
    Place(Layout),
    /// The view is gone.
    Release(ViewId),
}

impl Port {
    pub fn new(shared: Arc<Shared>, input: Sender<Input>, mailbox: Arc<Mailbox>) -> Port {
        Port {
            shared,
            input,
            mailbox,
        }
    }
}

impl TerminalDisplay for Port {
    /// Every Frame is forgotten at once, so a Frame shown in a view after
    /// this is its first again.
    fn connect(&self) {
        self.shared.forget_all();
        self.mailbox.connect();
    }

    fn place(&self, layout: Layout) {
        self.mailbox.post(Call::Place(layout));
    }

    fn show(&self, view: ViewId, frame: Arc<Frame>, source: FrameSource) {
        let background = frame.background;
        let before = self.shared.submit(view, frame, source);
        if before.is_none_or(|before| before.background != background) {
            self.mailbox.note(view);
        }
        let _ = self.input.send(Input::Submitted);
    }

    /// The Frame is forgotten at once, so a Frame shown in the view after
    /// this is its first again; its panes go in the stage's next pass.
    fn release(&self, view: ViewId) {
        self.shared.forget(view);
        self.mailbox.post(Call::Release(view));
    }

    /// The Frame is forgotten at once, and nothing is left for the stage:
    /// with no Frame, no pane is made for the view again, and the stage
    /// drops the panes it has as it drops a hidden view's — in the commit
    /// that places a layout no longer listing it.
    fn forget(&self, view: ViewId) {
        self.shared.forget(view);
    }

    fn drawn(&self, view: ViewId) -> Option<Drawn> {
        self.shared.drawn(view)
    }
}

impl Mailbox {
    /// Everything the port left, which the stage carries out now.
    pub fn take(&self) -> Mail {
        std::mem::take(&mut *lock(&self.0))
    }

    /// A new page life: what was noted of the old one's Frames goes too.
    fn connect(&self) {
        let mut mail = lock(&self.0);
        mail.noted.clear();
        mail.calls.push(Call::Connect);
        drop(mail);
        wake_main();
    }

    fn post(&self, call: Call) {
        lock(&self.0).calls.push(call);
        wake_main();
    }

    fn note(&self, view: ViewId) {
        lock(&self.0).noted.insert(view);
        wake_main();
    }
}

#[cfg(test)]
mod tests;

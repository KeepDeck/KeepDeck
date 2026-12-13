//! The window at work: the frame kept on disk behind the domain's
//! [`FrameStore`], the machine run with its handler, and what the glue
//! holds of it — one [`WindowFrame`].

pub mod file;
pub mod handler;

use std::path::Path;
use std::sync::Arc;

use keepdeck_fsm_runtime::{At, Runtime};
use tokio::sync::watch;

use crate::domain::frame::Seen;
use crate::domain::machine::{update, work, Event, State};
use crate::domain::port::{FrameStore, WindowControl};
use file::{FrameFile, WINDOW_FILE};
use handler::Handler;

/// Where the log says what the window's frame came to.
const LOG: &str = "window-frame";

/// The window's frame of this run: its machine, reading the frame kept at
/// once, and the states it publishes.
pub struct WindowFrame {
    machine: Runtime<State, Event>,
}

impl WindowFrame {
    /// The window's machine, building the window through `control` from
    /// the frame in `store`. Call where a tokio runtime is entered.
    pub fn start(control: Arc<dyn WindowControl>, store: Arc<dyn FrameStore>) -> WindowFrame {
        let machine = Runtime::start(State::default(), update, work, Handler::new(control, store));
        WindowFrame { machine }
    }

    /// [`WindowFrame::start`] with the frame kept in `home`'s
    /// [`WINDOW_FILE`].
    pub fn start_at(home: &Path, control: Arc<dyn WindowControl>) -> WindowFrame {
        WindowFrame::start(control, Arc::new(FrameFile::new(home.join(WINDOW_FILE))))
    }

    /// The window is built and shown, as first read.
    pub fn built(&self, seen: Seen) {
        self.machine.send(Event::Built(seen));
    }

    /// The window, read after it changed.
    pub fn changed(&self, seen: Seen) {
        self.machine.send(Event::Changed(seen));
    }

    /// The system changed the displays connected.
    pub fn displays_changed(&self) {
        self.machine.send(Event::DisplaysChanged);
    }

    /// The stream of the machine's states: the latest, then each change.
    pub fn state(&self) -> watch::Receiver<At<State>> {
        self.machine.state()
    }
}

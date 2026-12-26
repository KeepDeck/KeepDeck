//! The window at work: the frame kept on disk behind the domain's
//! [`FrameStore`], the machine run with its handler, on macOS each change of
//! the displays connected told to it, and what the glue holds of it — one
//! [`WindowFrame`].

#[cfg(target_os = "macos")]
mod displays;
pub mod dock;
pub mod file;
pub mod handler;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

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
    /// On macOS, each change of the displays connected told to the machine
    /// for as long as the window's frame is held.
    #[cfg(target_os = "macos")]
    _displays: displays::Displays,
}

impl WindowFrame {
    /// The window's machine, building the window through `control` from
    /// the frame in `store`, and settled after `quiet` unchanged
    /// ([`QUIET`](crate::domain::machine::QUIET) in the app). Call where a
    /// tokio runtime is entered.
    pub fn start(
        control: Arc<dyn WindowControl>,
        store: Arc<dyn FrameStore>,
        quiet: Duration,
    ) -> WindowFrame {
        let machine = Runtime::start(
            State::new(quiet),
            update,
            work,
            Handler::new(control, store),
        );
        WindowFrame {
            #[cfg(target_os = "macos")]
            _displays: displays::Displays::follow(machine.clone()),
            machine,
        }
    }

    /// [`WindowFrame::start`] with the frame kept in `home`'s
    /// [`WINDOW_FILE`].
    pub fn start_at(home: &Path, control: Arc<dyn WindowControl>, quiet: Duration) -> WindowFrame {
        WindowFrame::start(
            control,
            Arc::new(FrameFile::new(home.join(WINDOW_FILE))),
            quiet,
        )
    }

    /// The window is built and shown, as first read.
    pub fn built(&self, seen: Seen) {
        self.machine.send(Event::Built(seen));
    }

    /// The window, read after it changed.
    pub fn changed(&self, seen: Seen) {
        self.machine.send(Event::Changed(seen));
    }

    /// The stream of the machine's states: the latest, then each change.
    pub fn state(&self) -> watch::Receiver<At<State>> {
        self.machine.state()
    }
}

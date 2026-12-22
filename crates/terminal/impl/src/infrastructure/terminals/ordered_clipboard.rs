//! The clipboard as every terminal's feeder writes and reads it: the
//! [`Clipboard`] port and the turn of the text given it last, one for all the
//! terminals. A text's turn is checked and the text given to the port under
//! one lock, so no other comes between the two. It gives no turns, and
//! decides nothing: which text goes on the clipboard is the domain's
//! ([`Written`]).

use std::sync::{Arc, Mutex};

use crate::domain::clipboard::{Clipboard, Reply, Turn, Written};
use crate::infrastructure::render_loop::lock;

pub(super) struct OrderedClipboard {
    port: Arc<dyn Clipboard>,
    written: Mutex<Written>,
}

impl OrderedClipboard {
    /// `port`, with no text given to it yet.
    pub fn over(port: Arc<dyn Clipboard>) -> OrderedClipboard {
        OrderedClipboard {
            port,
            written: Mutex::default(),
        }
    }

    /// `text`, asked for at `turn`, goes on the clipboard, unless one asked
    /// for after it did; whether it was given to the port.
    pub fn write(&self, turn: Turn, text: String) -> bool {
        let mut written = lock(&self.written);
        let newest = written.write(turn);
        if newest {
            self.port.write(text);
        }
        newest
    }

    /// The pasteboard's text, to `reply`.
    pub fn text(&self, reply: Reply) {
        self.port.text(reply);
    }

    /// The pasteboard's image saved to a file, its path to `reply`.
    pub fn image_file(&self, reply: Reply) {
        self.port.image_file(reply);
    }
}

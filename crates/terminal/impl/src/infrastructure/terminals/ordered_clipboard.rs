//! The clipboard as every terminal's feeder writes and reads it: the
//! [`Clipboard`] port and the turns of the texts given it, one for all the
//! terminals. A text's turn is checked and the text given to the port under
//! one lock, so no other comes between the two. It decides nothing: which
//! text goes on the clipboard is the turns' ([`Turns`]).

use std::sync::{Arc, Mutex};

use crate::domain::clipboard::{Clipboard, Reply, Turn, Turns};
use crate::infrastructure::render_loop::lock;

pub(super) struct OrderedClipboard {
    port: Arc<dyn Clipboard>,
    turns: Mutex<Turns>,
}

impl OrderedClipboard {
    /// `port`, with no text given to it yet.
    pub fn over(port: Arc<dyn Clipboard>) -> OrderedClipboard {
        OrderedClipboard {
            port,
            turns: Mutex::default(),
        }
    }

    /// The turn of a text asked for now.
    pub fn turn(&self) -> Turn {
        lock(&self.turns).next()
    }

    /// `text`, asked for at `turn`, goes on the clipboard, unless one asked
    /// for after it did; whether it was given to the port.
    pub fn write(&self, turn: Turn, text: String) -> bool {
        let mut turns = lock(&self.turns);
        let written = turns.write(turn);
        if written {
            self.port.write(text);
        }
        written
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

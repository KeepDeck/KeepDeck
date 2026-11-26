//! The tasks' one channel to the page (§7 `tasks_subscribe`): every board's
//! publisher and the store's send through it to the page that subscribed
//! last. A page subscribing anew begins a new epoch, which every publisher
//! follows: each tells it all over — its board whole, the store as it is.

use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use super::publisher::Published;
use crate::infrastructure::base::lock;

/// The page's end of the tasks' channel: the app's, over its window's. It
/// neither waits nor fails — a page gone drops what it is sent.
pub trait Channel: Send + Sync {
    fn send(&self, message: Published);
}

/// The channel the tasks publish on, to whichever page listens now.
pub struct Hub {
    channel: Mutex<Option<Arc<dyn Channel>>>,
    /// The subscriptions, counted.
    epoch: watch::Sender<u64>,
}

impl Default for Hub {
    fn default() -> Hub {
        Hub { channel: Mutex::new(None), epoch: watch::Sender::new(0) }
    }
}

impl Hub {
    /// `channel` is the page's from now: swapped in, and then the epoch
    /// moved on, under one lock — so whatever a publisher sends for the new
    /// epoch reaches the new page, never the old one.
    pub fn subscribe(&self, channel: Arc<dyn Channel>) {
        let mut current = lock(&self.channel);
        *current = Some(channel);
        self.epoch.send_modify(|epoch| *epoch += 1);
    }

    /// `message` to the page subscribed now, read at the moment it is sent;
    /// dropped while none is. Sending neither waits nor fails, so a board's
    /// life ends whether or not a page hears it. Messages reach a page in the
    /// order their sends returned, whichever task made them: one life's last
    /// comes before the next life's first.
    pub fn send(&self, message: Published) {
        let channel = lock(&self.channel).clone();
        if let Some(channel) = channel {
            channel.send(message);
        }
    }

    /// The subscriptions: the latest, then each new one.
    pub fn epoch(&self) -> watch::Receiver<u64> {
        self.epoch.subscribe()
    }
}

#[cfg(test)]
mod tests;

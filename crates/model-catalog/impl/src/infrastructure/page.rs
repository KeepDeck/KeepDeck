//! The page's end: one page at a time, asked for the reads. A page gone is no
//! failure: the next one subscribes anew.

use std::sync::{Arc, Mutex, PoisonError};

use super::wire::ReadAsk;

pub trait Page: Send + Sync + 'static {
    fn send(&self, ask: ReadAsk);
}

#[derive(Default)]
pub struct Pages(Mutex<Option<Arc<dyn Page>>>);

impl Pages {
    pub fn subscribe(&self, page: Arc<dyn Page>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(page);
    }

    /// Ask the page for a read. False when there is none.
    pub fn ask(&self, ask: ReadAsk) -> bool {
        let page = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        page.as_ref().map(|page| page.send(ask)).is_some()
    }
}

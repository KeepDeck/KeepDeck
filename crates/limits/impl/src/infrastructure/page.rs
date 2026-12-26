//! The page's end: one page at a time, and what it is told in the order it
//! was said. A page gone is no failure: the next one subscribes anew.

use std::sync::{Arc, Mutex, PoisonError};

use super::wire::{LimitsTold, StandingForm};

pub trait Page: Send + Sync + 'static {
    fn send(&self, told: LimitsTold);
}

#[derive(Default)]
pub struct Told(Mutex<Held>);

#[derive(Default)]
struct Held {
    standing: Option<StandingForm>,
    page: Option<Arc<dyn Page>>,
}

impl Told {
    /// The page from now on, told how all stands. Under the lock every
    /// message is sent under, so it hears nothing older after it.
    pub fn subscribe(&self, page: Arc<dyn Page>) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        page.send(LimitsTold::Standing { standing: held.standing.clone() });
        held.page = Some(page);
    }

    pub fn standing(&self, standing: StandingForm) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(page) = &held.page {
            page.send(LimitsTold::Standing { standing: Some(standing.clone()) });
        }
        held.standing = Some(standing);
    }

    /// Ask the page for something. False when there is none.
    pub fn ask(&self, told: LimitsTold) -> bool {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.page.as_ref().map(|page| page.send(told)).is_some()
    }
}

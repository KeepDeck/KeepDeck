//! The catalog told to the page: the snapshot of every state of the machine
//! that changes it — never one equal to the last told, since the state moves
//! on every ask while the catalog does not — and the last one to a page
//! that subscribes, so a page that came late, or came again, holds it at
//! once.

use std::sync::{Arc, Mutex, PoisonError};

use keepdeck_fsm_runtime::At;
use tokio::sync::watch;

use crate::domain::machine::{RoleCatalog, State};

/// Where the catalog is told: the page's end of a channel. A page gone is
/// no failure — the next one subscribes anew.
pub trait CatalogSink: Send + Sync + 'static {
    fn send(&self, catalog: RoleCatalog);
}

/// The catalog last told, and the page it is told to.
#[derive(Default)]
pub struct Told {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    last: Option<RoleCatalog>,
    page: Option<Arc<dyn CatalogSink>>,
}

impl Told {
    /// The page from now on, told the catalog as it stands if it stands yet.
    /// One page at a time: a new one takes the old one's place.
    pub fn subscribe(&self, page: Arc<dyn CatalogSink>) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(last) = &held.last {
            page.send(last.clone());
        }
        held.page = Some(page);
    }

    /// `catalog`, told the page unless it was the last told. Under the same
    /// lock as a subscribe, so no page is told an older catalog after a
    /// newer.
    fn tell(&self, catalog: RoleCatalog) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if held.last.as_ref() == Some(&catalog) {
            return;
        }
        if let Some(page) = &held.page {
            page.send(catalog.clone());
        }
        held.last = Some(catalog);
    }
}

/// Tell `told` the catalog of each state `states` publishes, until the
/// machine is gone.
pub async fn publish(mut states: watch::Receiver<At<State>>, told: Arc<Told>) {
    loop {
        // Taken under the borrow, told outside it: the machine publishes its
        // next state meanwhile.
        let snapshot = states.borrow_and_update().value.snapshot();
        if let Some(snapshot) = snapshot {
            told.tell(snapshot);
        }
        if states.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::catalog::Problem;

    #[derive(Default)]
    struct Page(Mutex<Vec<RoleCatalog>>);

    impl CatalogSink for Page {
        fn send(&self, catalog: RoleCatalog) {
            self.0.lock().unwrap().push(catalog);
        }
    }

    fn catalog(problems: Vec<Problem>) -> RoleCatalog {
        RoleCatalog { roles: Vec::new(), problems, writable: true, rebrief: None }
    }

    #[test]
    fn a_page_hears_each_catalog_once_and_never_one_equal_to_the_last() {
        let told = Told::default();
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        told.tell(catalog(vec![]));
        told.tell(catalog(vec![]));
        told.tell(catalog(vec![Problem::NotReadBack]));
        assert_eq!(*page.0.lock().unwrap(), [catalog(vec![]), catalog(vec![Problem::NotReadBack])]);
    }

    #[test]
    fn a_page_that_subscribes_late_is_told_the_catalog_as_it_stands_and_takes_the_old_page_s_place() {
        let told = Told::default();
        let first = Arc::new(Page::default());
        told.subscribe(Arc::clone(&first) as Arc<dyn CatalogSink>);
        told.tell(catalog(vec![]));
        let second = Arc::new(Page::default());
        told.subscribe(Arc::clone(&second) as Arc<dyn CatalogSink>);
        told.tell(catalog(vec![Problem::NotReadBack]));
        assert_eq!(*first.0.lock().unwrap(), [catalog(vec![])]);
        assert_eq!(*second.0.lock().unwrap(), [catalog(vec![]), catalog(vec![Problem::NotReadBack])]);
    }

    #[test]
    fn a_page_that_subscribes_before_the_folder_is_read_is_told_nothing_yet() {
        let told = Told::default();
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        assert!(page.0.lock().unwrap().is_empty());
    }
}

//! The catalog told to the page: the snapshot of every state of the machine
//! that changes it — never one equal to the last told, since the state moves
//! on every ask while the catalog does not — and the last one to a page
//! that subscribes, so a page that came late, or came again, holds it at
//! once. The order is the channel's to keep: Tauri numbers each message and
//! the page's end hands them over in that order, a large one fetched apart
//! included.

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

    fn told_nothing(&self) -> bool {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).last.is_none()
    }
}

/// When the publisher ends having told the page nothing — however it ends:
/// its machine gone before it read the folder, or a snapshot that broke and
/// took the publisher with it — the page is told the catalog of one that
/// stopped. Every reader of roles waits for a first catalog: never nothing.
struct NothingTold(Arc<Told>);

impl Drop for NothingTold {
    fn drop(&mut self) {
        if self.0.told_nothing() {
            log::error!("roles: the catalog stopped before it told the page a catalog; running on the built-in roles, writing nothing");
            self.0.tell(RoleCatalog::stopped());
        }
    }
}

/// Tell `told` the catalog of each state `states` publishes, until the
/// machine is gone.
pub async fn publish(mut states: watch::Receiver<At<State>>, told: Arc<Told>) {
    let _stopped = NothingTold(Arc::clone(&told));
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

    impl Page {
        fn catalogs(&self) -> Vec<RoleCatalog> {
            self.0.lock().unwrap().clone()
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
        assert_eq!(page.catalogs(), [catalog(vec![]), catalog(vec![Problem::NotReadBack])]);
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
        assert_eq!(first.catalogs(), [catalog(vec![])]);
        assert_eq!(second.catalogs(), [catalog(vec![]), catalog(vec![Problem::NotReadBack])]);
    }

    #[test]
    fn a_publisher_that_breaks_before_it_told_anything_leaves_the_page_a_catalog_all_the_same() {
        // A snapshot that panics takes the publisher's task with it, the
        // machine alive: what ends the task is an unwind, not the loop.
        let told = Arc::new(Told::default());
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        let broke = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _stopped = NothingTold(Arc::clone(&told));
            panic!("a snapshot broke");
        }));
        assert!(broke.is_err());
        assert_eq!(page.catalogs(), [RoleCatalog::stopped()]);
    }

    fn state(folder: crate::domain::machine::Folder) -> State {
        State { folder, ..State::default() }
    }

    #[tokio::test]
    async fn a_machine_gone_before_it_read_the_folder_leaves_the_page_a_catalog_all_the_same() {
        let told = Arc::new(Told::default());
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        let (machine, states) = watch::channel(At { version: 0, value: State::default() });
        drop(machine);
        publish(states, Arc::clone(&told)).await;
        assert_eq!(page.catalogs(), [RoleCatalog::stopped()]);
    }

    #[tokio::test]
    async fn a_machine_gone_after_its_catalog_was_told_leaves_that_catalog() {
        let told = Arc::new(Told::default());
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        let unreadable = state(crate::domain::machine::Folder::Unreadable { fault: crate::domain::file::FolderFault::NoAnswer });
        let (machine, states) = watch::channel(At { version: 0, value: unreadable.clone() });
        drop(machine);
        publish(states, Arc::clone(&told)).await;
        assert_eq!(page.catalogs(), [unreadable.snapshot().unwrap()]);
    }

    #[test]
    fn a_page_that_subscribes_before_the_folder_is_read_is_told_nothing_yet() {
        let told = Told::default();
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        assert!(page.0.lock().unwrap().is_empty());
    }
}

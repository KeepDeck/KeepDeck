//! The catalog told to the page: the snapshot of every state of the machine
//! that changes it — never one equal to the last told, since the state moves
//! on every ask while the catalog does not — and the last one to a page
//! that subscribes, so a page that came late, or came again, holds it at
//! once. Each is numbered, higher than the one before: a channel need not
//! deliver in the order it was handed (a large message travels apart), and
//! the page holds the highest it was told.

use std::sync::{Arc, Mutex, PoisonError};

use keepdeck_fsm_runtime::At;
use serde::Serialize;
use tokio::sync::watch;
use ts_rs::TS;

use crate::domain::machine::{RoleCatalog, State};

/// A catalog as the page is told it: numbered, so a page that holds a higher
/// one keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "roles/")]
pub struct CatalogTold {
    #[ts(type = "number")]
    pub version: u64,
    pub catalog: RoleCatalog,
}

/// Where the catalog is told: the page's end of a channel. A page gone is
/// no failure — the next one subscribes anew.
pub trait CatalogSink: Send + Sync + 'static {
    fn send(&self, told: CatalogTold);
}

/// The catalog last told, and the page it is told to.
#[derive(Default)]
pub struct Told {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    last: Option<CatalogTold>,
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

    /// `catalog`, told the page under the next number unless it was the last
    /// told. Under the same lock as a subscribe, so the numbers rise in the
    /// order the page is handed them.
    fn tell(&self, catalog: RoleCatalog) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if held.last.as_ref().is_some_and(|last| last.catalog == catalog) {
            return;
        }
        let told = CatalogTold { version: held.last.as_ref().map_or(1, |last| last.version + 1), catalog };
        if let Some(page) = &held.page {
            page.send(told.clone());
        }
        held.last = Some(told);
    }

    fn told_nothing(&self) -> bool {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).last.is_none()
    }
}

/// Tell `told` the catalog of each state `states` publishes, until the
/// machine is gone. Every reader of roles waits for a first catalog, so a
/// machine gone before it read the folder — broken, since nothing else ends
/// it — leaves the page the catalog of one that stopped: never nothing.
pub async fn publish(mut states: watch::Receiver<At<State>>, told: Arc<Told>) {
    loop {
        // Taken under the borrow, told outside it: the machine publishes its
        // next state meanwhile.
        let snapshot = states.borrow_and_update().value.snapshot();
        if let Some(snapshot) = snapshot {
            told.tell(snapshot);
        }
        if states.changed().await.is_err() {
            break;
        }
    }
    if told.told_nothing() {
        log::error!("roles: the catalog stopped before it read its folder; running on the built-in roles, writing nothing");
        told.tell(RoleCatalog::stopped());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::catalog::Problem;

    #[derive(Default)]
    struct Page(Mutex<Vec<CatalogTold>>);

    impl CatalogSink for Page {
        fn send(&self, told: CatalogTold) {
            self.0.lock().unwrap().push(told);
        }
    }

    impl Page {
        fn catalogs(&self) -> Vec<RoleCatalog> {
            self.0.lock().unwrap().iter().map(|told| told.catalog.clone()).collect()
        }

        fn versions(&self) -> Vec<u64> {
            self.0.lock().unwrap().iter().map(|told| told.version).collect()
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
    fn each_catalog_told_is_numbered_above_the_one_before() {
        let told = Told::default();
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        told.tell(catalog(vec![]));
        told.tell(catalog(vec![]));
        told.tell(catalog(vec![Problem::NotReadBack]));
        told.tell(catalog(vec![]));
        assert_eq!(page.versions(), [1, 2, 3]);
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
        assert_eq!(second.versions(), [1, 2], "the catalog as it stands keeps its number");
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

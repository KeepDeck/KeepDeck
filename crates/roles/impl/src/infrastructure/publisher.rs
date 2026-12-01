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
    /// The page is told no more: it holds the catalog said stopped.
    stopped: bool,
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

    /// The page told the catalog can tell it no more: what it was told last,
    /// said stopped. Stopped from here on, whether or not the page's end
    /// took the word: no change is asked past it.
    fn stop(&self) {
        let last = {
            let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            held.stopped = true;
            held.last.clone()
        };
        self.tell(RoleCatalog::stopped(last));
    }

    /// The page is told the catalog no more — it was told it stopped, its
    /// changes NOT saved this session — so no change is asked any more: one
    /// made now would move the doors ahead of the catalog the page holds.
    pub(super) fn stopped(&self) -> bool {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).stopped
    }
}

/// How the publisher ends. The page is told the catalog stopped unless the
/// app is going — the publisher dropped where it waits, a catalog told:
/// - its machine gone, the catalog told or not (every reader of roles waits
///   for a first catalog: never nothing; and a page holding the last one
///   would take changes nothing answers);
/// - a snapshot that broke and took the publisher with it while the machine
///   lived (the page would hold its last catalog and take changes it would
///   never show);
/// - dropped before a first catalog.
struct Ending {
    told: Arc<Told>,
    /// The publisher saw its machine's states end.
    machine_gone: bool,
}

impl Drop for Ending {
    fn drop(&mut self) {
        let broke = std::thread::panicking();
        let why = match (broke, self.machine_gone) {
            (true, _) => "its publisher broke",
            (false, true) => "its machine is gone",
            (false, false) if self.told.told_nothing() => "before its first catalog",
            (false, false) => return,
        };
        log::error!("roles: the catalog stopped telling the page ({why}); the roles shown are the last it told, and nothing more is written");
        // A page that broke the publisher by its own send must not end the
        // process from this drop, mid-unwind.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.told.stop()));
    }
}

/// Tell `told` the catalog of each state `states` publishes, until the
/// machine is gone.
pub async fn publish(mut states: watch::Receiver<At<State>>, told: Arc<Told>) {
    let mut ending = Ending { told: Arc::clone(&told), machine_gone: false };
    loop {
        // Taken under the borrow, told outside it: the machine publishes its
        // next state meanwhile.
        let snapshot = states.borrow_and_update().value.snapshot();
        if let Some(snapshot) = snapshot {
            told.tell(snapshot);
        }
        if states.changed().await.is_err() {
            ending.machine_gone = true;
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
        RoleCatalog::of(Vec::new(), problems, true, false)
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
            let _ending = Ending { told: Arc::clone(&told), machine_gone: false };
            panic!("a snapshot broke");
        }));
        assert!(broke.is_err());
        assert_eq!(page.catalogs(), [RoleCatalog::stopped(None)]);
        assert!(told.stopped());
    }

    #[test]
    fn a_publisher_that_breaks_after_its_catalog_leaves_the_page_that_catalog_said_stopped() {
        // The machine lives on and would take changes the page could never
        // be shown; the page keeps the roles its readers hold, and asks none.
        let told = Arc::new(Told::default());
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        let broke = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ending = Ending { told: Arc::clone(&told), machine_gone: false };
            told.tell(catalog(vec![]));
            panic!("a snapshot broke");
        }));
        assert!(broke.is_err());
        assert_eq!(page.catalogs(), [catalog(vec![]), RoleCatalog::stopped(Some(catalog(vec![])))]);
        assert!(told.stopped(), "no change is asked past it");
    }

    #[test]
    fn a_page_that_broke_on_the_stopped_word_leaves_the_catalog_stopped_all_the_same() {
        // The page's own end panicked, so the word never reached it: what
        // matters to an ask is that the page is told no more.
        struct Broken;
        impl CatalogSink for Broken {
            fn send(&self, _: RoleCatalog) {
                panic!("the page's end broke");
            }
        }
        let told = Arc::new(Told::default());
        told.subscribe(Arc::new(Broken));
        let ending = Ending { told: Arc::clone(&told), machine_gone: true };
        drop(ending);
        assert!(told.stopped());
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
        assert_eq!(page.catalogs(), [RoleCatalog::stopped(None)]);
    }

    #[tokio::test]
    async fn a_machine_gone_after_its_catalog_was_told_leaves_that_catalog_said_stopped() {
        // A machine that broke mid-run answers no change any more: the page
        // keeps the roles it holds, and asks none.
        let told = Arc::new(Told::default());
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        let unreadable = state(crate::domain::machine::Folder::Unreadable { fault: crate::domain::file::FolderFault::NoAnswer });
        let last = unreadable.snapshot().unwrap();
        let (machine, states) = watch::channel(At { version: 0, value: unreadable });
        drop(machine);
        publish(states, Arc::clone(&told)).await;
        assert_eq!(page.catalogs(), [last.clone(), RoleCatalog::stopped(Some(last))]);
    }

    #[tokio::test]
    async fn a_publisher_dropped_where_it_waits_with_a_catalog_told_says_nothing_more() {
        // The app going: the runtime drops the publisher mid-wait.
        let told = Arc::new(Told::default());
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        let unreadable = state(crate::domain::machine::Folder::Unreadable { fault: crate::domain::file::FolderFault::NoAnswer });
        let last = unreadable.snapshot().unwrap();
        let (_machine, states) = watch::channel(At { version: 0, value: unreadable });
        let publishing = tokio::spawn(publish(states, Arc::clone(&told)));
        tokio::task::yield_now().await;
        while page.catalogs().is_empty() {
            tokio::task::yield_now().await;
        }
        publishing.abort();
        let _ = publishing.await;
        assert_eq!(page.catalogs(), [last]);
        assert!(!told.stopped(), "the app going stops nothing it would answer");
    }

    #[test]
    fn a_page_that_subscribes_before_the_folder_is_read_is_told_nothing_yet() {
        let told = Told::default();
        let page = Arc::new(Page::default());
        told.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
        assert!(page.0.lock().unwrap().is_empty());
    }
}

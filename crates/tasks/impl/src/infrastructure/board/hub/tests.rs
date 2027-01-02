//! The one channel: to whichever page subscribed last, a new epoch with
//! each — and the epoch moves on only once the new page is in place.

use std::sync::Mutex;

use super::*;

/// Keeps what it is sent, and the epoch it saw the hub at when it was.
struct Page {
    hub: std::sync::Weak<Hub>,
    heard: Mutex<Vec<(u64, Published)>>,
}

impl Channel for Page {
    fn send(&self, message: Published) {
        let epoch = self.hub.upgrade().map_or(0, |hub| *hub.epoch().borrow());
        self.heard.lock().unwrap().push((epoch, message));
    }
}

fn gone(life: u64) -> Published {
    Published::Gone { project: "ws-1".into(), life }
}

#[test]
fn the_epoch_moves_on_only_once_the_new_page_is_in_place() {
    let hub = Arc::new(Hub::default());
    let page = Arc::new(Page { hub: Arc::downgrade(&hub), heard: Mutex::new(Vec::new()) });
    let mut epoch = hub.epoch();
    epoch.mark_unchanged();
    // A send in flight holds the channel: the page cannot be put in place.
    let held = lock(&hub.channel);
    let subscribing = std::thread::spawn({
        let hub = Arc::clone(&hub);
        move || hub.subscribe(page)
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!epoch.has_changed().unwrap(), "a publisher woken now would send to the old page");
    drop(held);
    subscribing.join().unwrap();
    assert!(epoch.has_changed().unwrap());
}

#[test]
fn what_is_sent_goes_to_the_page_subscribed_now_and_with_none_nowhere() {
    let hub = Arc::new(Hub::default());
    hub.send(gone(1));
    let page = |hub: &Arc<Hub>| Arc::new(Page { hub: Arc::downgrade(hub), heard: Mutex::new(Vec::new()) });
    let (first, second) = (page(&hub), page(&hub));
    let mut epoch = hub.epoch();
    hub.subscribe(first.clone());
    assert!(epoch.has_changed().unwrap(), "a page subscribing is a new epoch");
    epoch.mark_unchanged();
    hub.send(gone(2));
    hub.subscribe(second.clone());
    assert!(epoch.has_changed().unwrap());
    hub.send(gone(3));
    assert_eq!(*first.heard.lock().unwrap(), [(1, gone(2))], "nothing before it, nothing after the next");
    assert_eq!(*second.heard.lock().unwrap(), [(2, gone(3))], "what is sent once the epoch moved on reaches the new page");
}

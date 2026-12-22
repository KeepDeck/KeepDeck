use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::Message;
use objc2_foundation::NSString;
use objc2_user_notifications::{UNNotificationDismissActionIdentifier, UNNotificationRequest};

use super::*;
use crate::domain::Banner;

define_class!(
    /// A banner shown: macOS alone makes one, so its request is its own here.
    #[unsafe(super(UNNotification, NSObject))]
    #[thread_kind = AnyThread]
    #[name = "KeepDeckBannersTestNotification"]
    #[ivars = Retained<UNNotificationRequest>]
    struct Shown;

    impl Shown {
        #[unsafe(method_id(request))]
        fn request(&self) -> Retained<UNNotificationRequest> {
            self.ivars().clone()
        }
    }
);

define_class!(
    /// The person's answer to a banner, which macOS alone makes too.
    #[unsafe(super(UNNotificationResponse, NSObject))]
    #[thread_kind = AnyThread]
    #[name = "KeepDeckBannersTestResponse"]
    #[ivars = (Retained<NSString>, Retained<Shown>)]
    struct Answered;

    impl Answered {
        #[unsafe(method_id(actionIdentifier))]
        fn action(&self) -> Retained<NSString> {
            self.ivars().0.clone()
        }

        #[unsafe(method_id(notification))]
        fn notification(&self) -> Retained<UNNotification> {
            self.ivars().1.clone().into_super()
        }
    }
);

fn shown(id: &str) -> Retained<Shown> {
    let banner = Banner { id: id.into(), title: "Review".into(), body: None, tag: None };
    let this = Shown::alloc().set_ivars(super::super::request(&banner));
    // SAFETY: NSObject's init, which the class inherits.
    unsafe { msg_send![super(this), init] }
}

/// `listener` told, as macOS tells it, that the person answered the banner
/// `id` by `action`; and how many times it said that was dealt with.
fn answer(listener: &Listener, id: &str, action: &NSString) -> u32 {
    let this = Answered::alloc().set_ivars((action.retain(), shown(id)));
    // SAFETY: NSObject's init, which the class inherits.
    let response: Retained<Answered> = unsafe { msg_send![super(this), init] };
    let times = Rc::new(Cell::new(0));
    let counted = Rc::clone(&times);
    let done = RcBlock::new(move || counted.set(counted.get() + 1));
    let center: Option<&UNUserNotificationCenter> = None;
    // SAFETY: the delegate's own method, which takes a center or none.
    unsafe {
        let _: () = msg_send![
            listener,
            userNotificationCenter: center,
            didReceiveNotificationResponse: &*response,
            withCompletionHandler: &*done,
        ];
    }
    times.get()
}

#[test]
fn a_banner_opened_is_told_by_its_id_and_one_put_away_is_not() {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&heard);
    let listener = Listener::new(Box::new(move |id| hears.lock().expect("whole").push(id)));
    // SAFETY: the framework's constants, set before any code runs.
    let (open, put_away) = unsafe { (UNNotificationDefaultActionIdentifier, UNNotificationDismissActionIdentifier) };
    assert_eq!(answer(&listener, "b-2", open), 1);
    assert_eq!(answer(&listener, "b-3", put_away), 1, "macOS hears that it was dealt with all the same");
    assert_eq!(answer(&listener, "b-1", open), 1);
    assert_eq!(*heard.lock().expect("whole"), ["b-2", "b-1"]);
}

#[test]
fn a_panic_in_what_hears_it_stays_here_and_macos_still_hears_it_was_dealt_with() {
    let listener = Listener::new(Box::new(|_| panic!("in what hears a banner opened")));
    // SAFETY: the framework's constant, set before any code runs.
    let open = unsafe { UNNotificationDefaultActionIdentifier };
    assert_eq!(answer(&listener, "b-1", open), 1);
}

#[test]
fn a_banner_sent_with_the_app_in_front_is_shown_and_listed() {
    let listener = Listener::new(Box::new(|_| {}));
    let told = Rc::new(Cell::new(None));
    let hears = Rc::clone(&told);
    let show = RcBlock::new(move |how: UNNotificationPresentationOptions| hears.set(Some(how)));
    let center: Option<&UNUserNotificationCenter> = None;
    // SAFETY: the delegate's own method, which takes a center or none.
    unsafe {
        let _: () = msg_send![
            &*listener,
            userNotificationCenter: center,
            willPresentNotification: &*shown("b-1"),
            withCompletionHandler: &*show,
        ];
    }
    assert_eq!(
        told.get(),
        Some(UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List)
    );
}

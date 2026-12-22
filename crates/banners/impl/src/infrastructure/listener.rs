//! What the notification center tells the app: that a banner is about to show
//! while the app is in front, and that the person answered one.

use block2::DynBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::NSObjectProtocol;
use objc2_user_notifications::{
    UNNotification, UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use super::never_panicking;

/// Told the id of each banner the person opens.
pub type OnOpen = Box<dyn Fn(String) + Send + Sync>;

define_class!(
    /// The center's delegate. It hands on the id of a banner opened and knows
    /// nothing of the app. The center is taken as an option: neither method
    /// reads it.
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[name = "KeepDeckBannersListener"]
    #[ivars = OnOpen]
    pub(super) struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl UNUserNotificationCenterDelegate for Listener {
        /// With the app in front macOS shows a banner only if told to. Which
        /// ones are sent then is the page's to decide, before they are.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: Option<&UNUserNotificationCenter>,
            _notification: &UNNotification,
            show: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            show.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
        }

        /// A banner is opened by its default action alone; one put away is
        /// not. macOS waits to be told that the answer was dealt with.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: Option<&UNUserNotificationCenter>,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            never_panicking(|| {
                // SAFETY: the framework's constant, set before any code runs.
                let opened = unsafe { UNNotificationDefaultActionIdentifier };
                if &*response.actionIdentifier() == opened {
                    (self.ivars())(response.notification().request().identifier().to_string());
                }
            });
            done.call(());
        }
    }
);

impl Listener {
    pub(super) fn new(on_open: OnOpen) -> Retained<Listener> {
        let this: Allocated<Listener> = Listener::alloc();
        let this = this.set_ivars(on_open);
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(test)]
mod tests;

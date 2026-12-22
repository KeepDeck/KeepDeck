//! Banners through NSUserNotificationCenter: sent, and heard when opened.
//! Nothing here waits or polls — the center calls its delegate.

use std::cell::OnceCell;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, NSObject, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker};
use objc2_foundation::{
    NSBundle, NSObjectProtocol, NSString, NSUserNotification, NSUserNotificationCenter,
    NSUserNotificationCenterDelegate,
};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::OPENED_EVENT;
use crate::window_frame::MAIN;

/// Why a banner is not ours to send. Each holds for the whole run.
#[derive(Debug, PartialEq, Eq)]
enum NotOurs {
    /// Off the main thread, where the delegate lives.
    OffMain,
    /// A dev build: no bundle to post as (the plugin posts as Terminal).
    Dev,
    /// The process has no bundle identifier: macOS shows it no banner.
    NoIdentity,
    /// This macOS has no such interface.
    NoInterface,
    /// It has, and gives this process no center.
    NoCenter,
}

thread_local! {
    /// The center's delegate, for the life of the process: the center does
    /// not retain it. On the main thread alone.
    static LISTENER: OnceCell<Retained<Listener>> = const { OnceCell::new() };
}

/// Send a banner, or say it is not ours to.
pub(super) fn show<R: Runtime>(app: &AppHandle<R>, id: &str, title: &str, body: Option<&str>) -> bool {
    let center = match ours(MainThreadMarker::new().is_some(), tauri::is_dev(), identified, has_interface, center) {
        Ok(center) => center,
        Err(why) => {
            log::debug!("banners: left to the plugin: {why:?}");
            return false;
        }
    };
    LISTENER.with(|kept| {
        let listener = kept.get_or_init(|| {
            let app = app.clone();
            Listener::new(Box::new(move |id| opened(&app, id)))
        });
        // At every send: the plugin's sender takes the delegate for its own
        // when it sends, and it does once a call of ours failed.
        // SAFETY: the listener is kept for the life of the process.
        unsafe { center.setDelegate(Some(ProtocolObject::from_ref(&**listener))) };
    });
    center.deliverNotification(&banner(id, title, body));
    true
}

/// The center to send by, asked for only once the rest allows it.
fn ours<C>(
    on_main: bool,
    dev: bool,
    identified: impl FnOnce() -> bool,
    has_interface: impl FnOnce() -> bool,
    center: impl FnOnce() -> Option<C>,
) -> Result<C, NotOurs> {
    if !on_main {
        return Err(NotOurs::OffMain);
    }
    if dev {
        return Err(NotOurs::Dev);
    }
    if !identified() {
        return Err(NotOurs::NoIdentity);
    }
    if !has_interface() {
        return Err(NotOurs::NoInterface);
    }
    center().ok_or(NotOurs::NoCenter)
}

fn identified() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

fn has_interface() -> bool {
    [c"NSUserNotificationCenter", c"NSUserNotification"].into_iter().all(|name| AnyClass::get(name).is_some())
}

/// Asked as an option: the generated call panics on nil.
fn center() -> Option<Retained<NSUserNotificationCenter>> {
    let class = AnyClass::get(c"NSUserNotificationCenter")?;
    // SAFETY: the class's own accessor, which takes nothing and answers its
    // one instance or nil.
    unsafe { msg_send![class, defaultUserNotificationCenter] }
}

fn banner(id: &str, title: &str, body: Option<&str>) -> Retained<NSUserNotification> {
    let banner = NSUserNotification::new();
    banner.setIdentifier(Some(&NSString::from_str(id)));
    banner.setTitle(Some(&NSString::from_str(title)));
    banner.setInformativeText(body.map(NSString::from_str).as_deref());
    banner.setHasActionButton(false);
    banner
}

/// The person opened the banner `id`: the window comes to them, and the page
/// hears which — also when the window did not come.
fn opened<R: Runtime>(app: &AppHandle<R>, id: String) {
    if let Some(window) = app.get_webview_window(MAIN) {
        // In this order: a window minimized or hidden takes no focus.
        for (step, done) in [("restore", window.unminimize()), ("show", window.show()), ("focus", window.set_focus())] {
            if let Err(error) = done {
                log::warn!("banners: could not {step} the window: {error}");
            }
        }
    }
    if let Err(error) = app.emit(OPENED_EVENT, id) {
        log::warn!("banners: could not tell the page of a banner opened: {error}");
    }
}

define_class!(
    /// What the center tells of a banner opened. It hands the banner's id on
    /// and knows nothing of the app. Called from Objective-C: nothing in it
    /// may panic.
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[name = "KeepDeckBannerListener"]
    #[ivars = Box<dyn Fn(String)>]
    struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl NSUserNotificationCenterDelegate for Listener {
        /// The banner goes from Notification Center: it was answered. One
        /// with no id is none of ours.
        #[unsafe(method(userNotificationCenter:didActivateNotification:))]
        fn did_activate(&self, center: Option<&NSUserNotificationCenter>, banner: &NSUserNotification) {
            if let Some(center) = center {
                center.removeDeliveredNotification(banner);
            }
            if let Some(id) = banner.identifier() {
                (self.ivars())(id.to_string());
            }
        }
    }
);

impl Listener {
    fn new(opened: Box<dyn Fn(String)>) -> Retained<Listener> {
        let this: Allocated<Listener> = Listener::alloc();
        let this = this.set_ivars(opened);
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// No test asks for the center: nothing is shown, and macOS is asked nothing.
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn a_banner_is_ours_only_with_all_it_needs_and_the_center_is_asked_for_last() {
        let unasked = || -> Option<()> { panic!("the center was asked for") };
        assert_eq!(ours(false, false, || true, || true, unasked), Err(NotOurs::OffMain));
        assert_eq!(ours(true, true, || true, || true, unasked), Err(NotOurs::Dev));
        assert_eq!(ours(true, false, || false, || true, unasked), Err(NotOurs::NoIdentity));
        assert_eq!(ours(true, false, || true, || false, unasked), Err(NotOurs::NoInterface));
        assert_eq!(ours(true, false, || true, || true, || None::<()>), Err(NotOurs::NoCenter));
        assert_eq!(ours(true, false, || true, || true, || Some("the center")), Ok("the center"));
    }

    #[test]
    fn a_banner_says_its_title_and_text_under_its_id_with_no_button() {
        let whole = banner("b-1", "Review", Some("task-7 waits"));
        let said = |text: Option<Retained<NSString>>| text.map(|text| text.to_string());
        assert_eq!(said(whole.identifier()).as_deref(), Some("b-1"));
        assert_eq!(said(whole.title()).as_deref(), Some("Review"));
        assert_eq!(said(whole.informativeText()).as_deref(), Some("task-7 waits"));
        assert!(!whole.hasActionButton());
        assert_eq!(said(banner("b-2", "Review", None).informativeText()), None);
    }

    /// Told as the center tells it, through Objective-C, by no center.
    fn open(listener: &Listener, banner: &NSUserNotification) {
        let center: Option<&NSUserNotificationCenter> = None;
        // SAFETY: the delegate's own method, which takes a center or none.
        unsafe { msg_send![listener, userNotificationCenter: center, didActivateNotification: banner] }
    }

    #[test]
    fn each_banner_opened_is_told_by_its_own_id_and_one_with_none_is_not() {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = Rc::clone(&heard);
        let listener = Listener::new(Box::new(move |id| hears.borrow_mut().push(id)));
        open(&listener, &banner("b-2", "Second", None));
        open(&listener, &NSUserNotification::new());
        open(&listener, &banner("b-1", "First", None));
        assert_eq!(*heard.borrow(), ["b-2", "b-1"]);
    }
}

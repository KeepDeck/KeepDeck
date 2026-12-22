//! macOS's notification center behind the domain's [`Center`]: got once for
//! the process ([`first_call`]), asked for the permission by one request at a
//! time ([`question`]), and heard when a banner is opened ([`listener`]). As
//! the application starts, macOS is made to know it ([`registration`]).

mod first_call;
mod listener;
mod question;
mod registration;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::NonNull;
use std::sync::{mpsc, OnceLock};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2_foundation::{NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotificationRequest,
    UNNotificationSettings, UNUserNotificationCenter,
};

use crate::domain::{send, Added, Answer, Banner, Center, Permission, QUESTION_LIMIT, READ_LIMIT};
use listener::Listener;
pub use listener::OnOpen;
use question::Question;
pub use registration::register;

/// The process's one center, or that it has none, which holds until the next
/// start. A `static`, not a field of whoever asks: after a refusal a second
/// first call would wait for ever.
static CENTER: OnceLock<Option<SystemCenter>> = OnceLock::new();

// Each of these waits for macOS, and may wait for the person: never call one
// on the main thread. `on_open` hears the id of each banner opened, and the
// first caller's, whichever it calls, is kept for the life of the process.

/// Show `banner`, and whether the person was told by it.
pub fn show(banner: &Banner, on_open: OnOpen) -> bool {
    match center(on_open) {
        Some(center) => send(center, banner),
        None => {
            log::info!("banners: not shown: this run has no notification center");
            false
        }
    }
}

/// What macOS allows. The person is asked nothing.
pub fn permission(on_open: OnOpen) -> Permission {
    center(on_open).map_or(Permission::Unavailable, SystemCenter::permission)
}

/// Have macOS ask the person, who wishes it, and what it allows then. It asks
/// once: after an answer this only reads.
pub fn ask_permission(on_open: OnOpen) -> Permission {
    center(on_open).map_or(Permission::Unavailable, |center| {
        center.question.ask_anew(QUESTION_LIMIT, request_permission);
        center.permission()
    })
}

fn center(on_open: OnOpen) -> Option<&'static SystemCenter> {
    let opened = CENTER.get_or_init(|| match first_call::open() {
        Ok(()) => Some(SystemCenter::new(Listener::new(on_open))),
        Err(why) => {
            log::warn!("banners: no notification center until the next start: {why:?}");
            None
        }
    });
    opened.as_ref()
}

/// The center once macOS has given it: after [`first_call::open`] alone.
struct SystemCenter {
    question: Question,
    /// The center holds its delegate weakly.
    _listener: Retained<Listener>,
}

impl SystemCenter {
    fn new(listener: Retained<Listener>) -> SystemCenter {
        UNUserNotificationCenter::currentNotificationCenter()
            .setDelegate(Some(ProtocolObject::from_ref(&*listener)));
        SystemCenter { question: Question::default(), _listener: listener }
    }

    fn permission(&self) -> Permission {
        let (tell, heard) = mpsc::channel();
        let read = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            never_panicking(|| {
                // SAFETY: a completion handler's settings, alive while it runs.
                let settings = unsafe { settings.as_ref() };
                // Nobody hears it past the limit.
                let _ = tell.send(allowed(settings.authorizationStatus()));
            });
        });
        UNUserNotificationCenter::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&read);
        heard.recv_timeout(READ_LIMIT).unwrap_or_else(|_| {
            log::warn!("banners: macOS has not said what it allows");
            Permission::Unavailable
        })
    }
}

impl Center for SystemCenter {
    fn ask(&self, banner: &Banner, limit: Duration) -> Answer {
        let answer = self.question.ask(banner, limit, request_permission);
        if answer != Answer::Allowed {
            log::info!("banners: not shown: {answer:?}");
        }
        answer
    }

    fn add(&self, banner: &Banner, limit: Duration) -> Added {
        let (tell, heard) = mpsc::channel();
        let taken = RcBlock::new(move |error: *mut NSError| {
            never_panicking(|| {
                // Nobody hears it past the limit.
                let _ = tell.send(said(error));
            });
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request(banner), Some(&taken));
        match heard.recv_timeout(limit) {
            Ok(None) => Added::Taken,
            Ok(Some(error)) => {
                log::warn!("banners: macOS refused a banner: {error}");
                Added::Refused
            }
            Err(_) => {
                log::warn!("banners: macOS has not said whether it took a banner");
                Added::Silent
            }
        }
    }
}

/// Ask macOS whether the app may show banners: it asks the person the first
/// time, and answers `question` at once ever after.
fn request_permission(question: Question) {
    let answered = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        never_panicking(|| {
            question.answered(if granted.as_bool() { Answer::Allowed } else { Answer::Denied });
            if let Some(error) = said(error) {
                log::warn!("banners: macOS on the permission: {error}");
            }
        });
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &answered);
}

/// macOS's word for what it allows. It lets the app show banners in every
/// state but these two.
fn allowed(status: UNAuthorizationStatus) -> Permission {
    match status {
        UNAuthorizationStatus::NotDetermined => Permission::NotAsked,
        UNAuthorizationStatus::Denied => Permission::Denied,
        _ => Permission::Allowed,
    }
}

/// `banner` as macOS takes it, to be shown at once.
fn request(banner: &Banner) -> Retained<UNNotificationRequest> {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&banner.title));
    if let Some(body) = &banner.body {
        content.setBody(&NSString::from_str(body));
    }
    UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&banner.id), &content, None)
}

/// What the error macOS hands a completion handler says; none, if it hands
/// none.
fn said(error: *mut NSError) -> Option<String> {
    // SAFETY: a completion handler's error: null, or alive while it runs.
    unsafe { error.as_ref() }.map(|error| format!("{error:?}"))
}

/// Run what macOS called us for: a panic must not unwind into it.
fn never_panicking(called: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(called)).is_err() {
        log::error!("banners: a panic in what macOS called");
    }
}

#[cfg(test)]
mod tests;

//! The first call for the notification center, which macOS may refuse by
//! ending the process: it asserts that it knows the application asking. Asked
//! only by an application, and on a thread of its own, whose assertion handler
//! reports the refusal and never returns.

use std::panic::catch_unwind;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, NSObject, ProtocolObject, Sel};
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{
    ns_string, NSAssertionHandler, NSAssertionHandlerKey, NSBundle, NSInteger, NSString, NSThread,
};
use objc2_user_notifications::UNUserNotificationCenter;

/// Why the process has no center.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NoCenter {
    /// The process is no application with an id: a dev build, a test.
    NotAnApp,
    /// No thread could be started to ask on.
    NoThread,
    /// macOS asserted that it does not know the application.
    Refused,
    /// macOS answered with none.
    Nil,
    /// The call panicked.
    Panicked,
}

/// Get the center for the first time. Once for the process: after a refusal
/// a second call would wait for ever. After a success the center can be asked
/// for anywhere.
pub(super) fn open() -> Result<(), NoCenter> {
    if app_id().is_none() {
        return Err(NoCenter::NotAnApp);
    }
    call()
}

/// The application's id; none if the process is no application.
pub(super) fn app_id() -> Option<Retained<NSString>> {
    let main = NSBundle::mainBundle();
    let kind = main
        .objectForInfoDictionaryKey(ns_string!("CFBundlePackageType"))
        .and_then(|kind| kind.downcast::<NSString>().ok());
    kind.filter(|kind| &**kind == ns_string!("APPL")).and_then(|_| main.bundleIdentifier())
}

/// The call itself, whoever the process is.
pub(super) fn call() -> Result<(), NoCenter> {
    let (tell, heard) = mpsc::channel();
    let refused = tell.clone();
    let asked = move || {
        let answer = catch_unwind(move || {
            stop_at_an_assertion(refused);
            // Asked as an option: the generated call panics on nil.
            // SAFETY: the class's own accessor, which takes nothing and
            // answers its one instance or nil.
            let center: Option<Retained<UNUserNotificationCenter>> =
                unsafe { msg_send![class!(UNUserNotificationCenter), currentNotificationCenter] };
            center.map(|_| ()).ok_or(NoCenter::Nil)
        });
        // Whoever asked waits for it below.
        let _ = tell.send(answer.unwrap_or(Err(NoCenter::Panicked)));
    };
    thread::Builder::new()
        .name("banners-first-call".into())
        .spawn(asked)
        .map_err(|_| NoCenter::NoThread)?;
    heard.recv().unwrap_or(Err(NoCenter::Panicked))
}

/// From now on an assertion that fails on this thread tells `refused` and
/// stops the thread for good, instead of ending the process.
fn stop_at_an_assertion(refused: Sender<Result<(), NoCenter>>) {
    let handler = Stopper::new(refused);
    // SAFETY: the thread's own dictionary, written on it, with what
    // Foundation looks for under this key: an assertion handler.
    unsafe {
        NSThread::currentThread()
            .threadDictionary()
            .setObject_forKey(&handler, ProtocolObject::from_ref(NSAssertionHandlerKey));
    }
}

define_class!(
    /// An assertion handler that never returns: returned from, macOS's call
    /// would go on without what it asserted. Called from Objective-C: nothing
    /// in it may panic. Both of its methods take the values of `description`
    /// after it as variable arguments, which are left unread.
    #[unsafe(super(NSAssertionHandler, NSObject))]
    #[thread_kind = AnyThread]
    #[name = "KeepDeckBannersStopper"]
    #[ivars = Sender<Result<(), NoCenter>>]
    struct Stopper;

    impl Stopper {
        #[unsafe(method(handleFailureInMethod:object:file:lineNumber:description:))]
        fn failed_in_method(
            &self,
            _method: Sel,
            _object: *mut AnyObject,
            _file: *mut NSString,
            _line: NSInteger,
            _description: *mut NSString,
        ) {
            self.stop()
        }

        #[unsafe(method(handleFailureInFunction:file:lineNumber:description:))]
        fn failed_in_function(
            &self,
            _function: *mut NSString,
            _file: *mut NSString,
            _line: NSInteger,
            _description: *mut NSString,
        ) {
            self.stop()
        }
    }
);

impl Stopper {
    fn new(refused: Sender<Result<(), NoCenter>>) -> Retained<Stopper> {
        let this: Allocated<Stopper> = Stopper::alloc();
        let this = this.set_ivars(refused);
        // SAFETY: NSObject's init, which NSAssertionHandler inherits.
        unsafe { msg_send![super(this), init] }
    }

    fn stop(&self) -> ! {
        // Whoever asked waits for it.
        let _ = self.ivars().send(Err(NoCenter::Refused));
        loop {
            thread::sleep(Duration::from_secs(60 * 60));
        }
    }
}

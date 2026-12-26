//! LaunchServices' knowledge of the application, by which macOS finds one
//! from its id. The updater replaces the bundle and starts it anew, while
//! LaunchServices learns of it in its own time: the new process may be the
//! first to ask for the notification center before that. So the application
//! makes sure of it as it starts.

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSString, NSURL};

use super::first_call::app_id;

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    /// `CFURLRef` is `NSURL`, toll-free bridged. With `update` 0 only what is
    /// not registered yet is; answers an `OSStatus`.
    fn LSRegisterURL(url: &NSURL, update: u8) -> i32;
}

/// What came of making sure.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// LaunchServices knew the application.
    Known,
    /// It learned of it from us.
    Registered,
    /// It does not know it, whatever registering it answered.
    Unknown { status: i32 },
}

/// Make sure LaunchServices knows this application; a process that is none is
/// left alone. For the start, before any banner is sent: it does not ask for
/// the notification center.
pub fn register() {
    let Some(id) = app_id() else { return };
    match ensure(|| is_known(&id), register_bundle) {
        Outcome::Known => {}
        Outcome::Registered => log::info!("banners: registered {id} with LaunchServices"),
        Outcome::Unknown { status } => {
            log::warn!("banners: LaunchServices does not know {id}: LSRegisterURL answered {status}");
        }
    }
}

/// Register only what is not known, and trust a second look, not what
/// registering answered.
fn ensure(is_known: impl Fn() -> bool, register: impl FnOnce() -> i32) -> Outcome {
    if is_known() {
        return Outcome::Known;
    }
    let status = register();
    if is_known() {
        Outcome::Registered
    } else {
        Outcome::Unknown { status }
    }
}

fn is_known(id: &NSString) -> bool {
    NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(id).is_some()
}

fn register_bundle() -> i32 {
    let bundle = NSBundle::mainBundle().bundleURL();
    // SAFETY: LaunchServices' own function, given a URL that outlives the call.
    unsafe { LSRegisterURL(&bundle, 0) }
}

#[cfg(test)]
mod tests;

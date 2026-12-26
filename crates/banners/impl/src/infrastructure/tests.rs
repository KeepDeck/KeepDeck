//! What needs a process of its own is played by a copy of this test binary:
//! the first call is made once for a process. No copy asks for the
//! permission: macOS shows nothing.

use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::{env, fs};

use objc2::msg_send;

use super::first_call::{self, NoCenter};
use super::*;

/// Set for a copy playing a scenario.
const COPY: &str = "KEEPDECK_BANNERS_COPY";

fn is_copy() -> bool {
    env::var_os(COPY).is_some()
}

/// Play the test `name` in a process of its own, started from `binary`.
fn play(binary: &Path, name: &str) {
    let out = Command::new(binary)
        .args([&format!("infrastructure::tests::{name}"), "--exact", "--nocapture"])
        .env(COPY, "1")
        .output()
        .expect("a copy of this test binary starts");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{}\n{said}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_process_that_is_no_application_never_asks_for_the_center() {
    // Asked, it would be `Refused`, as the next test shows.
    assert_eq!(first_call::open(), Err(NoCenter::NotAnApp));
}

#[test]
fn without_a_center_banners_are_unavailable_and_nobody_is_asked() {
    assert_eq!(permission(Box::new(|_| {})), Permission::Unavailable);
    assert_eq!(ask_permission(Box::new(|_| {})), Permission::Unavailable);
}

#[test]
fn what_macos_allows_is_told_by_its_status() {
    for (status, told) in [
        (Some(UNAuthorizationStatus::NotDetermined), Permission::NotAsked),
        (Some(UNAuthorizationStatus::Denied), Permission::Denied),
        (Some(UNAuthorizationStatus::Authorized), Permission::Allowed),
        (Some(UNAuthorizationStatus::Provisional), Permission::Allowed),
        (None, Permission::NoAnswer),
    ] {
        assert_eq!(allowed(status), told, "{status:?}");
    }
}

/// Keeps what is logged, by every test of the process.
struct Log(Mutex<Vec<String>>);

static LOG: Log = Log(Mutex::new(Vec::new()));

impl log::Log for Log {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        self.0.lock().expect("whole").push(format!("{} {}", record.level(), record.args()));
    }

    fn flush(&self) {}
}

#[test]
fn a_refusal_of_the_persons_wish_is_logged_with_what_macos_says_and_an_answer_outlives_a_silent_read() {
    log::set_logger(&LOG).expect("the one logger of the tests");
    log::set_max_level(log::LevelFilter::Info);
    let refused = Answer::Denied { error: Some("UNErrorDomain 1: a refused wish".into()) };
    assert_eq!(allowed_after(&refused, || Permission::NoAnswer), Permission::Denied);
    // Let go before the check: the other tests log too.
    let line = LOG.0.lock().expect("whole").iter().find(|line| line.contains("a refused wish")).cloned();
    assert_eq!(line.as_deref(), Some("WARN banners: macOS refused the permission: UNErrorDomain 1: a refused wish"));
}

#[test]
fn what_an_error_says_is_the_same_for_the_same_error() {
    let error = || {
        // SAFETY: no values are handed over with it.
        unsafe { NSError::errorWithDomain_code_userInfo(&NSString::from_str("UNErrorDomain"), 1, None) }
    };
    let says = |error: &NSError| said(std::ptr::from_ref(error).cast_mut());
    let first = says(&error()).expect("an error says something");
    assert!(first.starts_with("UNErrorDomain 1: "), "{first}");
    assert_eq!(says(&error()), Some(first));
    assert_eq!(said(std::ptr::null_mut()), None);
}

#[test]
fn a_center_macos_refuses_is_none_and_the_process_lives() {
    if is_copy() {
        assert_eq!(first_call::call(), Err(NoCenter::Refused));
        return;
    }
    play(&env::current_exe().expect("this test binary"), "a_center_macos_refuses_is_none_and_the_process_lives");
}

/// An application macOS has never heard of: no LaunchServices, no installer.
#[test]
fn an_application_started_directly_gets_the_center() {
    if is_copy() {
        let first: *const SystemCenter = center(Box::new(|_| {})).expect("an application has a center");
        let again: *const SystemCenter = center(Box::new(|_| {})).expect("the same one");
        assert_eq!(first, again);
        assert_eq!(permission(Box::new(|_| {})), Permission::NotAsked, "read, and nobody asked");
        return;
    }
    let folder = tempfile::tempdir().expect("a temporary folder");
    let contents = folder.path().join("Banners Test.app/Contents");
    let binary = contents.join("MacOS/banners-test");
    fs::create_dir_all(contents.join("MacOS")).expect("the application's folders");
    fs::copy(env::current_exe().expect("this test binary"), &binary).expect("its binary");
    fs::write(contents.join("Info.plist"), INFO).expect("its Info.plist");
    play(&binary, "an_application_started_directly_gets_the_center");
}

const INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleIdentifier</key>
	<string>ai.keepdeck.banners-test</string>
	<key>CFBundleExecutable</key>
	<string>banners-test</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
</dict>
</plist>
"#;

#[test]
fn a_banner_is_handed_over_under_its_id_with_its_title_and_text_to_show_at_once() {
    let whole = request(&Banner { id: "b-1".into(), title: "Review".into(), body: Some("task-7 waits".into()), tag: None });
    assert_eq!(whole.identifier().to_string(), "b-1");
    assert_eq!(whole.content().title().to_string(), "Review");
    assert_eq!(whole.content().body().to_string(), "task-7 waits");
    assert!(whole.trigger().is_none());
    let bare = request(&Banner { id: "b-2".into(), title: "Done".into(), body: None, tag: None });
    // The generated accessor panics on nil, which no text is.
    // SAFETY: the content's own accessor, which answers a string or nil.
    let none: Option<Retained<NSString>> = unsafe { msg_send![&*bare.content(), body] };
    assert_eq!(none, None);
}

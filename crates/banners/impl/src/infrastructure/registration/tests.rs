use std::cell::Cell;

use super::*;

/// What `ensure` makes of an application known or not `before` and `after` it
/// is registered, and how many times it was.
fn ensured(before: bool, after: bool, status: i32) -> (Outcome, u32) {
    let registered = Cell::new(0);
    let is_known = || if registered.get() == 0 { before } else { after };
    let outcome = ensure(is_known, || {
        registered.set(registered.get() + 1);
        status
    });
    (outcome, registered.get())
}

#[test]
fn an_application_known_is_not_registered_again() {
    assert_eq!(ensured(true, true, 0), (Outcome::Known, 0));
}

#[test]
fn an_unknown_one_is_registered_and_looked_for_again() {
    assert_eq!(ensured(false, true, 0), (Outcome::Registered, 1));
    assert_eq!(ensured(false, true, -10811), (Outcome::Registered, 1), "the look decides, not the status");
    assert_eq!(ensured(false, false, 0), (Outcome::Unknown { status: 0 }, 1));
    assert_eq!(ensured(false, false, -10811), (Outcome::Unknown { status: -10811 }, 1));
}

#[test]
fn launch_services_knows_the_finder_and_no_application_that_is_not_there() {
    assert!(is_known(&NSString::from_str("com.apple.finder")));
    assert!(!is_known(&NSString::from_str("ai.keepdeck.no-such-application")));
}

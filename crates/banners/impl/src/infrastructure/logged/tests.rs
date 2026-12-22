use super::*;

#[test]
fn a_reason_is_logged_when_it_changes_and_again_after_a_banner_was_shown() {
    let logged = Logged::new();
    let denied = Err(NotShown::Denied { error: None });
    let unanswered = Err(NotShown::Unanswered);
    assert_eq!(logged.news(&denied), Some(NotShown::Denied { error: None }));
    assert_eq!(logged.news(&denied), None, "said already");
    assert_eq!(logged.news(&unanswered), Some(NotShown::Unanswered));
    assert_eq!(logged.news(&denied), Some(NotShown::Denied { error: None }));
    assert_eq!(logged.news(&Ok(())), None, "nothing to say of one shown");
    assert_eq!(logged.news(&denied), Some(NotShown::Denied { error: None }));
}

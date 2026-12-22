use std::cell::RefCell;

use super::*;

/// A center that answers as it is told to, and keeps what it was handed.
struct Fake {
    answer: Answer,
    added: Added,
    handed: RefCell<Vec<Banner>>,
}

impl Center for Fake {
    fn ask(&self, _banner: &Banner, limit: Duration) -> Answer {
        assert_eq!(limit, QUESTION_LIMIT);
        self.answer.clone()
    }

    fn add(&self, banner: &Banner, limit: Duration) -> Added {
        assert_eq!(limit, ADD_LIMIT);
        self.handed.borrow_mut().push(banner.clone());
        self.added.clone()
    }
}

fn banner(id: &str, tag: Option<&str>, body: &str) -> Banner {
    Banner { id: id.into(), title: "Review".into(), body: Some(body.into()), tag: tag.map(Into::into) }
}

/// Whether the person was told or why not, and how many banners were handed over.
fn sent(answer: Answer, added: Added) -> (Result<(), NotShown>, usize) {
    let banner = banner("b-1", Some("task-7"), "task-7 waits");
    let center = Fake { answer, added, handed: RefCell::default() };
    let told = send(&center, &banner);
    let handed = center.handed.into_inner();
    assert!(handed.iter().all(|one| *one == banner), "handed over as it was sent: {handed:?}");
    (told, handed.len())
}

#[test]
fn a_banner_allowed_is_handed_over_once_and_told_unless_refused() {
    assert_eq!(sent(Answer::Allowed, Added::Taken), (Ok(()), 1));
    assert_eq!(sent(Answer::Allowed, Added::Silent), (Ok(()), 1), "no answer is no refusal");
    let error = "no room".to_string();
    assert_eq!(sent(Answer::Allowed, Added::Refused { error: error.clone() }), (Err(NotShown::Refused { error }), 1));
}

#[test]
fn a_banner_not_allowed_is_never_handed_over() {
    let error = Some("not allowed".to_string());
    assert_eq!(sent(Answer::Denied { error: error.clone() }, Added::Taken), (Err(NotShown::Denied { error }), 0));
    assert_eq!(sent(Answer::Unanswered, Added::Taken), (Err(NotShown::Unanswered), 0));
    assert_eq!(sent(Answer::Copy, Added::Taken), (Err(NotShown::Copy), 0));
}

#[test]
fn the_first_banner_asks_and_those_after_it_wait_with_it() {
    let one = banner("b-1", Some("task-7"), "task-7 waits");
    assert_eq!(arrival(Request::Closed, [], &one), Arrival::Asks);
    assert_eq!(arrival(Request::Open, [&one], &banner("b-2", Some("task-8"), "task-8 waits")), Arrival::Joins);
}

#[test]
fn a_question_left_alone_is_unanswered_for_every_banner_a_copy_too() {
    let one = banner("b-1", Some("task-7"), "task-7 waits");
    for next in [banner("b-2", Some("task-7"), "task-7 waits"), banner("b-3", None, "done")] {
        assert_eq!(arrival(Request::Overdue, [&one], &next), Arrival::Hears(Answer::Unanswered));
    }
}

#[test]
fn a_copy_is_one_with_the_same_tag_title_and_text() {
    let one = banner("b-1", Some("task-7"), "task-7 waits");
    let copy = Banner { id: "b-2".into(), ..one.clone() };
    let other = banner("b-0", Some("task-6"), "task-6 waits");
    assert_eq!(arrival(Request::Open, [&other, &one], &copy), Arrival::Hears(Answer::Copy));
    for next in [
        Banner { tag: Some("task-8".into()), ..copy.clone() },
        Banner { title: "Blocked".into(), ..copy.clone() },
        Banner { body: None, ..copy },
    ] {
        assert_eq!(arrival(Request::Open, [&other, &one], &next), Arrival::Joins, "{next:?}");
    }
}

#[test]
fn without_a_tag_nothing_is_a_copy() {
    let one = banner("b-1", None, "done");
    assert_eq!(arrival(Request::Open, [&one], &Banner { id: "b-2".into(), ..one.clone() }), Arrival::Joins);
}

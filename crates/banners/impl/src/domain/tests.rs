use std::cell::RefCell;

use super::*;

/// A center that answers as it is told to, and keeps what it was handed.
struct Fake {
    answer: Answer,
    added: Added,
    handed: RefCell<Vec<Banner>>,
}

impl Center for Fake {
    fn ask(&self, limit: Duration) -> Answer {
        assert_eq!(limit, QUESTION_LIMIT);
        self.answer
    }

    fn add(&self, banner: &Banner, limit: Duration) -> Added {
        assert_eq!(limit, ADD_LIMIT);
        self.handed.borrow_mut().push(banner.clone());
        self.added
    }
}

/// Whether the person was told, and how many banners were handed over.
fn sent(answer: Answer, added: Added) -> (bool, usize) {
    let banner = Banner { id: "b-1".into(), title: "Review".into(), body: Some("task-7 waits".into()) };
    let center = Fake { answer, added, handed: RefCell::default() };
    let told = send(&center, &banner);
    let handed = center.handed.into_inner();
    assert!(handed.iter().all(|one| *one == banner), "handed over as it was sent: {handed:?}");
    (told, handed.len())
}

#[test]
fn a_banner_allowed_is_handed_over_once_and_told_unless_refused() {
    assert_eq!(sent(Answer::Allowed, Added::Taken), (true, 1));
    assert_eq!(sent(Answer::Allowed, Added::Silent), (true, 1), "no answer is no refusal");
    assert_eq!(sent(Answer::Allowed, Added::Refused), (false, 1));
}

#[test]
fn a_banner_not_allowed_is_never_handed_over() {
    assert_eq!(sent(Answer::Denied, Added::Taken), (false, 0));
    assert_eq!(sent(Answer::Unanswered, Added::Taken), (false, 0));
}

use std::cell::RefCell;
use std::thread;

use super::*;

/// Longer than any step here takes, so that no limit passes by itself.
const LONG: Duration = Duration::from_secs(30);
const SHORT: Duration = Duration::from_millis(50);

/// The banner `id` on a matter of its own.
fn banner(id: &str) -> Banner {
    Banner { id: id.into(), title: "Review".into(), body: None, tag: Some(id.into()) }
}

fn no_request(_: Question) {
    panic!("a second request while one is open");
}

/// Wait until `count` wait for the answer.
fn until_waiting(question: &Question, count: usize) {
    let started = Instant::now();
    while question.asked().waiting.len() < count {
        assert!(started.elapsed() < LONG, "{count} never waited");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn whoever_asks_while_a_request_is_open_joins_it_and_all_hear_its_answer() {
    for answer in [Answer::Allowed, Answer::Denied { error: None }] {
        let question = Question::default();
        let (made, requests) = mpsc::channel();
        thread::scope(|scope| {
            let first = scope.spawn(|| question.ask(&banner("b-1"), LONG, move |open| made.send(open).expect("the test hears it")));
            let open = requests.recv().expect("the first one asks macOS");
            let joined = ["b-2", "b-3"].map(|id| {
                let question = &question;
                scope.spawn(move || question.ask(&banner(id), LONG, no_request))
            });
            until_waiting(&question, 3);
            open.answered(answer.clone());
            assert_eq!(first.join().expect("the first"), answer);
            for one in joined {
                assert_eq!(one.join().expect("one that joined"), answer);
            }
        });
    }
}

/// An award offered again and again until it is marked as told.
#[test]
fn a_copy_of_a_banner_that_waits_hears_so_at_once_and_other_words_on_the_matter_wait() {
    let question = Question::default();
    let award = banner("award");
    let (made, requests) = mpsc::channel();
    thread::scope(|scope| {
        let first = scope.spawn(|| question.ask(&award, LONG, move |open| made.send(open).expect("the test hears it")));
        let open = requests.recv().expect("the first one asks macOS");
        until_waiting(&question, 1);
        for id in ["again", "and again"] {
            assert_eq!(question.ask(&Banner { id: id.into(), ..award.clone() }, LONG, no_request), Answer::Copy);
        }
        let other = Banner { id: "other".into(), body: Some("other words".into()), ..award.clone() };
        let other = scope.spawn({
            let question = &question;
            move || question.ask(&other, LONG, no_request)
        });
        until_waiting(&question, 2);
        open.answered(Answer::Allowed);
        assert_eq!(first.join().expect("the first"), Answer::Allowed);
        assert_eq!(other.join().expect("other words"), Answer::Allowed);
    });
}

#[test]
fn past_the_limit_nobody_waits_and_macos_is_not_asked_again_until_it_answers() {
    let question = Question::default();
    let open = RefCell::new(None);
    let keep = |asked: Question| {
        open.replace(Some(asked));
    };
    assert_eq!(question.ask(&banner("b-1"), SHORT, keep), Answer::Unanswered);

    let started = Instant::now();
    for id in ["b-2", "b-3"] {
        assert_eq!(question.ask(&banner(id), LONG, no_request), Answer::Unanswered);
    }
    assert!(started.elapsed() < LONG / 2, "heard at once");
    assert_eq!(question.asked().waiting.len(), 0, "whoever has heard so is not kept");

    open.take().expect("the first one asked macOS").answered(Answer::Allowed);
    let next = question.ask(&banner("b-4"), LONG, |asked| asked.answered(Answer::Allowed));
    assert_eq!(next, Answer::Allowed, "a late answer lets the next one ask");
}

/// The limit is the request's: who joins it late waits only what is left.
#[test]
fn whoever_joins_waits_no_longer_than_the_request_is_waited_for() {
    let question = Question::default();
    let (made, requests) = mpsc::channel();
    thread::scope(|scope| {
        let first = scope.spawn(|| {
            question.ask(&banner("b-1"), Duration::from_millis(500), move |open| made.send(open).expect("the test hears it"))
        });
        let _open = requests.recv().expect("the first one asks macOS");
        let started = Instant::now();
        assert_eq!(question.ask(&banner("b-2"), LONG, no_request), Answer::Unanswered);
        assert!(started.elapsed() < LONG / 2, "waited past the request's limit");
        assert_eq!(first.join().expect("the first"), Answer::Unanswered);
    });
    assert_eq!(question.asked().waiting.len(), 0, "neither is kept");
}

/// "Allow notifications", pressed after the question was left alone.
#[test]
fn the_persons_own_wish_makes_a_request_whatever_stands_open_and_banners_wait_with_it() {
    let question = Question::default();
    assert_eq!(question.ask(&banner("b-1"), SHORT, |_| {}), Answer::Unanswered);
    let (made, requests) = mpsc::channel();
    thread::scope(|scope| {
        let wish = scope.spawn(|| question.ask_anew(LONG, move |open| made.send(open).expect("the test hears it")));
        let open = requests.recv().expect("macOS is asked anew");
        let next = scope.spawn(|| question.ask(&banner("b-2"), LONG, no_request));
        until_waiting(&question, 2);
        open.answered(Answer::Allowed);
        assert_eq!(wish.join().expect("the wish"), Answer::Allowed);
        assert_eq!(next.join().expect("the banner after it"), Answer::Allowed);
    });
}

#[test]
fn a_wish_left_alone_is_unanswered_and_no_banner_asks_over_it() {
    let question = Question::default();
    assert_eq!(question.ask_anew(SHORT, |_| {}), Answer::Unanswered);
    assert_eq!(question.ask(&banner("b-1"), LONG, no_request), Answer::Unanswered);
    assert_eq!(question.asked().waiting.len(), 0, "neither is kept");
}

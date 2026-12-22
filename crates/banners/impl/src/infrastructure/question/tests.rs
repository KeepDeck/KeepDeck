use std::cell::RefCell;
use std::thread;

use super::*;

/// Longer than any step here takes, so that no limit passes by itself.
const LONG: Duration = Duration::from_secs(30);
const SHORT: Duration = Duration::from_millis(50);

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
    for answer in [Answer::Allowed, Answer::Denied] {
        let question = Question::default();
        let (made, requests) = mpsc::channel();
        thread::scope(|scope| {
            let first = scope.spawn(|| question.ask(LONG, move |open| made.send(open).expect("the test hears it")));
            let open = requests.recv().expect("the first one asks macOS");
            let joined = [(); 2].map(|()| scope.spawn(|| question.ask(LONG, no_request)));
            until_waiting(&question, 3);
            open.answered(answer);
            assert_eq!(first.join().expect("the first"), answer);
            for one in joined {
                assert_eq!(one.join().expect("one that joined"), answer);
            }
        });
    }
}

#[test]
fn past_the_limit_nobody_waits_and_macos_is_not_asked_again_until_it_answers() {
    let question = Question::default();
    let open = RefCell::new(None);
    let keep = |asked: Question| {
        open.replace(Some(asked));
    };
    assert_eq!(question.ask(SHORT, keep), Answer::Unanswered);

    let started = Instant::now();
    assert_eq!(question.ask(LONG, no_request), Answer::Unanswered);
    assert!(started.elapsed() < LONG / 2, "heard at once");

    open.take().expect("the first one asked macOS").answered(Answer::Allowed);
    assert_eq!(question.ask(LONG, |asked| asked.answered(Answer::Allowed)), Answer::Allowed, "a late answer lets the next one ask");
}

/// The limit is the request's: who joins it late waits only what is left.
#[test]
fn whoever_joins_waits_no_longer_than_the_request_is_waited_for() {
    let question = Question::default();
    let (made, requests) = mpsc::channel();
    thread::scope(|scope| {
        let first = scope.spawn(|| question.ask(Duration::from_millis(500), move |open| made.send(open).expect("the test hears it")));
        let _open = requests.recv().expect("the first one asks macOS");
        let started = Instant::now();
        assert_eq!(question.ask(LONG, no_request), Answer::Unanswered);
        assert!(started.elapsed() < LONG / 2, "waited past the request's limit");
        assert_eq!(first.join().expect("the first"), Answer::Unanswered);
    });
}

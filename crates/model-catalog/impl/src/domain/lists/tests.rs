//! The lists' rules on plain `update` and `work`.

use super::super::catalog::Row;
use super::*;

const NOW: i64 = 1_797_206_400_000;
const MIN: i64 = 60_000;

fn place(agent: &str, cwd: &str) -> Place {
    Place { agent: agent.into(), workspace: WorkspaceRef { id: "ws".into(), instance: "ws-1".into() }, cwd: cwd.into() }
}

fn alpha() -> Place {
    place("alpha", "/repo")
}

/// A list of one model.
fn catalog(id: &str) -> Catalog {
    let row = Row { id: id.into(), label: id.into(), version: None, resolved_id: None, efforts: vec![], default_effort: None };
    Catalog { models: vec![row], default_id: None }
}

fn ready(id: &str, age: Age) -> Answer {
    Answer::Ready { catalog: Arc::new(catalog(id)), age, gap: None }
}

/// The list without the model it was asked for.
fn lacking(id: &str, age: Age) -> Answer {
    Answer::Ready { catalog: Arc::new(catalog(id)), age, gap: Some(Gap::Model) }
}

struct Run {
    state: State,
    asks: u64,
    now: i64,
}

impl Run {
    /// `alpha` offers a list, and nobody has asked for it.
    fn new() -> Run {
        let mut run = Run { state: State::default(), asks: 0, now: NOW };
        run.declare("alpha");
        run
    }

    /// `alpha` with the list `one`, read just now with the CLI's version 1.
    fn with_list() -> Run {
        let mut run = Run::new();
        run.ask(alpha(), Want::Held);
        run.read("one");
        run
    }

    fn send(&mut self, event: Event) -> Vec<(u64, Answer)> {
        let next = update(&self.state, event);
        self.state = next.state.unwrap_or_else(|| self.state.clone());
        let answer = |effect| match effect {
            Effect::Answer { ask, answer } => (ask.0, answer),
            Effect::Read { .. } => panic!("a read is the state's work, not an effect of an event"),
        };
        next.effects.into_iter().map(answer).collect()
    }

    fn declare(&mut self, agent: &str) -> Vec<(u64, Answer)> {
        self.send(Event::Declared { agent: agent.into() })
    }

    fn ask_of(&mut self, place: Place, want: Want, version: Option<&str>) -> Option<Answer> {
        self.ask_for(None, place, want, version)
    }

    /// `alpha` asked whether it has the model named.
    fn settle(&mut self, id: &str) -> Option<Answer> {
        self.ask_for(Some(id), alpha(), Want::Settled, Some("1"))
    }

    fn ask_for(&mut self, id: Option<&str>, place: Place, want: Want, version: Option<&str>) -> Option<Answer> {
        let choice = id.map(|id| ModelChoice { id: id.into(), effort: None });
        self.asks += 1;
        let ask = AskId(self.asks);
        let version = version.map(String::from);
        let mut answers = self.send(Event::Asked { ask, place, want, choice, version, now: self.now });
        assert!(answers.iter().all(|(of, _)| *of == ask.0) && answers.len() <= 1, "{answers:?}");
        answers.pop().map(|(_, answer)| answer)
    }

    /// What the next ask gets at once; none when it waits.
    fn ask(&mut self, place: Place, want: Want) -> Option<Answer> {
        self.ask_of(place, want, Some("1"))
    }

    /// The reads the state owes, eight at most, each with the deadline beside it.
    fn out(&self) -> Vec<(u64, Place)> {
        let mut reads: Vec<_> = self
            .state
            .places
            .iter()
            .filter_map(|(place, held)| held.out.as_ref().map(|out| (out.attempt, place.clone())))
            .collect();
        reads.sort_by_key(|(attempt, _)| *attempt);
        reads.truncate(8);
        let owed = reads.iter().fold(Owed::nothing(), |owed, (attempt, place)| {
            owed.run(Effect::Read { attempt: *attempt, place: place.clone() })
                .after(Duration::from_secs(45), Event::TimeOver(*attempt))
        });
        assert_eq!(work(&self.state), owed);
        reads
    }

    /// The attempt of the one read that is out.
    fn attempt(&self) -> u64 {
        let out = self.out();
        assert_eq!(out.len(), 1, "{out:?}");
        out[0].0
    }

    fn answered(&mut self, attempt: u64, id: Option<&str>) -> Vec<(u64, Answer)> {
        let answer = id.map(|id| (catalog(id), Some("1".into())));
        self.send(Event::Read { attempt, answer, now: self.now })
    }

    /// The read that is out gives the list named.
    fn read(&mut self, id: &str) -> Vec<(u64, Answer)> {
        self.answered(self.attempt(), Some(id))
    }

    fn fail(&mut self) -> Vec<(u64, Answer)> {
        self.answered(self.attempt(), None)
    }
}

#[test]
fn an_agent_that_offers_no_list_is_answered_at_once() {
    let mut run = Run::new();
    for want in [Want::Held, Want::Fresh] {
        assert_eq!(run.ask(place("beta", "/repo"), want), Some(Answer::NotOffered));
    }
    assert_eq!(run.out(), []);
}

#[test]
fn without_a_list_every_ask_waits_for_the_one_read() {
    let mut run = Run::new();
    assert_eq!(run.out(), [], "nobody has asked");
    for want in [Want::Held, Want::Held, Want::Fresh] {
        assert_eq!(run.ask(alpha(), want), None);
        assert_eq!(run.out(), [(0, alpha())]);
    }
    assert_eq!(run.read("one"), [1, 2, 3].map(|ask| (ask, ready("one", Age::Fresh))));
    assert_eq!(run.out(), [], "nothing is read on its own");
}

#[test]
fn a_good_list_is_given_at_once_and_not_read_again() {
    let mut run = Run::with_list();
    run.now += 5 * MIN;
    assert_eq!(run.ask(alpha(), Want::Held), Some(ready("one", Age::Fresh)));
    assert_eq!(run.ask_of(alpha(), Want::Held, None), Some(ready("one", Age::Fresh)), "a version not known is not another one");
    assert_eq!(run.out(), []);
}

#[test]
fn a_list_that_is_due_is_given_at_once_and_read_again() {
    let old: fn(&mut Run) -> &'static str = |run| {
        run.now += 5 * MIN + 1;
        "1"
    };
    let failed: fn(&mut Run) -> &'static str = |run| {
        run.ask(alpha(), Want::Fresh);
        run.fail();
        "1"
    };
    let other_version: fn(&mut Run) -> &'static str = |_| "2";
    let clock_set_back: fn(&mut Run) -> &'static str = |run| {
        run.now -= 60 * MIN;
        "1"
    };
    for (why, make_due) in [("old", old), ("failed", failed), ("another version", other_version), ("clock", clock_set_back)] {
        let mut run = Run::with_list();
        let version = make_due(&mut run);
        assert_eq!(run.out(), [], "{why}");
        assert_eq!(run.ask_of(alpha(), Want::Held, Some(version)), Some(ready("one", Age::Refreshing)), "{why}");
        let out = run.attempt();
        assert_eq!(run.ask_of(alpha(), Want::Held, Some(version)), Some(ready("one", Age::Refreshing)), "{why}");
        assert_eq!(run.attempt(), out, "{why}: the read that is out goes on");
        assert_eq!(run.read("two"), [], "{why}: nobody waits");
        assert_eq!(run.ask(alpha(), Want::Held), Some(ready("two", Age::Fresh)), "{why}");
    }
}

#[test]
fn whoever_wants_a_fresh_list_waits_for_a_read_though_one_is_held() {
    let mut run = Run::with_list();
    assert_eq!(run.ask(alpha(), Want::Fresh), None);
    let out = run.attempt();
    assert_eq!(run.ask(alpha(), Want::Held), Some(ready("one", Age::Fresh)), "the list held is still good");
    assert_eq!(run.ask(alpha(), Want::Fresh), None);
    assert_eq!(run.attempt(), out, "it joins the read that is out");
    assert_eq!(run.read("two"), [2, 4].map(|ask| (ask, ready("two", Age::Fresh))));
}

#[test]
fn a_choice_the_held_list_has_is_settled_at_once_though_the_list_is_due() {
    let mut run = Run::with_list();
    assert_eq!(run.settle("one"), Some(ready("one", Age::Fresh)));
    assert_eq!(run.out(), []);
    run.now += 5 * MIN + 1;
    assert_eq!(run.settle("one"), Some(ready("one", Age::Refreshing)));
    run.fail();
    assert_eq!(run.settle("one"), Some(ready("one", Age::Refreshing)), "the last read failed");
}

#[test]
fn a_choice_the_held_list_lacks_waits_for_one_read_and_is_judged_on_that() {
    let mut run = Run::with_list();
    assert_eq!(run.settle("two"), None, "the list is good, and lacks it");
    assert_eq!(run.settle("three"), None);
    assert_eq!(run.ask_for(Some("two"), alpha(), Want::Held, Some("1")), Some(lacking("one", Age::Fresh)), "who does not wait is told");
    assert_eq!(run.read("two"), [(2, ready("two", Age::Fresh)), (3, lacking("two", Age::Fresh))]);
    assert_eq!(run.out(), [], "one read, though the choice is still lacking");
    run.settle("three");
    assert_eq!(run.fail(), [(5, lacking("two", Age::Stale))]);
}

#[test]
fn a_choice_without_a_list_waits_for_the_read() {
    let mut run = Run::new();
    assert_eq!(run.settle("one"), None);
    assert_eq!(run.read("one"), [(1, ready("one", Age::Fresh))]);
    let mut run = Run::new();
    run.settle("one");
    assert_eq!(run.fail(), [(1, Answer::Failed)]);
}

#[test]
fn a_failed_read_leaves_the_list_before_it() {
    let mut run = Run::with_list();
    run.ask(alpha(), Want::Fresh);
    assert_eq!(run.fail(), [(2, ready("one", Age::Stale))]);
    assert_eq!(run.out(), [], "it is not tried again on its own");
}

#[test]
fn a_failed_read_without_a_list_before_it_is_said_and_the_next_ask_reads_again() {
    let mut run = Run::new();
    run.ask(alpha(), Want::Held);
    assert_eq!(run.fail(), [(1, Answer::Failed)]);
    assert_eq!(run.out(), []);
    assert_eq!(run.ask(alpha(), Want::Held), None);
    assert_eq!(run.attempt(), 1, "another attempt");
}

#[test]
fn a_read_past_its_deadline_has_failed_and_its_late_answer_is_dropped() {
    let mut run = Run::new();
    run.ask(alpha(), Want::Held);
    let late = run.attempt();
    assert_eq!(run.send(Event::TimeOver(late)), [(1, Answer::Failed)]);
    run.ask(alpha(), Want::Held);
    let before = run.state.clone();
    assert_eq!(run.answered(late, Some("late")), []);
    assert_eq!(run.send(Event::TimeOver(late)), []);
    assert_eq!(run.state, before);
    assert_eq!(run.read("one"), [(2, ready("one", Age::Fresh))]);
}

#[test]
fn another_plugin_build_takes_the_lists_and_whoever_waits_hears_from_it() {
    let mut run = Run::with_list();
    let waited = place("alpha", "/other");
    run.ask(waited.clone(), Want::Held);
    let late = run.attempt();
    assert_eq!(run.declare("alpha"), []);
    assert_eq!(run.out(), [(late + 1, waited)]);
    assert_eq!(run.answered(late, Some("late")), [], "the plugin before it");
    assert_eq!(run.read("new"), [(2, ready("new", Age::Fresh))]);
    assert_eq!(run.ask(alpha(), Want::Held), None, "its list was the plugin's before");
}

#[test]
fn a_read_nobody_waits_for_ends_with_the_plugin_it_was_asked_of() {
    let mut run = Run::with_list();
    run.ask_of(alpha(), Want::Held, Some("2"));
    let late = run.attempt();
    run.declare("alpha");
    assert_eq!(run.out(), []);
    assert_eq!(run.answered(late, Some("late")), []);
    assert_eq!(run.ask(alpha(), Want::Held), None);
}

#[test]
fn an_agent_that_goes_takes_its_lists_and_no_other_agents() {
    let mut run = Run::with_list();
    run.declare("beta");
    run.ask(place("beta", "/repo"), Want::Held);
    run.read("other");
    run.ask(alpha(), Want::Fresh);
    let late = run.attempt();
    assert_eq!(run.send(Event::Gone { agent: "alpha".into() }), [(3, Answer::NotOffered)]);
    assert_eq!(run.answered(late, Some("late")), []);
    assert_eq!(run.ask(alpha(), Want::Held), Some(Answer::NotOffered));
    assert_eq!(run.ask(place("beta", "/repo"), Want::Held), Some(ready("other", Age::Fresh)));
    run.declare("alpha");
    assert_eq!(run.ask(alpha(), Want::Held), None, "it comes back without them");
}

#[test]
fn a_new_page_starts_with_nothing() {
    let mut run = Run::with_list();
    run.ask(alpha(), Want::Fresh);
    let late = run.attempt();
    assert_eq!(run.send(Event::PageAnew), [(2, Answer::Failed)]);
    assert_eq!(run.ask(alpha(), Want::Held), Some(Answer::NotOffered));
    run.declare("alpha");
    run.ask(alpha(), Want::Held);
    assert_eq!(run.answered(late, Some("late")), [], "an attempt is not used twice");
    assert_eq!(run.read("one"), [(4, ready("one", Age::Fresh))]);
}

#[test]
fn one_place_too_many_pushes_out_the_one_asked_for_longest_ago() {
    let nth = |n: usize| place("alpha", &format!("/{n:02}"));
    let mut run = Run::new();
    // The first is being read and never answers.
    run.ask(nth(0), Want::Held);
    let silent = run.attempt();
    for n in 1..32 {
        run.ask(nth(n), Want::Held);
        let attempt = run.out().into_iter().map(|(attempt, _)| attempt).max().unwrap();
        run.answered(attempt, Some("one"));
    }
    assert_eq!(run.ask(nth(1), Want::Held), Some(ready("one", Age::Fresh)), "all 32 are held");
    run.ask(nth(32), Want::Held);
    assert_eq!(run.state.places.len(), 32);
    assert_eq!(run.ask(nth(1), Want::Held), Some(ready("one", Age::Fresh)), "asked for since");
    assert_eq!(run.answered(silent, Some("one")), [(1, ready("one", Age::Fresh))], "it was being read");
    assert_eq!(run.ask(nth(2), Want::Held), None, "the one pushed out");
}

#[test]
fn many_places_are_read_a_few_at_once_in_the_order_they_were_asked_for() {
    let nth = |n: u64| place("alpha", &format!("/{:02}", 39 - n));
    let mut run = Run::new();
    for n in 0..40 {
        assert_eq!(run.ask(nth(n), Want::Held), None);
    }
    for n in 0..40 {
        let running: Vec<_> = (n..40).take(8).map(|n| (n, nth(n))).collect();
        assert_eq!(run.out(), running, "one starts as one ends");
        let answered = if n == 3 { run.send(Event::TimeOver(n)) } else { run.answered(n, Some("one")) };
        assert_eq!(answered.len(), 1, "whoever waited is answered");
    }
    assert_eq!(run.out(), []);
    assert_eq!(run.state.places.len(), 32);
}

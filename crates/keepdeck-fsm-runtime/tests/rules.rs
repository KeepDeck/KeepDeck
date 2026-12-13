//! The runtime's rules, each on the smallest machine that shows it. Every rule
//! in the README names its test here.
use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_fsm_runtime::{supervised, within, At, Effects, Events, Latest, Runtime};
use std::future::Future;
use std::sync::{mpsc as std_mpsc, Arc, Mutex, OnceLock};
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::sync::watch;

const MOMENT: Duration = Duration::from_millis(1);
const SECOND: Duration = Duration::from_secs(1);
const HOUR: Duration = Duration::from_secs(3_600);

type Seen<F> = Arc<Mutex<Vec<F>>>;

fn seen<F: Clone>(log: &Seen<F>) -> Vec<F> {
    log.lock().unwrap().clone()
}

/// The tasks alive on this runtime: a machine, its timers, its spawned work.
fn alive_tasks() -> usize {
    tokio::runtime::Handle::current().metrics().num_alive_tasks()
}

/// A handler that only records what it is handed.
struct Record<F>(Seen<F>);
impl<F: Send + 'static, E> Effects<F, E> for Record<F> {
    fn run(&mut self, effect: F, _: &Events<E>) {
        self.0.lock().unwrap().push(effect);
    }
}

/// The machine's state stream, handed to a handler once the machine exists.
type Stream<S> = Arc<OnceLock<watch::Receiver<At<S>>>>;

/// A handler that records each effect with the state published at the moment
/// it is handed over — what a store asked by the handler would read.
struct Witness<S, F>(Stream<S>, Seen<(F, S)>);
impl<S: Clone + Send + Sync + 'static, F: Send + 'static, E> Effects<F, E> for Witness<S, F> {
    fn run(&mut self, effect: F, _: &Events<E>) {
        let published = self.0.get().expect("the state stream").borrow().value.clone();
        self.1.lock().unwrap().push((effect, published));
    }
}

mod counter {
    //! `Set` moves the state; `Ping` does something once and changes nothing.
    //! While the state is odd it needs a `Write` of its value, whose result
    //! `Done` moves it to an even state that needs nothing.
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Ev {
        Set(u32),
        Ping(u32),
        Done(u32),
    }
    #[derive(Clone, Debug, PartialEq)]
    pub enum Fx {
        Write(u32),
        Pong(u32),
    }

    pub fn update(_: &u32, event: Ev) -> Next<u32, Fx> {
        match event {
            Ev::Set(n) => to(n),
            Ev::Ping(n) => stay().run(Fx::Pong(n)),
            Ev::Done(n) => to(1000 + 2 * n),
        }
    }
    pub fn work(state: &u32) -> Owed<Fx, Ev> {
        match state % 2 {
            1 => Owed::nothing().run(Fx::Write(*state)),
            _ => Owed::nothing(),
        }
    }

    /// Records each effect; a `Write` takes 50 ms and then reports `Done`.
    pub struct Writer(pub Seen<Fx>);
    impl Effects<Fx, Ev> for Writer {
        fn run(&mut self, effect: Fx, events: &Events<Ev>) {
            self.0.lock().unwrap().push(effect.clone());
            if let Fx::Write(n) = effect {
                events.spawn(async move {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    Some(Ev::Done(n))
                });
            }
        }
    }
}

mod listen {
    //! A transition with effects of its own into a state that needs work.
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Mode {
        Idle,
        Listening,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub enum Ev {
        Go,
        /// An author who wants to be sure: the transition starts the listener too.
        GoTwice,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub enum Fx {
        Kick(u8),
        Listen(u8),
    }

    pub fn update(mode: &Mode, event: Ev) -> Next<Mode, Fx> {
        match (mode, event) {
            (Mode::Idle, Ev::Go) => to(Mode::Listening).run(Fx::Kick(1)).run(Fx::Kick(2)),
            (Mode::Idle, Ev::GoTwice) => to(Mode::Listening).run(Fx::Listen(1)),
            (Mode::Listening, Ev::Go | Ev::GoTwice) => stay(),
        }
    }
    pub fn work(mode: &Mode) -> Owed<Fx, Ev> {
        match mode {
            Mode::Listening => Owed::nothing().run(Fx::Listen(1)).run(Fx::Listen(2)),
            Mode::Idle => Owed::nothing(),
        }
    }
}

mod wait {
    //! A state that needs a timer.
    use super::*;

    pub const TIMER: Duration = Duration::from_millis(100);

    #[derive(Clone, Debug, PartialEq)]
    pub enum Wait {
        Armed,
        Left,
        Fired,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub enum Ev {
        Leave,
        Fire,
    }

    pub fn update(wait: &Wait, event: Ev) -> Next<Wait, ()> {
        match (wait, event) {
            (Wait::Armed, Ev::Leave) => to(Wait::Left),
            // A timer delivered once its state is left would show here.
            (Wait::Armed | Wait::Left, Ev::Fire) => to(Wait::Fired),
            (Wait::Left | Wait::Fired, Ev::Leave) | (Wait::Fired, Ev::Fire) => stay(),
        }
    }
    pub fn work(wait: &Wait) -> Owed<(), Ev> {
        match wait {
            Wait::Armed => Owed::nothing().after(TIMER, Ev::Fire),
            Wait::Left | Wait::Fired => Owed::nothing(),
        }
    }

    pub fn handler() -> Record<()> {
        Record(Seen::default())
    }
}

// ---------------------------------------------------------------- update or work

#[tokio::test(start_paused = true)]
async fn a_machine_started_in_a_state_does_its_work() {
    let log = Seen::default();
    let _machine = Runtime::start(3, counter::update, counter::work, counter::Writer(log.clone()));
    tokio::time::sleep(MOMENT).await;
    assert_eq!(seen(&log), [counter::Fx::Write(3)], "the state it started in needs a write");

    let _restarted = Runtime::start(3, counter::update, counter::work, counter::Writer(log.clone()));
    tokio::time::sleep(MOMENT).await;
    assert_eq!(seen(&log), [counter::Fx::Write(3), counter::Fx::Write(3)], "started in it again, it writes again");
}

#[tokio::test(start_paused = true)]
async fn an_event_that_changes_no_state_still_does_its_effect_once() {
    let log = Seen::default();
    let machine = Runtime::start(2, counter::update, counter::work, Record(log.clone()));
    machine.send(counter::Ev::Ping(8));
    tokio::time::sleep(MOMENT).await;
    assert_eq!(seen(&log), [counter::Fx::Pong(8)]);
    assert_eq!(*machine.state().borrow(), At { version: 0, value: 2 }, "no change: the version did not move");
}

// ---------------------------------------------------------------- one effect, one path

#[tokio::test(start_paused = true)]
async fn the_same_effect_from_both_paths_is_handed_over_twice() {
    let log = Seen::default();
    let machine = Runtime::start(listen::Mode::Idle, listen::update, listen::work, Record(log.clone()));
    machine.send(listen::Ev::GoTwice);
    tokio::time::sleep(MOMENT).await;
    assert_eq!(seen(&log), [listen::Fx::Listen(1), listen::Fx::Listen(1), listen::Fx::Listen(2)], "two first listeners");
}

// ---------------------------------------------------------------- the order of a step

#[tokio::test(start_paused = true)]
async fn a_step_hands_over_updates_effects_then_the_new_work_each_in_the_order_listed() {
    let log = Seen::default();
    let machine = Runtime::start(listen::Mode::Idle, listen::update, listen::work, Record(log.clone()));
    machine.send(listen::Ev::Go);
    tokio::time::sleep(MOMENT).await;
    let order = [listen::Fx::Kick(1), listen::Fx::Kick(2), listen::Fx::Listen(1), listen::Fx::Listen(2)];
    assert_eq!(seen(&log), order);
}

#[tokio::test(start_paused = true)]
async fn a_step_publishes_its_state_before_its_effects_and_new_work_are_handed_over() {
    use listen::{Ev, Fx, Mode};
    let (stream, log) = (Stream::default(), Seen::default());
    let machine = Runtime::start(Mode::Idle, listen::update, listen::work, Witness(stream.clone(), log.clone()));
    assert!(stream.set(machine.state()).is_ok());
    machine.send(Ev::Go);
    tokio::time::sleep(MOMENT).await;
    let each = [Fx::Kick(1), Fx::Kick(2), Fx::Listen(1), Fx::Listen(2)].map(|fx| (fx, Mode::Listening));
    assert_eq!(seen(&log), each, "update's effects and the new work each saw the state they came from");

    let (stream, log) = (Stream::default(), Seen::default());
    let restored = Runtime::start(Mode::Listening, listen::update, listen::work, Witness(stream.clone(), log.clone()));
    assert!(stream.set(restored.state()).is_ok());
    tokio::time::sleep(MOMENT).await;
    let each = [Fx::Listen(1), Fx::Listen(2)].map(|fx| (fx, Mode::Listening));
    assert_eq!(seen(&log), each, "the state a machine starts in is published before its work");
}

// ---------------------------------------------------------------- work is its own key, and is never stopped

#[tokio::test(start_paused = true)]
async fn owed_work_starts_once_and_new_work_starts_without_stopping_the_old() {
    let log = Seen::default();
    let machine = Runtime::start(1, counter::update, counter::work, counter::Writer(log.clone()));
    tokio::time::sleep(MOMENT).await;
    machine.send(counter::Ev::Set(1)); // a change to an equal state: it needs the same Write(1)
    machine.send(counter::Ev::Set(3)); // another value is other work
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(seen(&log), [counter::Fx::Write(1), counter::Fx::Write(3)]);
}

#[tokio::test(start_paused = true)]
async fn the_result_of_work_no_longer_needed_still_arrives() {
    let log = Seen::default();
    let machine = Runtime::start(1, counter::update, counter::work, counter::Writer(log.clone()));
    tokio::time::sleep(Duration::from_millis(10)).await;
    machine.send(counter::Ev::Set(2)); // 2 needs nothing: Write(1), 50 ms long, is no longer needed
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(machine.state().borrow().value, 1002, "Done(1) arrived after the state stopped needing it");
    assert_eq!(seen(&log), [counter::Fx::Write(1)]);
}

// ---------------------------------------------------------------- timers

#[tokio::test(start_paused = true)]
async fn a_timer_is_stopped_when_the_machine_leaves_its_state() {
    let machine = Runtime::start(wait::Wait::Armed, wait::update, wait::work, wait::handler());
    tokio::time::sleep(MOMENT).await;
    assert_eq!(alive_tasks(), 2, "the machine and its timer");
    machine.send(wait::Ev::Leave);
    tokio::time::sleep(MOMENT).await;
    assert_eq!(alive_tasks(), 1, "the timer of the state left is stopped");
    tokio::time::sleep(HOUR).await;
    assert_eq!(machine.state().borrow().value, wait::Wait::Left);
}

#[tokio::test(start_paused = true)]
async fn a_timer_counts_from_when_its_state_needs_it() {
    #[derive(Clone, Debug, PartialEq)]
    enum Ev {
        Fire,
    }
    #[derive(Clone, Debug, PartialEq)]
    enum Fx {
        Pause,
    }
    fn update(_: &bool, Ev::Fire: Ev) -> Next<bool, Fx> {
        to(true)
    }
    /// The timer, then work that holds the only thread while ten seconds pass.
    fn work(fired: &bool) -> Owed<Fx, Ev> {
        match fired {
            false => Owed::nothing().after(SECOND, Ev::Fire).run(Fx::Pause),
            true => Owed::nothing(),
        }
    }
    struct Pausing;
    impl Effects<Fx, Ev> for Pausing {
        fn run(&mut self, Fx::Pause: Fx, _: &Events<Ev>) {
            // A long pause before the timer's task first runs: the paused clock
            // moves on while this handler holds the only thread.
            let mut pause = std::pin::pin!(tokio::time::advance(10 * SECOND));
            let _ = pause.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        }
    }
    let armed = tokio::time::Instant::now();
    let machine = Runtime::start(false, update, work, Pausing);
    let mut states = machine.state();
    states.wait_for(|at| at.value).await.expect("the machine");
    assert_eq!(armed.elapsed(), 10 * SECOND, "due at 1 s, it fired as soon as its task ran");
}

// ---------------------------------------------------------------- the state stream

#[tokio::test(start_paused = true)]
async fn the_state_stream_keeps_the_latest_state_and_a_fact_that_stays_true() {
    let machine = Runtime::start(0, counter::update, counter::work, Record(Seen::default()));
    let mut states = machine.state();
    for n in [2, 4, 6, 8] {
        machine.send(counter::Ev::Set(n));
    }
    let fact = states.wait_for(|at| at.value >= 4).await.expect("the machine").clone();
    assert_eq!(fact, At { version: 4, value: 8 }, "the states between are not kept; the fact still holds");
}

#[tokio::test(start_paused = true)]
async fn the_version_counts_each_new_state_an_equal_one_too() {
    let machine = Runtime::start(2, counter::update, counter::work, Record(Seen::default()));
    machine.send(counter::Ev::Set(2)); // an equal value, but update gave a new state
    machine.send(counter::Ev::Set(4));
    tokio::time::sleep(MOMENT).await;
    assert_eq!(*machine.state().borrow(), At { version: 2, value: 4 });
}

mod watcher {
    //! A machine that waits for a fact in another machine's state.
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Watch {
        Idle,
        Waiting,
        Saw,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub enum Ev {
        Watch,
        Seen,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub enum Fx {
        AwaitTen,
    }

    pub fn update(watch: &Watch, event: Ev) -> Next<Watch, Fx> {
        match (watch, event) {
            (Watch::Idle, Ev::Watch) => to(Watch::Waiting),
            (Watch::Waiting, Ev::Seen) => to(Watch::Saw),
            (Watch::Waiting | Watch::Saw, Ev::Watch) | (Watch::Idle | Watch::Saw, Ev::Seen) => stay(),
        }
    }
    pub fn work(watch: &Watch) -> Owed<Fx, Ev> {
        match watch {
            Watch::Waiting => Owed::nothing().run(Fx::AwaitTen),
            Watch::Idle | Watch::Saw => Owed::nothing(),
        }
    }

    /// Waits on the other machine's state for a fact that stays true.
    pub struct Other(pub watch::Receiver<At<u32>>);
    impl Effects<Fx, Ev> for Other {
        fn run(&mut self, Fx::AwaitTen: Fx, events: &Events<Ev>) {
            let mut other = self.0.clone();
            events.spawn(async move {
                other.wait_for(|at| at.value >= 10).await.ok()?;
                Some(Ev::Seen)
            });
        }
    }
}

#[tokio::test(start_paused = true)]
async fn one_machine_learns_about_another_from_its_state() {
    let counter = Runtime::start(0, counter::update, counter::work, Record(Seen::default()));
    let watcher = Runtime::start(watcher::Watch::Idle, watcher::update, watcher::work, watcher::Other(counter.state()));
    watcher.send(watcher::Ev::Watch);
    tokio::time::sleep(MOMENT).await;
    assert_eq!(watcher.state().borrow().value, watcher::Watch::Waiting);
    counter.send(counter::Ev::Set(4));
    counter.send(counter::Ev::Set(12));
    tokio::time::sleep(MOMENT).await;
    assert_eq!(watcher.state().borrow().value, watcher::Watch::Saw);
}

// ---------------------------------------------------------------- when the machine is gone

#[tokio::test(start_paused = true)]
async fn when_the_machine_panics_its_state_stream_ends_and_its_timers_stop() {
    fn broken(_: &wait::Wait, _: wait::Ev) -> Next<wait::Wait, ()> {
        panic!("a bug in update")
    }
    let machine = Runtime::start(wait::Wait::Armed, broken, wait::work, wait::handler());
    let mut states = machine.state();
    tokio::time::sleep(MOMENT).await;
    assert_eq!(alive_tasks(), 2, "the machine and its timer");
    machine.send(wait::Ev::Leave);
    assert!(states.changed().await.is_err(), "whoever waits is told");
    tokio::time::sleep(MOMENT).await;
    assert_eq!(alive_tasks(), 0, "its timer stopped with it");
}

#[tokio::test(start_paused = true)]
async fn a_machine_ends_with_its_last_handle_and_the_others_go_on() {
    let kept = Runtime::start(1, counter::update, counter::work, counter::Writer(Seen::default()));
    let dropped = Runtime::start(0, counter::update, counter::work, Record(Seen::default()));
    let last = dropped.clone();
    let mut states = dropped.state();
    drop(dropped);
    last.send(counter::Ev::Set(2)); // one handle is left: the machine still runs
    states.changed().await.expect("still running");
    assert_eq!(states.borrow_and_update().value, 2);
    drop(last);
    assert!(states.changed().await.is_err(), "the last handle is gone, and the stream ended");
    tokio::time::sleep(SECOND).await;
    assert_eq!(kept.state().borrow().value, 1002, "the other machine went on: its write came back");
}

#[tokio::test(start_paused = true)]
async fn what_was_sent_before_the_last_handle_was_dropped_is_still_handled() {
    let log = Seen::default();
    let machine = Runtime::start(2, counter::update, counter::work, Record(log.clone()));
    let mut states = machine.state();
    machine.send(counter::Ev::Ping(1));
    machine.send(counter::Ev::Set(4));
    drop(machine); // before the machine's task has run at all
    while states.changed().await.is_ok() {}
    assert_eq!(seen(&log), [counter::Fx::Pong(1)]);
    assert_eq!(*states.borrow(), At { version: 1, value: 4 }, "then it ended");
}

#[tokio::test(start_paused = true)]
async fn events_do_not_keep_a_machine_alive_and_say_when_it_is_gone() {
    struct Keep(Arc<Mutex<Option<Events<counter::Ev>>>>);
    impl Effects<counter::Fx, counter::Ev> for Keep {
        fn run(&mut self, _: counter::Fx, events: &Events<counter::Ev>) {
            *self.0.lock().unwrap() = Some(events.clone());
        }
    }
    let kept = Arc::default();
    let machine = Runtime::start(2, counter::update, counter::work, Keep(Arc::clone(&kept)));
    machine.send(counter::Ev::Ping(1));
    tokio::time::sleep(MOMENT).await;
    let events = kept.lock().unwrap().clone().expect("the handler was handed Pong");
    assert!(events.send(counter::Ev::Ping(2)), "the machine runs");
    drop(machine);
    assert!(!events.send(counter::Ev::Ping(3)), "the machine is gone");
}

// ---------------------------------------------------------------- no recovery

#[tokio::test(start_paused = true)]
async fn work_that_panics_sends_nothing_and_the_machine_goes_on() {
    struct Failing(Seen<counter::Fx>);
    impl Effects<counter::Fx, counter::Ev> for Failing {
        fn run(&mut self, effect: counter::Fx, events: &Events<counter::Ev>) {
            self.0.lock().unwrap().push(effect.clone());
            if let counter::Fx::Write(n) = effect {
                events.spawn(async move {
                    tokio::time::sleep(MOMENT).await;
                    panic!("write {n} failed")
                });
            }
        }
    }
    let log = Seen::default();
    let machine = Runtime::start(1, counter::update, counter::work, Failing(log.clone()));
    tokio::time::sleep(SECOND).await;
    assert_eq!(*machine.state().borrow(), At { version: 0, value: 1 }, "nothing came back");
    machine.send(counter::Ev::Ping(5));
    tokio::time::sleep(MOMENT).await;
    assert_eq!(seen(&log), [counter::Fx::Write(1), counter::Fx::Pong(5)], "the machine still answers");
}

// ---------------------------------------------------------------- where a machine starts

#[test]
#[should_panic(expected = "there is no reactor running")]
fn starting_a_machine_outside_a_tokio_runtime_panics() {
    let _machine = Runtime::start(0, counter::update, counter::work, Record(Seen::default()));
}

#[test]
fn with_a_runtime_entered_a_machine_starts_and_send_needs_no_runtime() {
    let tokio = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().expect("a runtime");
    let machine = {
        let _entered = tokio.enter();
        Runtime::start(0, counter::update, counter::work, Record(Seen::default()))
    };
    machine.send(counter::Ev::Set(4)); // from plain synchronous code, as a command would
    let mut states = machine.state();
    let state = tokio.block_on(states.wait_for(|at| at.value == 4)).expect("the machine").clone();
    assert_eq!(state, At { version: 1, value: 4 });
}

#[test]
fn a_machine_whose_state_needs_a_timer_needs_the_time_driver() {
    let tokio = tokio::runtime::Builder::new_current_thread().build().expect("a runtime with no timers");
    let machine = {
        let _entered = tokio.enter();
        Runtime::start(wait::Wait::Armed, wait::update, wait::work, wait::handler())
    };
    let mut states = machine.state();
    // On its own thread, so a machine that does not end fails the test instead of hanging it.
    let (ended, end) = std_mpsc::channel();
    std::thread::spawn(move || ended.send(tokio.block_on(states.changed()).is_err()));
    assert_eq!(end.recv_timeout(10 * SECOND), Ok(true), "it panicked arming its timer, and its stream ended");
    drop(machine);
}

#[tokio::test(flavor = "multi_thread")]
async fn supervised_work_ends_in_an_outcome_a_panic_included() {
    assert_eq!(supervised(|| Ok(7)).await, Ok(7));
    assert_eq!(supervised(|| Err::<u8, _>("refused".to_string())).await, Err("refused".to_string()));
    assert_eq!(supervised(|| -> Result<u8, String> { panic!("inside the work") }).await, Err("the work panicked".to_string()));
}

#[test]
fn a_write_asked_earlier_that_comes_after_a_later_one_does_not_run() {
    let latest = Latest::default();
    let (first, second) = (latest.ask(), latest.ask());
    let ran = Mutex::new(Vec::new());
    latest.run(second, || ran.lock().unwrap().push(2));
    latest.run(first, || ran.lock().unwrap().push(1));
    assert_eq!(*ran.lock().unwrap(), [2], "the earlier write came last");
}

#[test]
fn writes_that_come_in_the_order_asked_all_run() {
    let latest = Latest::default();
    let asked = [latest.ask(), latest.ask(), latest.ask()];
    let ran = Mutex::new(Vec::new());
    for (n, at) in asked.into_iter().enumerate() {
        latest.run(at, || ran.lock().unwrap().push(n + 1));
    }
    assert_eq!(*ran.lock().unwrap(), [1, 2, 3]);
}

#[tokio::test(start_paused = true)]
async fn work_past_its_limit_has_no_answer_and_work_within_it_has_its_own() {
    let limit = Duration::from_secs(5);
    let started = tokio::time::Instant::now();
    let stuck = within(limit, std::future::pending::<Result<u8, String>>());
    // Only a guard against a hang: the limit is held by the moment it ends.
    let stuck = tokio::time::timeout(limit * 10, stuck).await;
    assert_eq!(stuck, Ok(Err("not done within 5 s".to_string())));
    assert_eq!(started.elapsed(), limit, "ended at its own limit");
    let late = within(limit, async {
        tokio::time::sleep(limit - Duration::from_millis(1)).await;
        Ok(7)
    });
    assert_eq!(
        late.await,
        Ok(7),
        "an answer just inside the limit is its own"
    );
    let refused = within(limit, async { Err::<u8, _>("refused".to_string()) });
    assert_eq!(refused.await, Err("refused".to_string()));
}

#![doc = include_str!("../README.md")]

use keepdeck_fsm::{Next, Owed, Work};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

mod reconciliation;
pub mod request;
mod timers;
pub use timers::Timers;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

/// Commit one event inline when a synchronous door (including Drop) must
/// finish the transition before returning. The caller serializes access and
/// handles the returned effects in order. Use Runtime for owed work or timers.
#[must_use]
pub fn step<S, E, F>(state: &mut S, event: E, update: fn(&S, E) -> Next<S, F>) -> Vec<F> {
    let next = update(state, event);
    if let Some(value) = next.state {
        *state = value;
    }
    next.effects
}

/// The feature's handler: its side that touches the world.
///
/// It is handed every effect — first those `update` asked for, then the new
/// work the state needs, each in the order listed — on the machine's own task,
/// one at a time. So it must not block: long work goes through
/// [`Events::spawn`], and its result comes back as an event.
pub trait Effects<F, E>: Send + 'static {
    fn run(&mut self, effect: F, events: &Events<E>);
}

/// The way back into the machine, for the handler and the work it starts.
///
/// It does not keep the machine alive: when the last [`Runtime`] handle is
/// dropped, the machine ends even while its work still runs. Only a `send`
/// in the middle of its call holds the mailbox open, for that call.
pub struct Events<E>(mpsc::WeakUnboundedSender<Mail<E>>);

impl<E> Clone for Events<E> {
    fn clone(&self) -> Self {
        Events(self.0.clone())
    }
}

impl<E: Send + 'static> Events<E> {
    /// Send the machine an event. False once the machine is gone, so work
    /// that keeps sending — a subscription — knows to stop.
    pub fn send(&self, event: E) -> bool {
        match self.0.upgrade() {
            Some(machine) => machine.send(Mail::Event(event)).is_ok(),
            None => false,
        }
    }

    /// Start long work. Its event, if it has one, arrives when it ends.
    ///
    /// Work that fails or panics sends nothing: the framework recovers
    /// nothing. A feature that must know turns the failure into an event of
    /// its own.
    pub fn spawn(&self, work: impl Future<Output = Option<E>> + Send + 'static) {
        let events = self.clone();
        tokio::spawn(async move {
            if let Some(event) = work.await {
                events.send(event);
            }
        });
    }
}

/// Blocking work under watch: it runs on tokio's blocking pool and always
/// ends in an outcome — its own result once it has really ended, or an error
/// when it panicked or was cancelled. A machine hears of work only through
/// the event the work sends, so a handler that runs blocking work through
/// this one still sends that event whatever happened. It recovers nothing:
/// the work is not retried, and nothing it did is taken back.
pub async fn supervised<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) if error.is_panic() => Err("the work panicked".into()),
        Err(_) => Err("the work was cancelled".into()),
    }
}

/// `work`, or why it has no answer once `limit` has passed. The work itself
/// is not stopped — blocking work cannot be — so what it still does lands
/// as it would have; only its answer is no longer waited for.
pub async fn within<T>(
    limit: std::time::Duration,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(limit, work)
        .await
        .unwrap_or_else(|_| Err(format!("not done within {} s", limit.as_secs())))
}

/// Writes that land latest-asked-last. Each write is numbered as it is
/// asked, and each runs as blocking work of its own — so two of them start
/// in no set order: unordered, a write asked earlier could land after a
/// later one and store what the later one replaced.
#[derive(Default)]
pub struct Latest {
    /// The number of the last write asked.
    asked: AtomicU64,
    /// The number of the last write that ran.
    ran: Mutex<u64>,
}

/// A write's place in the order writes were asked; only [`Latest::ask`]
/// gives one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Asked(u64);

impl Latest {
    /// The next write's place. Asked where the write is — on the handler,
    /// as its effect comes — and run later, wherever the work goes.
    pub fn ask(&self) -> Asked {
        Asked(self.asked.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Run `write`, asked at `asked`, unless a later one ran already; one at
    /// a time.
    pub fn run(&self, asked: Asked, write: impl FnOnce()) {
        let mut ran = self.ran.lock().unwrap_or_else(PoisonError::into_inner);
        if asked.0 > *ran {
            write();
            *ran = asked.0;
        }
    }
}

/// A state and its version: the number of times `update` gave a new state
/// since this machine started — an equal state counts too. A new start counts
/// from 0 again.
///
/// A reader that also fetches the state another way — a command, say — keeps
/// whichever copy has the higher version. Versions compare within one
/// machine's life only.
#[derive(Clone, Debug, PartialEq)]
pub struct At<T> {
    pub version: u64,
    pub value: T,
}

/// What reaches the machine's task: an event, or a timer with its arming.
enum Mail<E> {
    Event(E),
    Timer(u64),
}

/// What runs for one piece of owed work.
enum Live {
    /// Handed over; it is never stopped, so there is nothing to hold.
    Effect,
    /// Armed under this number, which its firing carries back.
    Timer(u64, JoinHandle<()>),
}

/// A running machine. Outside sees only its state: its effects go to the
/// feature's handler and nowhere else.
///
/// Handles are cheap to clone. Dropping the last one is the stop: the
/// machine still handles what was sent before, then ends, and with it the
/// stream of its states and its timers. An [`Events::send`] in the middle of
/// its call holds the mailbox open until it returns, so sends that overlap
/// the drop may still get in and stretch that drain.
pub struct Runtime<S, E> {
    mailbox: mpsc::UnboundedSender<Mail<E>>,
    state: watch::Receiver<At<S>>,
}

impl<S, E> Clone for Runtime<S, E> {
    fn clone(&self) -> Self {
        Runtime { mailbox: self.mailbox.clone(), state: self.state.clone() }
    }
}

impl<S, E> Runtime<S, E>
where
    S: Send + Sync + 'static,
    E: Clone + PartialEq + Send + 'static,
{
    /// Start a machine in `initial` on a task of its own; the work `initial`
    /// needs is handed over first.
    ///
    /// `update` and `work` are plain functions, not closures: they capture
    /// nothing, so the signature itself says they are pure.
    ///
    /// Call it where a tokio runtime is entered: the machine is a tokio task.
    /// A machine whose states need timers also needs that runtime's time
    /// driver; without it, the machine panics when it arms its first timer.
    pub fn start<F, X>(initial: S, update: fn(&S, E) -> Next<S, F>, work: fn(&S) -> Owed<F, E>, effects: X) -> Self
    where
        F: Clone + PartialEq + Send + 'static,
        X: Effects<F, E>,
    {
        Self::start_inner(initial, update, work, effects, None::<fn(&E) -> Option<()>>)
    }

    /// Start a machine whose timer events have an ordered key. Event keys
    /// must agree with event equality and distinguish all keyed events.
    /// Effects and timers without a key still use work equality.
    pub fn start_with_timer_key<F, X, K: Ord + 'static>(
        initial: S,
        update: fn(&S, E) -> Next<S, F>,
        work: fn(&S) -> Owed<F, E>,
        effects: X,
        event_key: fn(&E) -> Option<K>,
    ) -> Self
    where
        F: Clone + PartialEq + Send + 'static,
        X: Effects<F, E>,
    {
        Self::start_inner(initial, update, work, effects, Some(event_key))
    }

    fn start_inner<F, X, K: Ord + 'static>(
        initial: S,
        update: fn(&S, E) -> Next<S, F>,
        work: fn(&S) -> Owed<F, E>,
        mut effects: X,
        event_key: Option<fn(&E) -> Option<K>>,
    ) -> Self
    where
        F: Clone + PartialEq + Send + 'static,
        X: Effects<F, E>,
    {
        let (mailbox, mail) = mpsc::unbounded_channel();
        let (publish, state) = watch::channel(At { version: 0, value: initial });
        let events = Events(mailbox.downgrade());
        let mut ends = Ends { mail, publish };
        tokio::spawn(async move {
            let publish = &ends.publish;
            let mut started = Started::none();
            let owed = work(&publish.borrow().value);
            started.reconcile(owed, &mut effects, &events, event_key);
            while let Some(mail) = ends.mail.recv().await {
                let Some(event) = started.event_of(mail) else {
                    continue;
                };
                let next = update(&publish.borrow().value, event);
                let moved = next.state.is_some();
                if let Some(state) = next.state {
                    let version = publish.borrow().version + 1;
                    publish.send_replace(At { version, value: state });
                }
                // The effects of this event, in order; then what the new state needs.
                for effect in next.effects {
                    effects.run(effect, &events);
                }
                if moved {
                    let owed = work(&publish.borrow().value);
                    started.reconcile(owed, &mut effects, &events, event_key);
                }
            }
        });
        Runtime { mailbox, state }
    }

    /// Send the machine an event. Needs no tokio runtime, so a plain
    /// synchronous command can call it. False once the machine's task is
    /// gone: the event reached nobody. Whoever only tells may ignore it;
    /// [`request::Requester`] answers `NotSent` by it.
    pub fn send(&self, event: E) -> bool {
        self.mailbox.send(Mail::Event(event)).is_ok()
    }

    /// The stream of states: the latest one, then each change. It keeps only
    /// the latest, so a reader may miss the states in between; a fact that
    /// stays true once it is true cannot be missed. Ends when the machine's
    /// task is gone.
    ///
    /// A fresh receiver has seen nothing yet: its first `changed` returns at
    /// once if the state changed since the start. Wait for a fact with
    /// `wait_for`, or mark the current state seen first.
    ///
    /// A borrow of the state (`borrow`, or what `wait_for` returns) holds a
    /// lock the machine needs to publish its next state, so copy out what you
    /// need and let it go before anything awaits. In a spawned task a borrow
    /// held across an await does not compile: it is not `Send`. Where it does
    /// compile — under `block_on` — the machine blocks its thread at its next
    /// publish, and a one-thread runtime stops whole.
    pub fn state(&self) -> watch::Receiver<At<S>> {
        self.state.clone()
    }
}

/// The machine's task's two ends: the mailbox it reads and the stream of
/// states it publishes. However the task ends — its last handle dropped, or a
/// panic — the mailbox closes BEFORE the stream does, so whoever sees the
/// stream end finds every send refused: an event sent after the machine is
/// gone reaches nobody and says so, never "sent, and not answered".
struct Ends<S, E> {
    mail: mpsc::UnboundedReceiver<Mail<E>>,
    publish: watch::Sender<At<S>>,
}

impl<S, E> Drop for Ends<S, E> {
    fn drop(&mut self) {
        self.mail.close();
    }
}

/// The owed work that runs now, and the number of the last timer armed. Its
/// timers stop when it is dropped — when the machine ends, by a panic too.
struct Started<F, E> {
    work: Vec<(Work<F, E>, Live)>,
    armings: u64,
}

impl<F, E> Started<F, E>
where
    F: Clone + PartialEq,
    E: Clone + PartialEq + Send + 'static,
{
    fn none() -> Self {
        Started { work: Vec::new(), armings: 0 }
    }

    /// The event a piece of mail brings: an event as sent; a timer's event
    /// only if its arming still runs — the firing of a state already left, or
    /// of an earlier arming, is dropped.
    fn event_of(&self, mail: Mail<E>) -> Option<E> {
        match mail {
            Mail::Event(event) => Some(event),
            Mail::Timer(arming) => self.work.iter().find_map(|(work, live)| match (work, live) {
                (Work::After(_, event), Live::Timer(armed, _)) if *armed == arming => Some(event.clone()),
                (Work::After(..) | Work::Run(_), Live::Timer(..) | Live::Effect) => None,
            }),
        }
    }

    /// Keep what runs equal to what is owed (`keep_owed`). An effect no longer
    /// owed is left to finish, and its result still comes back. A timer no
    /// longer owed is stopped; a firing already on its way is dropped by its
    /// arming (see `event_of`). A timer counts from here, not from when its task
    /// first runs.
    fn reconcile<X: Effects<F, E>, K: Ord>(
        &mut self,
        owed: Owed<F, E>,
        effects: &mut X,
        events: &Events<E>,
        event_key: Option<fn(&E) -> Option<K>>,
    ) {
        let armings = &mut self.armings;
        let stop = |live: &Live| {
            if let Live::Timer(_, timer) = live {
                timer.abort();
            }
        };
        let start = |work: &Work<F, E>| match work {
            Work::Run(effect) => {
                effects.run(effect.clone(), events);
                Live::Effect
            }
            Work::After(delay, _) => {
                *armings += 1;
                let (arming, machine) = (*armings, events.0.clone());
                let due = tokio::time::sleep(*delay);
                Live::Timer(
                    arming,
                    tokio::spawn(async move {
                        due.await;
                        if let Some(machine) = machine.upgrade() {
                            let _ = machine.send(Mail::Timer(arming));
                        }
                    }),
                )
            }
        };
        if let Some(event_key) = event_key {
            reconciliation::keep_owed_by_timer_key(&mut self.work, owed, event_key, stop, start);
        } else {
            keep_owed(&mut self.work, owed.into_iter().collect(), stop, start);
        }
    }
}

/// The runtime's rule for owed work, for every runner — this task's, and
/// [`Timers`] for a machine run off it: work still owed goes on untouched, so
/// a timer is not restarted and one that fired does not fire again; work no
/// longer owed leaves, what ran it handed to `stop`; new work is started by
/// `start`, in the order it is owed.
fn keep_owed<W: PartialEq, L>(
    running: &mut Vec<(W, L)>,
    owed: Vec<W>,
    mut stop: impl FnMut(&L),
    mut start: impl FnMut(&W) -> L,
) {
    running.retain(|(work, live)| {
        let kept = owed.contains(work);
        if !kept {
            stop(live);
        }
        kept
    });
    for work in owed {
        if running.iter().any(|(already, _)| *already == work) {
            continue;
        }
        let live = start(&work);
        running.push((work, live));
    }
}

impl<F, E> Drop for Started<F, E> {
    fn drop(&mut self) {
        for (_, live) in &self.work {
            if let Live::Timer(_, timer) = live {
                timer.abort();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! A timer's firing, put in the mailbox directly: the queue a race makes,
    //! made exact.
    use super::*;
    use keepdeck_fsm::{stay, to};
    use std::time::Duration;

    #[test]
    fn inline_effects_are_returned_even_when_state_does_not_change() {
        let mut state = 0;
        assert_eq!(step(&mut state, 5, |_, n| to(n).run(1).run(2)), [1, 2]);
        assert_eq!(step(&mut state, (), |_, _| stay().run(3)), [3]);
        assert_eq!(state, 5);
    }

    const SECOND: Duration = Duration::from_secs(1);

    #[derive(Clone, Debug, PartialEq)]
    enum Wait {
        Armed,
        Left,
        Fired,
    }
    #[derive(Clone, Debug, PartialEq)]
    enum Ev {
        Leave,
        Back,
        Fire,
    }

    fn update(wait: &Wait, event: Ev) -> Next<Wait, ()> {
        match (wait, event) {
            (Wait::Armed, Ev::Leave) => to(Wait::Left),
            (Wait::Left, Ev::Back) => to(Wait::Armed),
            (Wait::Armed | Wait::Left, Ev::Fire) => to(Wait::Fired),
            (Wait::Left | Wait::Fired, Ev::Leave) | (Wait::Armed | Wait::Fired, Ev::Back) | (Wait::Fired, Ev::Fire) => stay(),
        }
    }
    fn work(wait: &Wait) -> Owed<(), Ev> {
        match wait {
            Wait::Armed => Owed::nothing().after(SECOND, Ev::Fire),
            Wait::Left | Wait::Fired => Owed::nothing(),
        }
    }
    struct Nothing;
    impl Effects<(), Ev> for Nothing {
        fn run(&mut self, (): (), _: &Events<Ev>) {}
    }

    /// A real firing that reached the mailbox before its state was left:
    /// when the machine gets to it, the state no longer needs the timer.
    #[tokio::test(start_paused = true)]
    async fn a_timer_that_fires_while_its_state_is_being_left_is_dropped() {
        let (mailbox, mut mail) = mpsc::unbounded_channel();
        let events = Events(mailbox.downgrade());
        let mut started = Started::none();
        started.reconcile(work(&Wait::Armed), &mut Nothing, &events, None::<fn(&Ev) -> Option<()>>);
        let firing = mail.recv().await.expect("the timer fired");
        started.reconcile(work(&Wait::Left), &mut Nothing, &events, None::<fn(&Ev) -> Option<()>>);
        assert_eq!(started.event_of(firing), None);
    }

    struct Recorded(Vec<f64>);

    impl Effects<f64, u8> for Recorded {
        fn run(&mut self, effect: f64, _: &Events<u8>) {
            self.0.push(effect);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn reordering_many_timers_keeps_their_deadlines_and_retires_changed_armings() {
        let (mailbox, mut mail) = mpsc::unbounded_channel();
        let events = Events(mailbox.downgrade());
        let mut started = Started::none();
        let mut recorded = Recorded(Vec::new());
        let key: fn(&u8) -> Option<u8> = |&event| (event != u8::MAX).then_some(event);
        let timer = |event| Work::After(SECOND, event);
        let initial = Owed::nothing().run(1.0).with_work_by_timer_key((0..20).chain([u8::MAX]).map(timer), key);
        let armed_at = tokio::time::Instant::now();
        started.reconcile(initial, &mut recorded, &events, Some(key));
        tokio::time::advance(SECOND / 2).await;

        let changed = (0..20).rev().filter(|&event| !matches!(event, 3 | 8)).map(timer).chain([
            Work::After(2 * SECOND, 8),
            Work::Run(2.0),
            timer(23),
            timer(u8::MAX),
            timer(22),
            Work::Run(1.0),
            timer(23),
        ]);
        let owed = Owed::nothing().with_work_by_timer_key(changed, key);
        started.reconcile(owed, &mut recorded, &events, Some(key));

        assert_eq!(recorded.0, [1.0, 2.0]);
        let armings: Vec<_> = started.work.iter().filter_map(|(work, live)| {
            match (work, live) {
                (Work::After(_, event), Live::Timer(armed, _)) => Some((*event, *armed)),
                _ => None,
            }
        }).collect();
        let expected: Vec<_> = (0..20).filter(|&event| !matches!(event, 3 | 8))
            .map(|event| (event, u64::from(event) + 1))
            .chain([(u8::MAX, 21), (8, 22), (23, 23), (22, 24)])
            .collect();
        assert_eq!(armings, expected);
        assert_eq!(started.event_of(Mail::Timer(4)), None);
        assert_eq!(started.event_of(Mail::Timer(9)), None);
        let firing = mail.recv().await.expect("a kept timer fired");
        assert!(started.event_of(firing).is_some());
        assert!(tokio::time::Instant::now() < armed_at + SECOND + SECOND / 2);
    }

    /// An event left in the mailbox when the machine ends, which says — as
    /// the mailbox drops it — whether the stream of states had ended first.
    struct Witness {
        states: watch::Receiver<At<()>>,
        seen: std::sync::Arc<std::sync::Mutex<Vec<bool>>>,
    }

    impl Drop for Witness {
        fn drop(&mut self) {
            self.seen.lock().unwrap().push(self.states.has_changed().is_err());
        }
    }

    /// Whoever sees the stream of states end must find the mailbox gone:
    /// an event still in it is dropped while the stream stands.
    #[test]
    fn the_mailbox_is_gone_before_the_stream_of_states_ends() {
        let seen = std::sync::Arc::default();
        let (publish, mut states) = watch::channel(At { version: 0, value: () });
        states.borrow_and_update();
        let (mailbox, mail) = mpsc::unbounded_channel();
        assert!(mailbox.send(Mail::Event(Witness { states, seen: std::sync::Arc::clone(&seen) })).is_ok());
        drop(Ends { mail, publish });
        assert!(mailbox.is_closed());
        assert_eq!(*seen.lock().unwrap(), [false], "the stream of states ended over a live mailbox");
    }

    /// The machine's first timer is armed under 1, so its firing carries 1.
    #[tokio::test(start_paused = true)]
    async fn a_stale_timer_is_dropped_while_the_same_timer_is_needed_again() {
        let machine = Runtime::start(Wait::Armed, update, work, Nothing);
        machine.send(Ev::Leave);
        machine.send(Ev::Back); // the same timer is needed again, under arming 2
        machine.mailbox.send(Mail::Timer(1)).expect("the machine"); // arming 1 fired, behind both
        tokio::time::sleep(SECOND / 2).await;
        assert_eq!(machine.state().borrow().value, Wait::Armed, "the firing of arming 1 was dropped");
        tokio::time::sleep(SECOND).await;
        assert_eq!(machine.state().borrow().value, Wait::Fired, "arming 2 fired");
    }
}

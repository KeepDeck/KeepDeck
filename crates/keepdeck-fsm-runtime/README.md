# keepdeck-fsm-runtime

Runs a machine written against `keepdeck-fsm` (`crates/keepdeck-fsm`): on a
tokio task of its own, with the feature's handler, its timers and the stream
of its states. A feature's rules — its crate's `domain` — never name this
crate. Its `infrastructure` does: the handler is there, and it runs the
machine here; the feature's timing tests use it too.

What a machine is, and how to write `update` and `work`, is in the README of
`keepdeck-fsm`.

## When not to use it

- In a feature's `domain`. The rules depend on `keepdeck-fsm` only; the
  runtime is for the `infrastructure` that runs them.
- To test rules. `update` and `work` are plain functions, tested with no
  runtime.
- Where no tokio runtime is entered. `start` spawns the machine's task, so it
  belongs inside the app's async runtime.

What a machine itself is not for — UI decisions, recovery after a failure —
is in the README of `keepdeck-fsm`.

## Starting a machine

```text
Runtime::start(initial, update, work, handler) -> Runtime<State, Event>
machine.send(event)       an event, from anywhere; needs no tokio runtime
machine.state()           the stream of states: At { version, value }
```

- Call `start` where a tokio runtime is entered — in the app, inside its async
  runtime. The machine is a tokio task, so `start` panics from plain
  synchronous code. A machine whose states need timers also needs that
  runtime's time driver: without it, the machine panics when it arms its
  first timer. `send` needs no runtime: a synchronous command may call it.
- The machine starts in `initial` and first does the work `initial` needs. A
  machine restored after a restart does the work of its restored state again.
- A machine is one complete unit of logic (see `keepdeck-fsm`'s "What it is
  for"); a feature may run several. Handles are cheap to clone. Whoever owns
  the machine's lifetime owns a handle, and dropping the last one is the stop:
  the machine still handles what was sent before, then ends, and its state
  stream and timers end with it. An `Events::send` in the middle of its call
  holds the mailbox open until it returns, so sends that overlap the drop may
  still get in and stretch that drain.

## The handler

The handler is the feature's side that touches the world: processes, files,
the network, the answer to whoever asked. It implements one method:

```text
fn run(&mut self, effect: Effect, events: &Events<Event>)
```

It is handed every effect — first those `update` asked for, then the new work
the state needs, each in the order listed — on the machine's own task, one at
a time. So it must not block. Long work goes through `events.spawn`: the
future runs on its own task, and the event it returns, if any, comes back to
the machine. Work that keeps sending — a subscription — calls `events.send`
and stops when it returns false: the machine is gone. Blocking work goes
through `supervised`: it runs on tokio's blocking pool and always ends in an
outcome — its own, or an error when it panicked or was cancelled — so the
event it owes the machine is sent whatever happened. Work that may never
answer — a read that hangs — goes through `within` as well: past its limit
it ends in an error, while the work itself goes on and its answer is no
longer waited for.

Writes that replace one another — a file saved again and again — go through
`Latest`: each write is numbered by `latest.ask()` as it is asked, and a
write asked earlier that comes after a later one does not run. Two pieces of blocking
work start in no set order, so without it the earlier could land last.

```text
let asked = latest.ask()        on the handler, as the effect comes
latest.run(asked, || write())   in the work: runs unless a later write ran already
```

A request that needs an answer gets it as an effect of the feature: `update`
asks for it, and the handler delivers it to whoever is waiting.

## Request-reply

A machine serves no requests. A caller at the edge that waits for one reply
— a Tauri command, an MCP call — goes through `request`, the way RPC over a
broker does (RabbitMQ's `reply_to` and `correlation_id`):

```text
Requester::new(machine, pending, mint)  mint: the feature's id from a count
requester.request(|id| Event::…{ id, … }) -> Response<A>
requester.send(event) -> bool           an event that needs no reply
pending.complete(id, reply) -> bool     the handler, on the reply effect
```

- The id is the feature's own type, made by `mint` — a tuple struct's
  constructor will do — so the feature's domain names it without naming this
  crate. The event carries it in; the machine's reply effect carries it out.
- The pending reply is registered before the event is sent, so a reply never
  comes first. A caller that stops waiting takes its pending reply with it;
  the event already sent is not taken back, and its reply then finds nobody
  (`complete` answers false).
- `Response` is `Replied(A)` — a refusal with its code included — `NotSent`
  when the event reached no machine, or `Unanswered` when the machine went
  after the send without replying.

## The state stream

`state()` is a tokio `watch` of `At { version, value }`. The version counts
each new state `update` gave since this start — an equal one too — and does
not move when `update` keeps the state. A new start counts from 0 again, so
versions compare within one machine's life.

The stream keeps only the latest state, so a reader may miss the states in
between. A fact that stays true once it is true cannot be missed: wait for
the fact (`wait_for`), not for a change. Another feature that needs to know
about this one looks for such a fact in its state; the machine has no other
output. A reader that also fetches the state another way — a UI that
subscribes and then asks by a command — keeps the copy with the higher
version.

When the machine's task is gone — the last handle dropped, or a panic — the
stream ends, and whoever waits on it is told.

A receiver from `state()` has seen nothing yet: its first `changed()` returns
at once if the state changed since the start. Wait for a fact with
`wait_for`, or mark the current state seen with `borrow_and_update()` first.

A borrow of the state — `borrow()`, or what `wait_for` returns — holds a lock
the machine needs to publish its next state. Copy out what you need and let
the borrow go before anything awaits. In a spawned task the mistake does not
compile: a borrow is not `Send`. The two readers below differ only in that;
the first compiles, the second does not:

```rust,no_run
use keepdeck_fsm_runtime::Runtime;

fn read(machine: &Runtime<u32, ()>) {
    let states = machine.state();
    tokio::spawn(async move {
        let value = states.borrow().value; // copied out: the borrow ends here
        tokio::task::yield_now().await;
        value
    });
}
```

```rust,compile_fail
use keepdeck_fsm_runtime::Runtime;

fn read(machine: &Runtime<u32, ()>) {
    let states = machine.state();
    tokio::spawn(async move {
        let state = states.borrow(); // held across the await
        tokio::task::yield_now().await;
        state.value
    });
}
```

Where it does compile — a test's own body under `block_on` — the machine
blocks its thread at its next publish, and on a one-thread runtime that stops
everything, the reader included.

## An example

A fetch with a deadline: the state needs the request sent and a timer, and
whichever comes first wins. Each fetch gets the next request number, so an
answer names the fetch it belongs to, and a late one changes nothing. The
handler fakes the network with a delay.

```rust
use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_fsm_runtime::{Effects, Events, Runtime};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
enum State {
    Idle,
    Fetching { request: u32 },
    Got { request: u32, body: String },
    TimedOut { request: u32 },
}

impl State {
    fn last_request(&self) -> u32 {
        match *self {
            State::Idle => 0,
            State::Fetching { request } | State::Got { request, .. } | State::TimedOut { request } => request,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Event {
    Fetch,
    Fetched(u32, String),
    Deadline(u32),
}

#[derive(Clone, Debug, PartialEq)]
enum Effect {
    Get(u32),
}

const DEADLINE: Duration = Duration::from_secs(10);

fn update(state: &State, event: Event) -> Next<State, Effect> {
    match (state, event) {
        (State::Fetching { .. }, Event::Fetch) => stay(),
        (State::Idle | State::Got { .. } | State::TimedOut { .. }, Event::Fetch) => {
            to(State::Fetching { request: state.last_request() + 1 })
        }
        (&State::Fetching { request }, Event::Fetched(of, body)) if of == request => to(State::Got { request, body }),
        (&State::Fetching { request }, Event::Deadline(of)) if of == request => to(State::TimedOut { request }),
        // The answer or the deadline of an earlier fetch changes nothing.
        (_, Event::Fetched(..) | Event::Deadline(_)) => stay(),
    }
}

fn work(state: &State) -> Owed<Effect, Event> {
    match *state {
        State::Fetching { request } => Owed::nothing().run(Effect::Get(request)).after(DEADLINE, Event::Deadline(request)),
        State::Idle | State::Got { .. } | State::TimedOut { .. } => Owed::nothing(),
    }
}

/// The handler. Here the network takes 15 s to answer the first fetch, and
/// 8 s after that.
struct Network;

impl Effects<Effect, Event> for Network {
    fn run(&mut self, Effect::Get(request): Effect, events: &Events<Event>) {
        let delay = Duration::from_secs(if request == 1 { 15 } else { 8 });
        events.spawn(async move {
            tokio::time::sleep(delay).await;
            Some(Event::Fetched(request, format!("body {request}")))
        });
    }
}

// Paused time: the timers run at once, and the test is exact.
#[tokio::main(flavor = "current_thread", start_paused = true)]
async fn main() {
    let machine = Runtime::start(State::Idle, update, work, Network);
    let mut states = machine.state();

    // The first fetch loses to its deadline, at 10 s.
    machine.send(Event::Fetch);
    states.wait_for(|at| at.value == State::TimedOut { request: 1 }).await.expect("the machine");

    // The second starts at once. At 15 s the first one's answer arrives, and
    // changes nothing.
    machine.send(Event::Fetch);
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(machine.state().borrow().value, State::Fetching { request: 2 });

    // At 18 s its own answer does. The state is copied out of the borrow.
    let got = states.wait_for(|at| matches!(at.value, State::Got { .. })).await.expect("the machine").clone();
    assert_eq!(got.value, State::Got { request: 2, body: "body 2".into() });
    assert_eq!(got.version, 4, "Fetching, TimedOut, Fetching, Got");
}
```

## A machine run off the runtime

A machine whose effects must run on one thread — they touch what lives
there — is stepped by that thread itself: `update`, the effects carried out
in order, then `work` owed again. Its
timers are kept by `Timers`, by the rule this task keeps its own work by: a
timer owed again goes on and is not restarted, a new one counts from when it
is first owed, one no longer owed is dropped, and one that fired does not
fire again while it stays owed. It is plain bookkeeping on instants handed
in — no task, no thread, no clock — and it takes only timers.

```text
Timers::default()               none owed
timers.owe(work(&state), now)   after each step
timers.next() -> Option<Instant>   when to wake
timers.due(now) -> Option<Event>   one fired event at a time, soonest first;
                                   work owed again after each
```

Its tests are beside it, in `src/timers/tests.rs`, on explicit instants.

## Rules

Each rule has a test named after it, in `tests/rules.rs` — or in
`src/lib.rs` where the test builds the mailbox a race would leave, exactly,
instead of waiting for threads to race. The rules for writing `update` and `work`
are in the README of `keepdeck-fsm`.

| Rule | Why | Test |
|---|---|---|
| A step hands over `update`'s effects in the order listed, then the new work the state needs, in the order listed. "Started earlier" gives order; "finished earlier" holds only by cause | The hand-over is synchronous so that the order holds; the work finishes asynchronously | `a_step_hands_over_updates_effects_then_the_new_work_each_in_the_order_listed` |
| A step publishes its new state before it hands over its effects and its new work; a machine publishes the state it starts in before its first work | Whoever the handler asks when it is handed an effect sees the state that effect came from, or a later one — a fact the step made true is already visible | `a_step_publishes_its_state_before_its_effects_and_new_work_are_handed_over` |
| An event may change no state and still do its effects; the version moves only with a change | A command that does something without changing anything needs no fake state | `an_event_that_changes_no_state_still_does_its_effect_once` |
| A machine started in a state does that state's work | Whatever the state needs is done whenever the machine is in it, a restart included | `a_machine_started_in_a_state_does_its_work` |
| Work is started once while an equal piece is owed; new work starts without stopping the old | A piece of work's value is its key | `owed_work_starts_once_and_new_work_starts_without_stopping_the_old` |
| Work is never stopped, even when no state needs it any more; its result, if it has one, still arrives | Some work cannot be stopped halfway | `the_result_of_work_no_longer_needed_still_arrives` |
| A timer counts from when its state needs it. It is stopped when the machine leaves the states that need it, and its event arrives only if its arming is the current one | A firing can queue up behind the event that left its state, and a state entered again arms a new timer | `a_timer_counts_from_when_its_state_needs_it`, `a_timer_is_stopped_when_the_machine_leaves_its_state`, `a_timer_that_fires_while_its_state_is_being_left_is_dropped` and `a_stale_timer_is_dropped_while_the_same_timer_is_needed_again` (both `src/lib.rs`) |
| The state stream keeps only the latest state; a fact that stays true is not missed | The stream is "how things are now", not a log of changes | `the_state_stream_keeps_the_latest_state_and_a_fact_that_stays_true` |
| The version counts each new state `update` gives — an equal one too — from 0 at each start | A reader that also fetches the state by a command keeps the higher version, within one machine's life | `the_version_counts_each_new_state_an_equal_one_too` |
| A borrow of the state is not held across an await | It holds the lock the machine publishes under: held across an await, it stops the machine. In a spawned task it does not compile | the two doctests in "The state stream" |
| Outside sees only the state. Effects go to the handler only; another feature learns about this one from its state | One output: nothing needs a second stream | `one_machine_learns_about_another_from_its_state` |
| Dropping the last handle is the stop: what was sent before is still handled, then the machine ends. When its task is gone, by a panic too, its state stream ends and its timers stop; the other machines go on. `Events` do not keep a machine alive | Otherwise whoever waits would wait for ever, and a dead machine's timers would sleep on | `what_was_sent_before_the_last_handle_was_dropped_is_still_handled`, `a_machine_ends_with_its_last_handle_and_the_others_go_on`, `when_the_machine_panics_its_state_stream_ends_and_its_timers_stop`, `events_do_not_keep_a_machine_alive_and_say_when_it_is_gone` |
| The framework recovers nothing. Work that fails or panics sends nothing; a feature that must know turns the failure into an event of its own. A panic in the machine is the app's concern | Recovery belongs to the feature that needs it, not to every feature | `work_that_panics_sends_nothing_and_the_machine_goes_on` |
| Blocking work run through `supervised` always ends in an outcome: its own result, or an error when it panicked or was cancelled | A machine hears of work only through the event the work sends: work that panicked must still let the handler send it | `supervised_work_ends_in_an_outcome_a_panic_included` |
| Work run `within` a limit ends in an error once the limit has passed; within it, in its own outcome | A read that hangs would leave its machine waiting for ever; the work is not stopped, only no longer waited for | `work_past_its_limit_has_no_answer_and_work_within_it_has_its_own` |
| Writes run through `Latest` land latest-asked-last, numbered by `ask` in the order asked: a write asked earlier that comes after a later one does not run; writes that come in the order asked all run | Each write is blocking work of its own, and two of them start in no set order: unordered, a write asked earlier could store what a later one replaced | `a_write_asked_earlier_that_comes_after_a_later_one_does_not_run`, `writes_that_come_in_the_order_asked_all_run` |
| `start` needs an entered tokio runtime, with its time driver if the states need timers; `send` needs none | The machine is a tokio task; a command may be synchronous. A missing time driver fails the machine, not quietly one deadline | `starting_a_machine_outside_a_tokio_runtime_panics`, `with_a_runtime_entered_a_machine_starts_and_send_needs_no_runtime`, `a_machine_whose_state_needs_a_timer_needs_the_time_driver` |

## Testing a feature's timing

A feature tests its rules as plain functions (see `keepdeck-fsm`). Timing — a
timer, an answer that comes late, the order of a step — is tested on this
runtime under tokio's paused time, as the example above does: timers fire at
once, in order, and the test is exact. A race between a timer and an event is
this runtime's own rule, held by its tests: a feature has none of its own to
test.

The feature crate depends on the runtime for its `infrastructure`, and its
timing tests need tokio's test utilities:

```toml
[dependencies]
keepdeck-fsm-runtime = { path = "../keepdeck-fsm-runtime" }

[dev-dependencies]
tokio = { version = "1", features = ["macros", "rt", "test-util"] }
```

```sh
cargo test -p keepdeck-fsm-runtime
```

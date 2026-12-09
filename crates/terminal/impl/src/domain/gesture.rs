//! The scroll gesture: which view a gesture scrolls, by how much, and how
//! fast that view glides on once the gesture ends.
//!
//! - **The claim.** The scroll source reads every scroll event of the
//!   window and decides nothing; only the page knows what lies under the
//!   pointer, and it claims a gesture for a view when its wheel event lands
//!   on that view's hole. Until the claim the gesture's inputs are held, and
//!   with it they are replayed in order. The page hears a wheel event only
//!   for a movement, so a claim that comes before the gesture has moved
//!   answers an earlier gesture — the system's momentum after a glide keeps
//!   the page claiming — and binds nothing. A gesture that ends unclaimed
//!   was the page's own: its inputs go.
//! - **The binding.** A claimed gesture scrolls its view until it ends, and
//!   the glide after it until the glide is over: a claim for another view
//!   meanwhile changes nothing.
//! - **The end.** A gesture with phases (a trackpad) ends with its `Ended`;
//!   one without (a wheel) after [`GESTURE_END_TIMEOUT`] of silence. Its
//!   speed is its last movement's ([`scroll::record`]); an `Ended`'s own
//!   delta, nothing as a rule, does not replace it — but a gesture that
//!   stood still longer than that silence before it ended has no speed
//!   left. Fast enough, the view glides on ([`scroll::momentum`]).
//!   A touch or a start that does not follow the touch it began with opens
//!   a new gesture: the one before lost its end on the way (the app was
//!   left, a menu took the events) — held, its inputs go; bound, it ends
//!   at rest, with no glide.
//! - **Our own inertia.** The system's momentum events are ignored: the
//!   glide is ours, and any new gesture halts it.
//!
//! A scroll goes as far as [`scroll::amount`] says for the modifiers held,
//! and its speed is measured on that amount; whether the view scrolls, and
//! so glides, is the screen's to say, not the gesture's. Deltas keep the
//! scroll event's sign: positive toward older output. Time is the inputs'
//! own, the system's uptime; the machine's two timers — the silence and the
//! glide's end — are fired back to it as events.

#[cfg(test)]
mod tests;

use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_vt::Mods;
use serde::Deserialize;
use ts_rs::TS;

use super::layout::ViewId;
use super::scroll::{self, Sample, GESTURE_END_TIMEOUT};

/// A scroll event's phase, of the gesture or of the system's momentum
/// after it, as AppKit reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    None,
    MayBegin,
    Began,
    Changed,
    Stationary,
    Ended,
    Cancelled,
}

/// One scroll event of the window, as the scroll source reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollInput {
    /// The vertical movement in points, positive toward older output.
    pub delta_px: f64,
    /// The device gives points (a trackpad), not a wheel's lines.
    pub precise: bool,
    /// The gesture's phase: `None` for a wheel, and during the system's
    /// momentum.
    pub phase: Phase,
    /// The system's momentum's phase: `None` outside it.
    pub momentum_phase: Phase,
    /// When it happened, on the system's uptime clock.
    pub at: Duration,
    /// The modifiers held.
    pub mods: Mods,
}

/// The pointer over a view, in CSS px from the view's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct CssPoint {
    pub x: f64,
    pub y: f64,
}

/// A timer's attempt: what its event names.
pub use super::attempt::Attempt;

/// The window's scroll gesture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gesture {
    stage: Stage,
    /// The attempt the stage's timer names; the last one given.
    attempt: Attempt,
}

/// Where the gesture is.
#[derive(Clone, Debug, Default, PartialEq)]
enum Stage {
    /// No gesture.
    #[default]
    Idle,
    /// A gesture no view has claimed yet: its inputs, in order.
    Waiting { held: Vec<ScrollInput> },
    /// A gesture scrolling its view.
    Bound(Bound),
    /// The view a gesture scrolled glides on; `lasts` from the gesture's
    /// end.
    Gliding { view: ViewId, lasts: Duration },
}

/// A claimed gesture: its view, the pointer over it, its last movement's
/// speed and its last input.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bound {
    view: ViewId,
    point: CssPoint,
    sample: Option<Sample>,
    last: ScrollInput,
}

/// What reaches the gesture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A scroll event of the window.
    Input(ScrollInput),
    /// The page claims the gesture for `view`, the pointer at `point`.
    Claim { view: ViewId, point: CssPoint },
    /// The silence timer: a gesture with no phases has ended.
    Silence(Attempt),
    /// The glide's timer: it is over.
    TailOver(Attempt),
}

/// What the gesture asks of its view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    /// Scroll `view` by `by` points, the pointer at `point` with `mods`
    /// held, at `at`.
    Scroll {
        view: ViewId,
        by: f64,
        point: CssPoint,
        mods: Mods,
        at: Duration,
    },
    /// `view` glides on from `at` at `v` points a second.
    Glide { view: ViewId, v: f64, at: Duration },
    /// `view`'s glide stops at `at`.
    Halt { view: ViewId, at: Duration },
}

impl Gesture {
    fn new(stage: Stage, attempt: Attempt) -> Gesture {
        Gesture { stage, attempt }
    }
}

/// What `event` does to the gesture, and the effects it asks for, in order.
/// Every effect comes from here; [`work`] owes only timers.
pub fn update(state: &Gesture, event: Event) -> Next<Gesture, Effect> {
    let attempt = state.attempt;
    match (&state.stage, event) {
        // The system's own inertia, in any stage: the glide is ours.
        (_, Event::Input(input)) if input.momentum_phase != Phase::None => stay(),
        (Stage::Idle, Event::Input(input)) => begin(input, attempt, Vec::new()),
        // The gesture before lost its end: held, its inputs go; bound, it
        // ends at rest. This input begins the next one.
        (Stage::Waiting { held }, Event::Input(input))
            if held.last().is_some_and(|last| opens_anew(last, &input)) =>
        {
            begin(input, attempt, Vec::new())
        }
        (Stage::Bound(bound), Event::Input(input)) if opens_anew(&bound.last, &input) => {
            begin(input, attempt, Vec::new())
        }
        (Stage::Waiting { held }, Event::Input(input)) => match input.phase {
            // Unclaimed to its end: the page's gesture, not a view's.
            Phase::Ended | Phase::Cancelled => to(Gesture::new(Stage::Idle, attempt)),
            Phase::None | Phase::MayBegin | Phase::Began | Phase::Changed | Phase::Stationary => {
                let held = held.iter().copied().chain([input]).collect();
                to(Gesture::new(Stage::Waiting { held }, attempt.next()))
            }
        },
        (Stage::Waiting { held }, Event::Claim { view, point }) => {
            let Some(first) = held.first() else {
                return to(Gesture::new(Stage::Idle, attempt));
            };
            if !held.iter().any(|input| input.delta_px != 0.0) {
                // A claim of an earlier gesture's, late: this one has not
                // moved, and the page has heard nothing of it yet.
                return stay();
            }
            // The held inputs are replayed as if claimed at once; the
            // silence they owe runs on from the last of them.
            let mut effects = Vec::new();
            let bound = Bound {
                view,
                point,
                sample: None,
                last: *first,
            };
            let stage = held
                .iter()
                .fold(Stage::Bound(bound), |stage, input| match stage {
                    Stage::Bound(bound) => scroll(bound, *input, &mut effects),
                    ended => ended,
                });
            moved(Gesture::new(stage, attempt), effects)
        }
        (Stage::Bound(bound), Event::Input(input)) => {
            let mut effects = Vec::new();
            let stage = scroll(*bound, input, &mut effects);
            moved(Gesture::new(stage, attempt.next()), effects)
        }
        (Stage::Bound(bound), Event::Claim { view, point }) if view == bound.view => {
            let bound = Bound { point, ..*bound };
            to(Gesture::new(Stage::Bound(bound), attempt))
        }
        // Bound to its view until the glide after it is over.
        (Stage::Bound(_) | Stage::Gliding { .. } | Stage::Idle, Event::Claim { .. }) => stay(),
        (Stage::Gliding { view, .. }, Event::Input(input)) => {
            let halt = Effect::Halt {
                view: *view,
                at: input.at,
            };
            begin(input, attempt, vec![halt])
        }
        (Stage::Waiting { .. }, Event::Silence(silence)) if silence == attempt => {
            to(Gesture::new(Stage::Idle, attempt))
        }
        (Stage::Bound(bound), Event::Silence(silence)) if silence == attempt => {
            let mut effects = Vec::new();
            let at = bound.last.at + GESTURE_END_TIMEOUT;
            let stage = end(bound.view, bound.sample, at, &mut effects);
            moved(Gesture::new(stage, attempt.next()), effects)
        }
        (Stage::Gliding { .. }, Event::TailOver(over)) if over == attempt => {
            to(Gesture::new(Stage::Idle, attempt))
        }
        // A late timer: of an input since, a gesture ended or a glide halted.
        (_, Event::Silence(_) | Event::TailOver(_)) => stay(),
    }
}

/// The timers the gesture's stage needs: a gesture with no phases ends
/// after a silence from its last input, and a glide is over once it stops.
/// Each names the stage's attempt, so a late one changes nothing.
pub fn work(state: &Gesture) -> Owed<Effect, Event> {
    let silence = || Owed::nothing().after(GESTURE_END_TIMEOUT, Event::Silence(state.attempt));
    match &state.stage {
        Stage::Waiting { held } if held.last().is_some_and(phaseless) => silence(),
        Stage::Bound(bound) if phaseless(&bound.last) => silence(),
        Stage::Gliding { lasts, .. } => {
            Owed::nothing().after(*lasts, Event::TailOver(state.attempt))
        }
        Stage::Idle | Stage::Waiting { .. } | Stage::Bound(_) => Owed::nothing(),
    }
}

/// A gesture with no phases: a wheel's.
fn phaseless(input: &ScrollInput) -> bool {
    input.phase == Phase::None
}

/// Whether `input`, after `last` in the same gesture, opens a gesture of
/// its own: a touch (`MayBegin`) or a start (`Began`) that does not follow
/// the touch its gesture began with.
fn opens_anew(last: &ScrollInput, input: &ScrollInput) -> bool {
    matches!(input.phase, Phase::MayBegin | Phase::Began) && last.phase != Phase::MayBegin
}

/// A new gesture from `input`, after `effects`: held until a view claims
/// it. An end with no gesture begins none.
fn begin(input: ScrollInput, attempt: Attempt, effects: Vec<Effect>) -> Next<Gesture, Effect> {
    let stage = match input.phase {
        Phase::Ended | Phase::Cancelled => Stage::Idle,
        Phase::None | Phase::MayBegin | Phase::Began | Phase::Changed | Phase::Stationary => {
            Stage::Waiting { held: vec![input] }
        }
    };
    moved(Gesture::new(stage, attempt.next()), effects)
}

/// What `input` does to a bound gesture: its scroll, its speed, and its end
/// with its `Ended` or `Cancelled`.
fn scroll(bound: Bound, input: ScrollInput, effects: &mut Vec<Effect>) -> Stage {
    let by = scroll::amount(input.delta_px, input.mods);
    if by != 0.0 {
        effects.push(Effect::Scroll {
            view: bound.view,
            by,
            point: bound.point,
            mods: input.mods,
            at: input.at,
        });
    }
    match input.phase {
        // Its own delta is no movement: the speed stays the last one's.
        Phase::Ended => end(bound.view, bound.sample, input.at, effects),
        Phase::Cancelled => Stage::Idle,
        Phase::None | Phase::MayBegin | Phase::Began | Phase::Changed | Phase::Stationary => {
            Stage::Bound(Bound {
                sample: Some(scroll::record(bound.sample, by, input.at)),
                last: input,
                ..bound
            })
        }
    }
}

/// A bound gesture ends at `at`: its view glides on if its last movement
/// was fast enough and recent enough, and stays bound until the glide is
/// over.
fn end(view: ViewId, sample: Option<Sample>, at: Duration, effects: &mut Vec<Effect>) -> Stage {
    match scroll::momentum(sample, at) {
        Some(v) => {
            effects.push(Effect::Glide { view, v, at });
            Stage::Gliding {
                view,
                lasts: scroll::stops_after(v),
            }
        }
        None => Stage::Idle,
    }
}

/// The machine moves to `gesture`, asking for `effects` in order.
fn moved(gesture: Gesture, effects: Vec<Effect>) -> Next<Gesture, Effect> {
    effects.into_iter().fold(to(gesture), Next::run)
}

//! The arrangement at work on the runtime with a store that answers as the
//! test says — late, or never: the handler's limit and the machine's pause,
//! under tokio's paused time, so a step comes exactly when its time does.
//! A call the test holds back is let go after [`HELD`] of real time at the
//! latest, so a test that breaks fails rather than hangs — and a call so let
//! go has done nothing.

use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use keepdeck_fsm_runtime::request::Response;
use keepdeck_lifecycle_api::{Load, PaneId, TeamId};
use keepdeck_terminal_api::StageArea;
use tokio::sync::watch;

use super::handler::STEP_LIMIT;
use super::Arrangement;
use crate::domain::chrome::Reference;
use crate::domain::frame::{frame, Between, FrameAsk, StageView};
use crate::domain::gesture::{pressed, PressAsk, Pressed, TrackAsk, TrackRefusal};
use crate::domain::lead::lead_others;
use crate::domain::machine::store::{Doc, NotWritten, Read, ShapeStore};
use crate::domain::machine::{
    Answered, Arrival, Feed, Intent, Member, Outcome, Refusal, Roster, SaveFault, State, Store,
    UndoKind, Unsaved, Write,
};
use crate::domain::shape::tests::{leaf, split};
use crate::domain::shape::{Axis, Shape};
use crate::domain::tile::tests::{CELL, CHROME};

const REFERENCE: Reference = Reference {
    width: 800.0,
    height: 500.0,
};

/// The longest a call the test holds back waits, in real time.
const HELD: Duration = Duration::from_secs(10);

/// How long a wait for the machine's word lasts, once no call is held.
const PATIENCE: Duration = Duration::from_secs(60);

const SECOND: Duration = Duration::from_secs(1);

/// A store that reads, and moves a file aside, as the test says — waiting
/// for its word, if the test has not said it yet — holds its first write
/// back until the test lets it go, if the test says so, and counts every
/// call.
struct Double {
    found: Mutex<Receiver<Read>>,
    aside: Mutex<Receiver<bool>>,
    held: Mutex<Option<Receiver<()>>>,
    writes: Mutex<Vec<(u64, Doc)>>,
    /// The reads asked so far, answered or not.
    reads: watch::Sender<usize>,
    /// The moves aside asked so far, answered or not.
    asides: watch::Sender<usize>,
    /// The writes asked so far, held back or not.
    asked: watch::Sender<usize>,
}

impl Double {
    fn new(
        found: Receiver<Read>,
        aside: Receiver<bool>,
        held: Option<Receiver<()>>,
    ) -> Arc<Double> {
        Arc::new(Double {
            found: Mutex::new(found),
            aside: Mutex::new(aside),
            held: Mutex::new(held),
            writes: Mutex::new(Vec::new()),
            reads: watch::channel(0).0,
            asides: watch::channel(0).0,
            asked: watch::channel(0).0,
        })
    }

    fn writes(&self) -> Vec<(u64, Doc)> {
        self.writes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The word the store takes, said already.
fn said<T>(word: T) -> Receiver<T> {
    let (say, said) = channel();
    say.send(word).expect("the store waits for it");
    said
}

impl ShapeStore for Double {
    fn load(&self) -> Read {
        self.reads.send_modify(|reads| *reads += 1);
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        found.recv_timeout(HELD).unwrap_or(Read::Failed)
    }

    fn quarantine(&self) -> bool {
        self.asides.send_modify(|asides| *asides += 1);
        let aside = self.aside.lock().unwrap_or_else(PoisonError::into_inner);
        aside.recv_timeout(HELD).unwrap_or(false)
    }

    fn save(&self, rev: u64, doc: &Doc) -> Result<(), NotWritten> {
        // Taken before the write is counted: once the test hears of the first
        // write, the hold is that write's, however the threads are scheduled.
        let held = self
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.asked.send_modify(|asked| *asked += 1);
        if let Some(held) = held {
            // Only the test's word lets it land: held its whole time, or
            // left at the test's end, it wrote nothing.
            held.recv_timeout(HELD).map_err(|_| NotWritten)?;
        }
        self.writes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((rev, doc.clone()));
        Ok(())
    }
}

fn team() -> TeamId {
    TeamId("team-a".into())
}

/// Team A's members: lead 1, then 2 and 3.
fn members() -> Vec<Member> {
    [(1, true), (2, false), (3, false)]
        .into_iter()
        .map(|(pane, lead)| Member {
            pane: PaneId(pane),
            lead,
        })
        .collect()
}

/// The deck, loaded whole: team A of [`members`].
fn deck() -> Feed {
    Feed::Deck {
        loaded: Load::Loaded,
        rosters: vec![Roster {
            team: team(),
            members: members(),
        }],
    }
}

/// Team A's frame asked for: its three members, all shown.
fn team_asked() -> FrameAsk {
    FrameAsk {
        team: team(),
        members: vec![PaneId(1), PaneId(2), PaneId(3)],
        view: StageView {
            hidden: Vec::new(),
            maximized: None,
        },
    }
}

/// Fork 4 of team A arrives after 2: its answer, in time.
async fn fork(arrangement: &Arrangement) -> Response<Arrival> {
    answered(arrangement.arrive(team(), PaneId(4), Some(PaneId(2)))).await
}

/// What `asked` answers, once no call is held — or the test fails.
async fn answered<A>(asked: impl std::future::Future<Output = A>) -> A {
    tokio::time::timeout(PATIENCE, asked)
        .await
        .expect("answered in time")
}

/// Every task the runtime has ready run — the machine's and the
/// handler's — with no time passing: what a moment of the clock woke has
/// happened by the end.
async fn ready_run() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

/// The machine's state once `fact` holds of it.
async fn until(arrangement: &Arrangement, fact: impl Fn(&State) -> bool) -> Arc<State> {
    let mut states = arrangement.state();
    let said = tokio::time::timeout(PATIENCE, states.wait_for(|at| fact(&at.value))).await;
    let at = said
        .expect("the machine said so in time")
        .expect("the machine");
    at.value.clone()
}

#[tokio::test(start_paused = true)]
async fn a_write_with_no_answer_tells_the_fork_it_is_retried_by_the_limit_and_is_tried_again_after_the_pause(
) {
    let (_release, held) = channel::<()>();
    let double = Double::new(said(Read::Missing), said(true), Some(held));
    let mut asked = double.asked.subscribe();
    let arrangement = Arc::new(Arrangement::start(double.clone(), REFERENCE));
    arrangement.feed(deck());
    until(&arrangement, State::read).await;

    let forking = tokio::spawn({
        let arrangement = Arc::clone(&arrangement);
        async move { arrangement.arrive(team(), PaneId(4), Some(PaneId(2))).await }
    });
    answered(asked.wait_for(|&asked| asked == 1))
        .await
        .map(|_| ())
        .expect("the write is asked");
    // The limit and the pause in figures, so the rules hold their own length:
    // thirty seconds for a write, three before it is tried again.
    tokio::time::advance(Duration::from_secs(29)).await;
    ready_run().await;
    assert!(!forking.is_finished(), "no answer before the limit");
    tokio::time::advance(SECOND).await;
    assert_eq!(
        answered(forking).await.expect("the fork's answer"),
        Response::Replied(Arrival::NotSaved {
            unsaved: Unsaved::Retrying {
                fault: SaveFault::Unknown
            }
        })
    );
    let unanswered = tokio::time::Instant::now();

    tokio::time::advance(Duration::from_secs(2)).await;
    ready_run().await;
    assert_eq!(
        arrangement.state().borrow().value.attempt,
        0,
        "no write again before the pause is over"
    );
    tokio::time::advance(SECOND).await;
    let state = until(&arrangement, |state| {
        state.attempt == 1 && state.saved == state.rev
    })
    .await;
    assert_eq!(state.write, Write::Normal);
    // The wait moved no clock: a longer pause would be jumped over here once
    // the held write is let go.
    assert_eq!(
        unanswered.elapsed(),
        Duration::from_secs(3),
        "tried again when the pause is over, no later"
    );
    assert_eq!(*double.asked.borrow(), 2, "the write, then one again");
    let written = Doc {
        teams: BTreeMap::new(),
        arrivals: BTreeMap::from([(team(), BTreeMap::from([(PaneId(4), PaneId(2))]))]),
    };
    assert_eq!(
        double.writes(),
        [(state.rev, written)],
        "the write tried again landed"
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_is_written_before_the_file_is_read_then_once_with_what_it_keeps() {
    let (find, found) = channel();
    let double = Double::new(found, said(true), None);
    let arrangement = Arrangement::start(double.clone(), REFERENCE);
    arrangement.feed(deck());
    assert_eq!(
        fork(&arrangement).await,
        Response::Replied(Arrival::NotSaved {
            unsaved: Unsaved::Off
        }),
        "told at once: the file is not read"
    );
    assert_eq!(double.writes(), [], "the file is not touched");

    let shape = Shape::Custom(split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(3))])),
        ],
    ));
    let kept = Doc {
        teams: BTreeMap::from([(team(), shape.clone())]),
        arrivals: BTreeMap::new(),
    };
    find.send(Read::Stored(kept))
        .expect("the store waits for it");
    let state = until(&arrangement, |state| {
        state.read() && state.saved == state.rev
    })
    .await;
    let written = Doc {
        teams: BTreeMap::from([(team(), shape)]),
        arrivals: BTreeMap::from([(team(), BTreeMap::from([(PaneId(4), PaneId(2))]))]),
    };
    assert_eq!(
        double.writes(),
        [(state.rev, written)],
        "one write: the row read and the fork's arrival"
    );
}

#[tokio::test(start_paused = true)]
async fn a_file_that_could_not_be_moved_aside_is_never_written() {
    let double = Double::new(said(Read::Unreadable), said(false), None);
    let arrangement = Arrangement::start(double.clone(), REFERENCE);
    arrangement.feed(deck());
    until(&arrangement, |state| state.store == Store::QuarantineFailed).await;
    assert_eq!(
        fork(&arrangement).await,
        Response::Replied(Arrival::NotSaved {
            unsaved: Unsaved::Off
        })
    );
    let state = until(&arrangement, |state| !state.arrivals.is_empty()).await;
    // Whatever the handler was handed has run by now.
    tokio::time::sleep(STEP_LIMIT).await;
    assert_eq!(*double.asides.borrow(), 1);
    assert_eq!(double.writes(), [], "never written: {state:?}");
}

#[tokio::test(start_paused = true)]
async fn a_read_with_no_answer_opens_the_stage_and_retries_after_the_pause() {
    let (find, found) = channel();
    let double = Double::new(found, said(true), None);
    let mut reads = double.reads.subscribe();
    let arrangement = Arrangement::start(double.clone(), REFERENCE);
    // The read is held: no time passes on its own while it is.
    answered(reads.wait_for(|&reads| reads == 1))
        .await
        .map(|_| ())
        .expect("the read is asked");
    tokio::time::advance(STEP_LIMIT - SECOND).await;
    assert!(
        !arrangement.state().borrow().value.read(),
        "no answer before the limit"
    );
    tokio::time::advance(SECOND).await;
    let state = until(&arrangement, State::read).await;
    assert_eq!(state.store, Store::ReadFailed { attempt: 0 });
    assert_eq!(*double.asides.borrow(), 0, "not moved aside");
    assert!(double.writes().is_empty());
    // Keep the OS read blocked across two retries.
    for _ in 0..2 {
        tokio::time::advance(Duration::from_secs(3)).await;
        ready_run().await;
        tokio::time::advance(STEP_LIMIT).await;
        ready_run().await;
    }
    assert_eq!(*reads.borrow(), 1, "only the first read is blocked");
    // Its late answer cannot release writes. A fresh read may now begin.
    find.send(Read::Missing).unwrap();
    tokio::time::advance(Duration::from_secs(3)).await;
    answered(reads.wait_for(|&reads| reads == 2)).await.unwrap();
    find.send(Read::Newer).unwrap();
    until(&arrangement, |state| state.store == Store::Newer).await;
    assert!(double.writes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_move_aside_with_no_answer_leaves_nothing_written_this_run() {
    let (_aside, aside) = channel();
    let double = Double::new(said(Read::Unreadable), aside, None);
    let mut asides = double.asides.subscribe();
    let arrangement = Arrangement::start(double.clone(), REFERENCE);
    // The move is held: no time passes on its own while it is.
    answered(asides.wait_for(|&asides| asides == 1))
        .await
        .map(|_| ())
        .expect("the move aside is asked");
    tokio::time::advance(STEP_LIMIT - SECOND).await;
    assert_eq!(
        arrangement.state().borrow().value.store,
        Store::Quarantining { attempt: 0 },
        "no answer before the limit"
    );
    tokio::time::advance(SECOND).await;
    let state = until(&arrangement, State::read).await;
    assert_eq!(state.store, Store::QuarantineFailed);
}

#[tokio::test(start_paused = true)]
async fn an_intent_is_answered_with_its_outcome() {
    let double = Double::new(said(Read::Missing), said(true), None);
    let arrangement = Arrangement::start(double, REFERENCE);
    // The file read first: an intent asked before is refused as not read.
    until(&arrangement, State::read).await;
    match answered(arrangement.ask(team(), Intent::Undo)).await {
        Response::Replied(Answered { outcome, .. }) => assert_eq!(
            outcome,
            Outcome::Refused {
                refusal: Refusal::NothingToUndo
            }
        ),
        heard => panic!("no answer: {heard:?}"),
    }
}

/// The version an intent is answered in is that of the state its change
/// was published in, or a later one — never one before it: a frame of it
/// shows what the outcome made.
#[tokio::test(start_paused = true)]
async fn an_intent_is_answered_in_the_version_its_change_is_framed_in() {
    let double = Double::new(said(Read::Missing), said(true), None);
    let arrangement = Arrangement::start(double, REFERENCE);
    arrangement.feed(Feed::Chrome { chrome: CHROME });
    let n = arrangement.feed(deck());
    until(&arrangement, |state| {
        state.read() && state.seen >= n && state.saved == state.rev
    })
    .await;
    let before = arrangement.state().borrow().version;

    let heard = answered(arrangement.ask(team(), Intent::LeadOthers { selected: None })).await;
    let framed = arrangement
        .frame(&[team_asked()], None)
        .expect("the chrome is in");

    let Response::Replied(answer) = heard else {
        panic!("no answer: {heard:?}");
    };
    assert_eq!(
        answer.outcome,
        Outcome::Applied {
            step: UndoKind::LeadOthers { lead: PaneId(1) }
        }
    );
    assert!(
        answer.rev > before,
        "the version of the change, not of the state it was asked in: {} after {before}",
        answer.rev
    );
    assert!(
        framed.rev >= answer.rev,
        "a frame of the answer's version or a newer one: {} before {}",
        framed.rev,
        answer.rev
    );
    let led = Shape::Custom(lead_others(PaneId(1), &team_asked().members));
    assert_ne!(
        frame(&CHROME, &team_asked(), &led),
        frame(&CHROME, &team_asked(), &Shape::Even)
    );
    assert_eq!(
        framed.frames,
        [frame(&CHROME, &team_asked(), &led)],
        "laid lead + others"
    );
}

/// A divider's track is laid from the state last published, under its
/// version — the one the frames of the same state say — once the machine
/// holds the cell to count with: what the press rides, as the gesture says.
#[tokio::test(start_paused = true)]
async fn a_track_is_laid_from_the_state_last_published_under_its_version() {
    let double = Double::new(said(Read::Missing), said(true), None);
    let arrangement = Arrangement::start(double, REFERENCE);
    arrangement.feed(Feed::Chrome { chrome: CHROME });
    let n = arrangement.feed(deck());
    until(&arrangement, |state| state.read() && state.seen >= n).await;
    let asked = PressAsk::Divider(TrackAsk {
        frame: team_asked(),
        area: StageArea {
            width: 1382.0,
            height: 870.0,
        },
        between: Between {
            before: PaneId(1),
            after: PaneId(2),
        },
        alone: false,
    });
    assert_eq!(arrangement.track(&asked), Err(TrackRefusal::NoCell));

    arrangement.cell(CELL);
    until(&arrangement, |state| state.cell.is_some()).await;
    let laid = arrangement.track(&asked).expect("the cell is in");
    let framed = arrangement
        .frame(&[team_asked()], None)
        .expect("the chrome is in");
    let published = arrangement.state();
    let at = published.borrow();
    assert_eq!(
        laid,
        pressed(&at.value, at.version, &asked).expect("a track")
    );
    let Pressed::Divider(laid) = laid else {
        panic!("a divider's track: {laid:?}");
    };
    assert_eq!(laid.rev, framed.rev, "the frames' version");
}

//! The arrangement at work on the runtime, started the way the app starts
//! it: the messages fed numbered in order, the machine's word that it took
//! them, and the frames the door lays from the state it published. The
//! rules themselves are tested on plain `update` and `work`.
//!
//! Time is paused only so that a wait for a state that never comes fails at
//! once.

use std::collections::BTreeMap;
use std::time::Duration;

use keepdeck_arrangement::domain::chrome::{Chrome, Padding, Reference};
use keepdeck_arrangement::domain::frame::{frame, FrameAsk, FrameRefusal, StageView};
use keepdeck_arrangement::domain::machine::{Feed, Member, Roster, State, Store};
use keepdeck_arrangement::domain::shape::Shape;
use keepdeck_arrangement::domain::tile::{first_size, FirstSize, Missing, StageMeasure, TileAsk};
use keepdeck_arrangement::infrastructure::Arrangement;
use keepdeck_lifecycle_api::{Load, PaneId, TeamId};
use keepdeck_terminal_api::{CellFacts, CellMetrics, StageArea};

/// The least window the app is made.
const REFERENCE: Reference = Reference {
    width: 800.0,
    height: 500.0,
};

/// How long a wait for the machine's word lasts.
const PATIENCE: Duration = Duration::from_secs(5);

/// A chrome told apart from another by its `gap`.
fn chrome(gap: f64) -> Chrome {
    Chrome {
        gap,
        padding: Padding {
            top: 0.0,
            right: 6.0,
            bottom: 6.0,
            left: 6.0,
        },
        header: 28.0,
        border: 1.0,
        tray_row: 30.0,
        dock: 341.0,
        strip: 58.0,
        bar: 30.0,
    }
}

/// The page's message with [`chrome`] of `gap`.
fn message(gap: f64) -> Feed {
    Feed::Chrome {
        chrome: chrome(gap),
    }
}

fn ask(team: &str, members: &[u64]) -> FrameAsk {
    FrameAsk {
        team: TeamId(team.into()),
        members: members.iter().copied().map(PaneId).collect(),
        view: StageView {
            hidden: Vec::new(),
            maximized: None,
        },
        was: None,
    }
}

/// The arrangement started as the app starts it, with the reference window
/// and its teams' shapes kept in a home of its own — held as long as the
/// arrangement is.
fn started() -> (tempfile::TempDir, Arrangement) {
    let home = tempfile::tempdir().expect("a home");
    let arrangement = Arrangement::start_at(home.path(), REFERENCE);
    (home, arrangement)
}

/// The machine's state, with its version, once `fact` holds of it.
async fn until(arrangement: &Arrangement, fact: impl Fn(&State) -> bool) -> (u64, State) {
    let mut states = arrangement.state();
    let said = tokio::time::timeout(PATIENCE, states.wait_for(|at| fact(&at.value))).await;
    let at = said
        .expect("the machine said so in time")
        .expect("the machine");
    (at.version, at.value.clone())
}

#[tokio::test(start_paused = true)]
async fn the_frame_door_refuses_until_the_page_fed_its_chrome() {
    let (_home, arrangement) = started();
    assert_eq!(
        arrangement.frame(&[ask("team-1", &[1, 2])], None),
        Err(FrameRefusal::NoChrome)
    );
}

#[tokio::test(start_paused = true)]
async fn the_messages_fed_are_numbered_in_order_and_the_machine_says_it_took_them() {
    let (_home, arrangement) = started();
    assert_eq!(arrangement.feed(message(6.0)), 1);
    assert_eq!(arrangement.feed(message(8.0)), 2);
    let (_, state) = until(&arrangement, |state| state.seen == 2).await;
    assert_eq!(state.chrome, Some(chrome(8.0)), "the last one fed");
}

#[tokio::test(start_paused = true)]
async fn the_deck_and_each_roster_fed_are_numbered_with_the_chrome_and_taken() {
    let (_home, arrangement) = started();
    let member = |pane, lead| Member {
        pane: PaneId(pane),
        lead,
    };
    let roster = |members| Roster {
        team: TeamId("team-1".into()),
        members,
    };
    assert_eq!(arrangement.feed(message(6.0)), 1);
    let deck = Feed::Deck {
        loaded: Load::Loaded,
        rosters: vec![roster(vec![member(1, true), member(2, false)])],
    };
    assert_eq!(arrangement.feed(deck), 2);
    let now = roster(vec![member(1, true), member(2, false), member(3, false)]);
    assert_eq!(arrangement.feed(Feed::Roster(now.clone())), 3);
    let (_, state) = until(&arrangement, |state| state.seen == 3).await;
    assert_eq!(state.deck, Some(Load::Loaded), "the deck as it loaded");
    assert_eq!(
        state.rosters,
        BTreeMap::from([(now.team, now.members)]),
        "the roster after the deck's"
    );
}

#[tokio::test(start_paused = true)]
async fn the_frames_come_in_the_order_asked_as_of_the_state_published() {
    let (_home, arrangement) = started();
    arrangement.feed(message(6.0));
    arrangement.feed(message(8.0));
    let (version, _) = until(&arrangement, |state| state.seen == 2 && state.read()).await;
    assert_eq!(
        version, 3,
        "a state for each chrome taken, and the file read"
    );

    let asks = [ask("team-2", &[4, 5, 6]), ask("team-1", &[1])];
    let framed = arrangement
        .frame(&asks, None)
        .expect("frames, once the chrome is in");
    assert_eq!(
        framed.rev, version,
        "the version of the state the frames were laid from"
    );
    let laid: Vec<_> = asks
        .iter()
        .map(|ask| frame(&chrome(8.0), ask, &Shape::Even))
        .collect();
    assert_eq!(
        framed.frames, laid,
        "in the order asked, with the chrome published"
    );
}

#[tokio::test(start_paused = true)]
async fn the_reference_it_was_started_with_is_in_its_state() {
    let (_home, arrangement) = started();
    assert_eq!(arrangement.state().borrow().value.reference, REFERENCE);
}

#[tokio::test(start_paused = true)]
async fn a_tile_s_first_size_is_counted_with_the_chrome_and_the_cell_published() {
    const CELL: CellFacts = CellFacts {
        cell: CellMetrics {
            width: 16,
            height: 32,
        },
        scale: 2.0,
        track: 0.0,
    };
    let (_home, arrangement) = started();
    let tile = TileAsk {
        team: TeamId("team-1".into()),
        pane: PaneId(2),
        members: vec![PaneId(1), PaneId(2)],
        view: StageView {
            hidden: Vec::new(),
            maximized: None,
        },
        stage: Some(StageMeasure {
            area: StageArea {
                width: 1000.0,
                height: 600.0,
            },
            n: Some(1),
            dock: false,
        }),
        dock: false,
    };
    let not_yet = |missing| Ok(FirstSize::NotYet { missing });
    assert_eq!(arrangement.tile(&tile, Some(1)), not_yet(Missing::Cell));

    arrangement.cell(CELL);
    until(&arrangement, |state| state.cell.is_some() && state.read()).await;
    assert_eq!(arrangement.tile(&tile, Some(1)), not_yet(Missing::Chrome));

    arrangement.feed(message(6.0));
    until(&arrangement, |state| state.seen == 1).await;
    let ready = arrangement.tile(&tile, Some(1));
    let published = State {
        chrome: Some(chrome(6.0)),
        cell: Some(CELL),
        store: Store::Read { writable: true },
        ..State::new(REFERENCE)
    };
    assert_eq!(
        ready,
        first_size(&tile, Some(1), &published),
        "with the chrome and the cell published"
    );
    assert!(matches!(ready, Ok(FirstSize::Ready { .. })), "{ready:?}");
    assert_eq!(
        arrangement.tile(&tile, None),
        not_yet(Missing::Window),
        "the window as the asker says it"
    );
}

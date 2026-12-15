//! The arrangement in the glue, on the app as `compose` builds it on Tauri's
//! test runtime: the machine its setup starts judges in the window's least
//! frame, the chrome the page feeds through the feed door is what the frame
//! door lays frames with, the frame door says which tiles a view changes
//! only when asked with the view the stage shows now, what the window's
//! display says a hole's cells are counted with reaches the machine in the
//! call the display says it in, a tile's hole comes back from the page to
//! the bit, the tile door gives a first size only for a stage measured in
//! the window settled now, the frame door asked at the stage's area gives
//! each tile the grid the tile door sizes it by, and a terminal opened at
//! it hears no size from its first layout. And on the machine alone, started as setup starts it
//! on the test's home: the feed door numbers the page's messages and
//! answers a fork's arrival once it is in the shapes' file, which the
//! machine started again stands the fork by; the member the page seats at
//! the head's place is the lead; the frame door lays a team in the shape
//! kept for it; and the ask door answers an intent with the machine's
//! outcome and the version of the state it was answered in, the frame door
//! laying the team as the outcome made it after. The rules themselves are
//! the crate's tests'.

use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_arrangement::domain::chrome::{Chrome, Padding, Reference};
use keepdeck_arrangement::domain::frame::{frame, Between, FrameAsk, FrameRefusal, StageView};
use keepdeck_arrangement::domain::gesture::corner::{corner_track, CornerAsk};
use keepdeck_arrangement::domain::gesture::{track, PressAsk, Pressed, TrackAsk, TrackRefusal};
use keepdeck_arrangement::domain::lead::lead_others;
use keepdeck_arrangement::domain::machine::{
    Answered, Arrival, Intent, Member, Outcome, Refusal, Snapshot, State, TeamShape, UndoKind,
};
use keepdeck_arrangement::domain::offers::{Offer, Offers};
use keepdeck_arrangement::domain::shape::{Axis, Part, Shape, Tree};
use keepdeck_arrangement::domain::tile::{FirstSize, Missing, StageMeasure, TileAsk};
use keepdeck_arrangement::domain::zones::{zones, Lands, ZonesAsk, ZonesRefusal};
use keepdeck_arrangement::infrastructure::Arrangement;
use keepdeck_lifecycle_api::{Load, PaneId, TeamId};
use keepdeck_roles::domain::roster::Seat;
use keepdeck_terminal::domain::display::{cell_facts, DisplayFact, ScrollerStyle, TerminalDisplay};
use keepdeck_terminal::domain::layout::{CssRect, Epoch, Layout, Placed, ViewId, ViewTerminal};
use keepdeck_terminal::domain::metrics::{CellMetrics, TextSize};
use keepdeck_terminal::infrastructure::terminals::Terminals;
use keepdeck_terminal_api::{CellFacts, Grid, HoleForm, StageArea};
use keepdeck_window::domain::frame::{Point, Seen, Size, MIN_FRAME};
use keepdeck_window::domain::machine::State as WindowState;
use keepdeck_window::infrastructure::WindowFrame;
use serde_json::{json, Value};
use tauri::ipc::Channel;
use tauri::test::MockRuntime;
use tauri::{AppHandle, Manager};

use super::feed::{Fed, Feed, PageMember, PageRoster, Source};
use super::{
    arrangement_ask, arrangement_feed, arrangement_frame, arrangement_subscribe, arrangement_tile,
    arrangement_track, arrangement_zones,
};
use crate::session_machine::SessionMachine;
use crate::terminal_core::recording::{RecordingWindow, Told, CELL, SCALE};
use crate::terminal_core::tests::{
    enter, hear, next_heard, shell_at, sink, theme, title, QUIET, SAYS_SIZES, TEXT,
};
use crate::terminal_core::{term_claim, TerminalCore, TerminalFact, WindowDisplay, WindowFacts};
use crate::test_app;

/// How long the machine may take to say it took a message before the wait
/// for it fails rather than hang.
const PATIENCE: Duration = Duration::from_secs(10);

/// The page's chrome, as its cascade holds it.
const CHROME: Chrome = Chrome {
    gap: 6.0,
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
};

/// A team of two, both shown.
fn ask() -> FrameAsk {
    FrameAsk {
        team: TeamId("team-1".into()),
        members: vec![PaneId(1), PaneId(2)],
        view: StageView {
            hidden: Vec::new(),
            maximized: None,
        },
        was: None,
    }
}

/// What `read` makes of the app as `compose` builds it, once its setup has
/// run and its window came — as the page meets it.
fn in_the_app<T: Send + 'static>(read: impl FnOnce(&AppHandle<MockRuntime>) -> T + 'static) -> T {
    let home = tempfile::tempdir().unwrap();
    let app = crate::tests::mock_app(home.path(), test_app::screens);
    meet(app, read)
}

/// What `read` makes of the app as `compose` builds it, its terminals shown
/// on a display that says `said` of itself as it attaches, and hands on to
/// `told` where it tells what it says.
fn in_the_app_saying<T: Send + 'static>(
    said: Vec<DisplayFact>,
    told: Sender<WindowFacts>,
    read: impl FnOnce(&AppHandle<MockRuntime>) -> T + 'static,
) -> T {
    let home = tempfile::tempdir().unwrap();
    let window = move |_: &AppHandle<MockRuntime>| -> Box<dyn WindowDisplay> {
        Box::new(Saying { said, told })
    };
    let app = crate::tests::mock_app_showing(home.path(), window, test_app::screens);
    meet(app, read)
}

/// What `read` makes of `app`, once its setup has run and its window came.
fn meet<T: Send + 'static>(
    app: tauri::App<MockRuntime>,
    read: impl FnOnce(&AppHandle<MockRuntime>) -> T + 'static,
) -> T {
    let met = Arc::new(Mutex::new(None));
    let meeting = Arc::clone(&met);
    test_app::run_with_main_window(
        app,
        move |app, _| *meeting.lock().unwrap() = Some(read(app)),
        |_, _| (),
    );
    let read = met.lock().unwrap().take();
    read.expect("the app came")
}

#[test]
fn the_machine_the_app_starts_judges_in_the_window_s_least_frame() {
    let reference = in_the_app(|app| app.state::<Arrangement>().state().borrow().value.reference);
    assert_eq!(
        reference,
        Reference {
            width: MIN_FRAME.width,
            height: MIN_FRAME.height,
        },
        "the window's own least frame, handed over as it is"
    );
}

#[test]
fn the_chrome_fed_through_the_door_is_what_the_frame_door_lays_with() {
    let (unfed, fed) = in_the_app(|app| {
        let unfed = arrangement_frame(app.state(), vec![ask()], None);
        took(app, numbered(app, Feed::Chrome { chrome: CHROME }));
        (unfed, arrangement_frame(app.state(), vec![ask()], None))
    });

    assert_eq!(unfed, Err(FrameRefusal::NoChrome), "nothing fed yet");
    let fed = fed.expect("a frame, the chrome in");
    assert_eq!(
        fed.frames,
        [frame(&CHROME, &ask(), &Shape::Even)],
        "laid with the chrome fed"
    );
}

/// The frame door, asked of a view with the view the stage shows the team
/// in now, says which tiles change; asked without, its answer says nothing
/// of it — the page hears no `changed` at all.
#[test]
fn the_frame_door_says_which_tiles_change_only_when_asked_with_the_view_it_was_in() {
    let alone = |pane| StageView {
        hidden: Vec::new(),
        maximized: Some(PaneId(pane)),
    };
    let plain = FrameAsk {
        view: alone(2),
        ..ask()
    };
    let asked = FrameAsk {
        was: Some(alone(1)),
        ..plain.clone()
    };
    let (asked, plain) = in_the_app(move |app| {
        took(app, numbered(app, Feed::Chrome { chrome: CHROME }));
        (
            arrangement_frame(app.state(), vec![asked], None),
            arrangement_frame(app.state(), vec![plain], None),
        )
    });

    let asked = asked.expect("a frame, the chrome in");
    assert_eq!(
        asked.frames[0].changed,
        Some(vec![PaneId(2)]),
        "the one shown alone now"
    );
    let said = serde_json::to_value(&asked).expect("the answer is said");
    assert_eq!(said["frames"][0]["changed"], json!(["pane-2"]));
    let said =
        serde_json::to_value(plain.expect("a frame, the chrome in")).expect("the answer is said");
    let laid = said["frames"][0].as_object().expect("a frame is an object");
    assert!(laid.contains_key("tiles"), "{laid:?}");
    assert!(!laid.contains_key("changed"), "{laid:?}");
}

/// A window whose display says `said` of itself as it attaches, and hands on
/// to `told` where it tells what it says — for a test to say more, as a
/// display does after it attached. It gives no port: the terminals run with
/// none.
struct Saying {
    said: Vec<DisplayFact>,
    told: Sender<WindowFacts>,
}

impl WindowDisplay for Saying {
    fn attach(
        &self,
        _: TextSize,
        told: WindowFacts,
        _: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>> {
        for fact in &self.said {
            told.display(*fact);
        }
        let _ = self.told.send(told);
        None
    }
}

/// What a display says of itself as it attaches: its scale, its cell at
/// that scale, and the scroller `style`.
fn attached(style: ScrollerStyle) -> Vec<DisplayFact> {
    vec![
        DisplayFact::Scale(SCALE),
        DisplayFact::CellMetrics(CELL),
        DisplayFact::ScrollerStyle(style),
    ]
}

/// A page life claims the window's terminals through the connect door: its
/// display attaches inside the claim.
fn claim(app: &AppHandle<MockRuntime>) {
    term_claim(app.state(), theme(), TEXT, Channel::new(|_| Ok(()))).expect("the terminals start");
}

/// What the feed door answers the page's `message` with.
fn feed(app: &AppHandle<MockRuntime>, message: Feed) -> Fed {
    let fed = tauri::async_runtime::block_on(arrangement_feed(app.state(), message));
    fed.expect("the machine answered")
}

/// The number the feed door answers the page's `message` with.
fn numbered(app: &AppHandle<MockRuntime>, message: Feed) -> u64 {
    match feed(app, message) {
        Fed::Numbered { n } => n,
        fed => panic!("no number: {fed:?}"),
    }
}

/// The machine's state once it took the page's message numbered `n` — so
/// once it took every event sent it before.
fn took(app: &AppHandle<MockRuntime>, n: u64) -> State {
    let mut states = app.state::<Arrangement>().state();
    tauri::async_runtime::block_on(async move {
        let took = tokio::time::timeout(PATIENCE, states.wait_for(|at| at.value.seen >= n)).await;
        let at = took
            .expect("the machine never said it took the page's message")
            .expect("the machine");
        at.value.clone()
    })
}

/// The cell the machine holds once it took a message of the page's fed now —
/// so once it took every event sent it before.
fn cell_by_now(app: &AppHandle<MockRuntime>) -> Option<CellFacts> {
    took(app, numbered(app, Feed::Chrome { chrome: CHROME })).cell
}

/// Once the machine has read the teams' shapes' file, which it does as it
/// starts: the tile door says `NotYet(Shapes)` until it has.
fn read_by_now(app: &AppHandle<MockRuntime>) {
    let mut states = app.state::<Arrangement>().state();
    tauri::async_runtime::block_on(async move {
        let read = tokio::time::timeout(PATIENCE, states.wait_for(|at| at.value.read())).await;
        read.expect("the machine never read the shapes' file")
            .expect("the machine");
    });
}

/// The cell is sent inside the claim, so the machine holds it by the page's
/// next message. Sent, not taken: the machine may take it after the claim
/// answers, and the tile door says `NotYet(Cell)` until it has — the
/// snapshot it publishes then is what asks the launch again.
#[test]
fn the_cell_the_display_says_inside_the_claim_is_sent_to_the_machine_before_the_claim_answers() {
    let (told, _) = channel();
    let cell = in_the_app_saying(attached(ScrollerStyle::Legacy), told, |app| {
        let before = app.state::<Arrangement>().state().borrow().value.cell;
        claim(app);
        (before, cell_by_now(app))
    });

    assert_eq!(cell.0, None, "no cell before the display said it");
    assert_eq!(
        cell.1,
        Some(cell_facts(CELL, SCALE, ScrollerStyle::Legacy)),
        "sent before the page's next message: what the views count with"
    );
}

#[test]
fn a_new_scroller_style_tells_the_machine_the_cell_anew() {
    let (told, facts) = channel();
    let cells = in_the_app_saying(attached(ScrollerStyle::Overlay), told, move |app| {
        claim(app);
        let first = cell_by_now(app);
        let told = facts.recv_timeout(PATIENCE).expect("the display attached");
        told.display(DisplayFact::ScrollerStyle(ScrollerStyle::Legacy));
        (first, cell_by_now(app))
    });

    assert_eq!(
        cells,
        (
            Some(cell_facts(CELL, SCALE, ScrollerStyle::Overlay)),
            Some(cell_facts(CELL, SCALE, ScrollerStyle::Legacy)),
        )
    );
}

#[test]
fn a_new_scale_tells_the_machine_the_cell_anew_once_its_cell_is_measured() {
    const MEASURED: CellMetrics = CellMetrics {
        width: 8,
        height: 16,
    };
    let (told, facts) = channel();
    let cells = in_the_app_saying(attached(ScrollerStyle::Overlay), told, move |app| {
        claim(app);
        let told = facts.recv_timeout(PATIENCE).expect("the display attached");
        told.display(DisplayFact::Scale(1.0));
        let scaled = cell_by_now(app);
        told.display(DisplayFact::CellMetrics(MEASURED));
        (scaled, cell_by_now(app))
    });

    assert_eq!(
        cells.0,
        Some(cell_facts(CELL, SCALE, ScrollerStyle::Overlay)),
        "a scale alone is no cell: the cell was measured at the scale before"
    );
    assert_eq!(
        cells.1,
        Some(cell_facts(MEASURED, 1.0, ScrollerStyle::Overlay)),
        "the cell measured at the new scale"
    );
}

#[test]
fn without_a_scale_the_machine_has_no_cell() {
    let (told, _) = channel();
    let said = vec![
        DisplayFact::CellMetrics(CELL),
        DisplayFact::ScrollerStyle(ScrollerStyle::Overlay),
    ];
    let cell = in_the_app_saying(said, told, |app| {
        claim(app);
        cell_by_now(app)
    });

    assert_eq!(cell, None);
}

#[test]
fn the_page_hears_the_machine_take_the_cell() {
    let (told, _) = channel();
    let heard = in_the_app_saying(attached(ScrollerStyle::Overlay), told, |app| {
        // The shapes' file read first: no snapshot but the cell's is to come.
        read_by_now(app);
        let (tell, snapshots) = channel();
        let tell = Mutex::new(tell);
        arrangement_subscribe(
            app.state(),
            Channel::new(move |snapshot| {
                let _ = tell.lock().unwrap().send(snapshot);
                Ok(())
            }),
        );
        let as_it_stands = snapshots.recv_timeout(PATIENCE).is_ok();
        claim(app);
        let after_the_cell = snapshots.recv_timeout(PATIENCE).is_ok();
        (as_it_stands, after_the_cell)
    });

    assert_eq!(
        heard,
        (true, true),
        "the snapshot as it stands, then one when the machine took the cell"
    );
}

/// A tile's hole, as the frame door's answer says it to the page and the
/// page says it back as its terminal's form: JSON both ways, read with the
/// app's own JSON. Every number comes back to the bit — the page carries the
/// form as it is — so the terminal counts its cells at the very form the
/// frame laid.
#[test]
fn a_tile_s_hole_comes_back_from_the_page_to_the_bit() {
    // A chrome in decimal CSS px, as a cascade sized in rem computes it: its
    // holes' numbers run to every digit an f64 has.
    let decimal = Chrome {
        gap: 7.2,
        padding: Padding {
            top: 1.3,
            right: 5.7,
            bottom: 6.9,
            left: 3.1,
        },
        header: 26.4,
        border: 1.0,
        tray_row: 33.6,
        dock: 341.0,
        strip: 58.0,
        bar: 30.0,
    };
    let bits = |form: HoleForm| {
        [form.width_of, form.width_px, form.height_of, form.height_px].map(f64::to_bits)
    };
    let mut holes = 0;
    for chrome in [CHROME, decimal] {
        for n in 1..=16 {
            for hidden in [Vec::new(), vec![PaneId(n)]] {
                let ask = FrameAsk {
                    team: TeamId("team-1".into()),
                    members: (1..=n).map(PaneId).collect(),
                    view: StageView {
                        hidden,
                        maximized: None,
                    },
                    was: None,
                };
                for tile in frame(&chrome, &ask, &Shape::Even).tiles {
                    let said = serde_json::to_string(&tile.hole).expect("a hole is said");
                    let back: HoleForm = serde_json::from_str(&said).expect("the form reads");
                    assert_eq!(bits(back), bits(tile.hole), "{said}");
                    holes += 1;
                }
            }
        }
    }
    assert_eq!(holes, 2 * (136 + 120), "every tile's hole is read back");
}

/// The stage's area as the page measured it.
const AREA: StageArea = StageArea {
    width: 1000.0,
    height: 600.0,
};

/// The first size of pane 2's tile in the team of [`ask`], the stage
/// measured at [`AREA`] in the view of the settled window `n`, if any, and
/// no dock's column on either side.
fn tile_ask(n: Option<u32>) -> TileAsk {
    let team = ask();
    TileAsk {
        team: team.team,
        pane: PaneId(2),
        members: team.members,
        view: team.view,
        stage: Some(StageMeasure {
            area: AREA,
            n,
            dock: false,
        }),
        dock: false,
    }
}

/// The window's machine's state, with its version, once it says `fact` of
/// it.
fn window_once(
    app: &AppHandle<MockRuntime>,
    fact: impl Fn(&WindowState) -> bool,
) -> (u64, WindowState) {
    let mut states = app.state::<WindowFrame>().state();
    tauri::async_runtime::block_on(async move {
        let said = tokio::time::timeout(PATIENCE, states.wait_for(|at| fact(&at.value))).await;
        // Let go at once: the machine publishes under it.
        let at = said
            .expect("the window's machine never said so")
            .expect("the window's machine");
        (at.version, at.value.clone())
    })
}

/// What `call` answers while the window moves: the window moved, and `call`
/// made again until the window's machine was moving all through it — the
/// window settles of itself once quiet.
fn while_moving<T>(app: &AppHandle<MockRuntime>, call: impl Fn() -> T) -> T {
    let window = app.state::<WindowFrame>();
    for x in 1..=10 {
        window.changed(Seen {
            at: Point {
                x: f64::from(x),
                y: 0.0,
            },
            view: Size {
                width: 900.0,
                height: 600.0,
            },
            page: Size {
                width: 900.0,
                height: 600.0,
            },
            fullscreen: false,
        });
        let (moving, _) = window_once(app, |state| !state.phase().settled);
        let answer = call();
        if window.state().borrow().version == moving {
            return answer;
        }
    }
    panic!("the window never stayed moving through a call");
}

/// A first size is the settled window's: while the window's machine runs,
/// the tile door gives one for a stage measured in the view of the window
/// settled now, and none — the window's code — for one measured in no view
/// or in the window settled before, nor while the window moves.
#[test]
fn the_tile_door_sizes_only_a_stage_measured_in_the_window_settled_now() {
    let (told, _) = channel();
    let (settled, moving, anew) =
        in_the_app_saying(attached(ScrollerStyle::Overlay), told, |app| {
            claim(app);
            cell_by_now(app).expect("the display told the cell");
            read_by_now(app);
            let tile = |n| arrangement_tile(app.state(), app.state(), tile_ask(n));
            let n = window_once(app, |state| state.phase().settled).1.n;
            let settled = [tile(Some(n)), tile(None)];
            let moving = while_moving(app, || tile(Some(n)));
            let (_, again) = window_once(app, |state| state.phase().settled && state.n > n);
            let anew = [tile(Some(again.n)), tile(Some(n)), tile(None)];
            (settled, moving, anew)
        });

    let window = Ok(FirstSize::NotYet {
        missing: Missing::Window,
    });
    let ready = |answer: &Result<_, _>| matches!(answer, Ok(FirstSize::Ready { .. }));
    assert!(ready(&settled[0]), "measured in it: {:?}", settled[0]);
    assert_eq!(settled[1], window, "measured in no view");
    assert_eq!(moving, window, "the window moving, measured in it before");
    assert!(
        ready(&anew[0]),
        "settled anew, measured in it: {:?}",
        anew[0]
    );
    assert_eq!(anew[1], window, "measured in the window settled before");
    assert_eq!(anew[2], window, "measured in no view");
}

/// The frame door, asked at the stage's area once the display told the
/// cell, gives each tile the cells its hole holds there: the grid the tile
/// door sizes it by, to the bit, said to the page with whether a whole cell
/// fits. Asked without an area, its answer says nothing of cells.
#[test]
fn the_frame_door_asked_at_the_stage_s_area_gives_each_tile_the_tile_door_s_grid() {
    let (told, _) = channel();
    let (sized, counted, plain) =
        in_the_app_saying(attached(ScrollerStyle::Overlay), told, |app| {
            claim(app);
            cell_by_now(app).expect("the display told the cell");
            read_by_now(app);
            let n = window_once(app, |state| state.phase().settled).1.n;
            (
                arrangement_tile(app.state(), app.state(), tile_ask(Some(n))),
                arrangement_frame(app.state(), vec![ask()], Some(AREA)),
                arrangement_frame(app.state(), vec![ask()], None),
            )
        });

    let Ok(FirstSize::Ready { grid }) = sized else {
        panic!("no first size: {sized:?}");
    };
    let counted = counted.expect("a frame, the chrome in");
    let tile = counted.frames[0]
        .tiles
        .iter()
        .find(|tile| tile.pane == PaneId(2))
        .expect("pane 2 is on a tile");
    assert_eq!(tile.cells.map(|fit| fit.grid), Some(grid));
    let said = serde_json::to_value(&counted).expect("the answer is said");
    assert_eq!(
        said["frames"][0]["tiles"][1]["cells"],
        json!({ "grid": { "cols": grid.cols, "rows": grid.rows }, "whole": true })
    );
    let said =
        serde_json::to_value(plain.expect("a frame, the chrome in")).expect("the answer is said");
    let laid = said["frames"][0]["tiles"][1]
        .as_object()
        .expect("a tile is an object");
    assert!(laid.contains_key("hole"), "{laid:?}");
    assert!(!laid.contains_key("cells"), "{laid:?}");
}

/// The divider between the two of [`ask`], pressed at [`AREA`], moving
/// with the boundaries linked to it.
fn track_ask(before: u64, after: u64) -> TrackAsk {
    TrackAsk {
        frame: ask(),
        area: AREA,
        between: Between {
            before: PaneId(before),
            after: PaneId(after),
        },
        alone: false,
    }
}

/// The track door lays a divider's track from the state the machine last
/// published — refused with its code until the chrome is fed and the
/// display told the cell, and for a divider the frame has not — said to
/// the page in the wire's words.
#[test]
fn the_track_door_lays_a_divider_s_track_once_the_chrome_and_the_cell_are_in() {
    let (told, _) = channel();
    let divider = |before, after| PressAsk::Divider(track_ask(before, after));
    let (unfed, uncelled, state, laid, none) =
        in_the_app_saying(attached(ScrollerStyle::Overlay), told, move |app| {
            let unfed = arrangement_track(app.state(), divider(1, 2));
            took(app, numbered(app, Feed::Chrome { chrome: CHROME }));
            let uncelled = arrangement_track(app.state(), divider(1, 2));
            claim(app);
            cell_by_now(app).expect("the display told the cell");
            let state = took(app, numbered(app, Feed::Chrome { chrome: CHROME }));
            (
                unfed,
                uncelled,
                state,
                arrangement_track(app.state(), divider(1, 2)),
                arrangement_track(app.state(), divider(2, 1)),
            )
        });

    assert_eq!(unfed, Err(TrackRefusal::NoChrome), "nothing fed yet");
    assert_eq!(uncelled, Err(TrackRefusal::NoCell), "no cell told yet");
    assert_eq!(
        none,
        Err(TrackRefusal::NoDivider),
        "no divider the other way"
    );
    let laid = laid.expect("a track, the chrome and the cell in");
    let said = serde_json::to_value(&laid).expect("the answer is said");
    let Pressed::Divider(laid) = laid else {
        panic!("a divider's track: {laid:?}");
    };
    assert_eq!(
        *laid,
        track(&state, laid.rev, &track_ask(1, 2)).expect("a track")
    );
    assert_eq!(said["kind"], json!("divider"));
    assert_eq!(said["axis"], json!("across"));
    assert_eq!(
        said["moving"],
        json!([{ "before": "pane-1", "after": "pane-2" }])
    );
    assert_eq!(
        said["riders"],
        json!([
            { "pane": "pane-1", "edge": "right" },
            { "pane": "pane-2", "edge": "left" },
        ])
    );
    assert_eq!(said["after"]["side"], json!(["pane-2"]));
    assert_eq!(
        serde_json::to_value(TrackRefusal::NoDivider).expect("the refusal is said"),
        json!({ "kind": "noDivider" })
    );
}

/// The corner of a team of three — in the even grid, 1 and 2 over 3 —
/// where the divider between 1 and 2 meets the one between `down.0` and
/// `down.1`, pressed at [`AREA`], its boundaries moving with those linked.
fn corner_ask(down: (u64, u64)) -> CornerAsk {
    CornerAsk {
        frame: FrameAsk {
            members: vec![PaneId(1), PaneId(2), PaneId(3)],
            ..ask()
        },
        area: AREA,
        across: Between {
            before: PaneId(1),
            after: PaneId(2),
        },
        down: Between {
            before: PaneId(down.0),
            after: PaneId(down.1),
        },
        alone: false,
    }
}

/// The track door lays a corner's two tracks from the state the machine
/// last published, asked in the page's words — refused with its code until
/// the chrome is fed and the display told the cell, and where the dividers
/// asked do not meet — said to the page in the wire's words.
#[test]
fn the_track_door_lays_a_corner_s_two_tracks_once_the_chrome_and_the_cell_are_in() {
    let (told, _) = channel();
    let corner = |down| PressAsk::Corner(corner_ask(down));
    // The page's ask of the corner where the divider between 1 and 2 ends
    // on the one below them.
    let page = json!({
        "kind": "corner",
        "frame": {
            "team": "team-1",
            "members": ["pane-1", "pane-2", "pane-3"],
            "view": { "hidden": [], "maximized": null },
        },
        "area": { "width": AREA.width, "height": AREA.height },
        "across": { "before": "pane-1", "after": "pane-2" },
        "down": { "before": "pane-2", "after": "pane-3" },
        "alone": false,
    });
    let asked: PressAsk = serde_json::from_value(page).expect("the page's ask is read");
    assert_eq!(asked, corner((2, 3)));
    let (unfed, uncelled, state, laid, nowhere) =
        in_the_app_saying(attached(ScrollerStyle::Overlay), told, move |app| {
            let unfed = arrangement_track(app.state(), corner((2, 3)));
            took(app, numbered(app, Feed::Chrome { chrome: CHROME }));
            let uncelled = arrangement_track(app.state(), corner((2, 3)));
            claim(app);
            cell_by_now(app).expect("the display told the cell");
            let state = took(app, numbered(app, Feed::Chrome { chrome: CHROME }));
            (
                unfed,
                uncelled,
                state,
                arrangement_track(app.state(), asked),
                arrangement_track(app.state(), corner((1, 2))),
            )
        });

    assert_eq!(unfed, Err(TrackRefusal::NoChrome), "nothing fed yet");
    assert_eq!(uncelled, Err(TrackRefusal::NoCell), "no cell told yet");
    assert_eq!(nowhere, Err(TrackRefusal::NoCorner), "the two do not meet");
    let laid = laid.expect("a corner's tracks, the chrome and the cell in");
    let said = serde_json::to_value(&laid).expect("the answer is said");
    let Pressed::Corner(tracks) = laid else {
        panic!("a corner's tracks: {laid:?}");
    };
    assert_eq!(
        *tracks,
        corner_track(&state, tracks.rev, &corner_ask((2, 3))).expect("a corner's tracks")
    );
    assert_eq!(said["kind"], json!("corner"));
    assert_eq!(said["across"]["axis"], json!("across"));
    assert_eq!(
        said["across"]["moving"],
        json!([{ "before": "pane-1", "after": "pane-2" }])
    );
    assert_eq!(said["down"]["axis"], json!("down"));
    assert_eq!(
        said["down"]["moving"],
        json!([{ "before": "pane-2", "after": "pane-3" }])
    );
    assert_eq!(said["past"].as_array().map(Vec::len), Some(8));
    assert_eq!(
        said["past"][0],
        json!({ "across": "before", "down": null, "side": ["pane-1"] })
    );
    assert_eq!(
        said["past"][7],
        json!({ "across": "after", "down": "after", "side": ["pane-2", "pane-3"] })
    );
    assert_eq!(
        serde_json::to_value(TrackRefusal::NoCorner).expect("the refusal is said"),
        json!({ "kind": "noCorner" })
    );
}

/// The move of `source` of the team of [`ask`] by its header, at [`AREA`].
fn zones_ask(source: u64) -> ZonesAsk {
    ZonesAsk {
        frame: ask(),
        area: AREA,
        source: PaneId(source),
    }
}

/// The zones door lays a moved tile's zones from the state the machine last
/// published, asked in the page's words — refused with its code until the
/// chrome is fed and the display told the cell, and for a source on no tile
/// — said to the page in the wire's words.
#[test]
fn the_zones_door_lays_a_moved_tile_s_zones_once_the_chrome_and_the_cell_are_in() {
    let (told, _) = channel();
    let page = json!({
        "frame": {
            "team": "team-1",
            "members": ["pane-1", "pane-2"],
            "view": { "hidden": [], "maximized": null },
        },
        "area": { "width": AREA.width, "height": AREA.height },
        "source": "pane-2",
    });
    let asked: ZonesAsk = serde_json::from_value(page).expect("the page's ask is read");
    assert_eq!(asked, zones_ask(2));
    let (unfed, uncelled, state, laid, nowhere) =
        in_the_app_saying(attached(ScrollerStyle::Overlay), told, move |app| {
            let unfed = arrangement_zones(app.state(), zones_ask(2));
            took(app, numbered(app, Feed::Chrome { chrome: CHROME }));
            let uncelled = arrangement_zones(app.state(), zones_ask(2));
            claim(app);
            cell_by_now(app).expect("the display told the cell");
            let state = took(app, numbered(app, Feed::Chrome { chrome: CHROME }));
            (
                unfed,
                uncelled,
                state,
                arrangement_zones(app.state(), asked),
                arrangement_zones(app.state(), zones_ask(9)),
            )
        });

    assert_eq!(unfed, Err(ZonesRefusal::NoChrome), "nothing fed yet");
    assert_eq!(uncelled, Err(ZonesRefusal::NoCell), "no cell told yet");
    assert_eq!(nowhere, Err(ZonesRefusal::NoSource), "no such member");
    let laid = laid.expect("zones, the chrome and the cell in");
    assert_eq!(laid, zones(&state, &zones_ask(2)).expect("zones"));
    let said = serde_json::to_value(&laid).expect("the answer is said");
    assert_eq!(said["source"], json!("pane-2"));
    assert_eq!(said["targets"].as_array().map(Vec::len), Some(1));
    let target = &said["targets"][0];
    assert_eq!(target["pane"], json!("pane-1"));
    let hows: Vec<&Value> = target["zones"]
        .as_array()
        .expect("zones")
        .iter()
        .map(|zone| &zone["how"])
        .collect();
    assert_eq!(
        hows,
        [
            &json!("swap"),
            &json!("left"),
            &json!("right"),
            &json!("above"),
            &json!("below")
        ]
    );
    // Swapped, the two trade places; on 1's right, 2 stands where it is.
    let swap = &target["zones"][0];
    assert_eq!(swap["rects"].as_array().map(Vec::len), Some(2));
    assert_eq!(swap["lands"]["kind"], json!("moves"));
    assert_eq!(swap["lands"]["tiles"][0]["pane"], json!("pane-1"));
    assert!(swap["lands"]["tiles"][0]["grid"]["cols"].is_number());
    assert_eq!(target["zones"][2]["lands"], json!({ "kind": "stays" }));
    let tile = said["sourceTile"].as_object().expect("the source's tile");
    for edge in ["left", "top", "right", "bottom"] {
        assert!(tile[edge].is_number(), "{tile:?}");
    }
    assert!(said["frame"]["tiles"][1]["cells"].is_object());
    assert_eq!(
        serde_json::to_value(ZonesRefusal::NoSource).expect("the refusal is said"),
        json!({ "kind": "noSource" })
    );
    assert_eq!(
        serde_json::to_value(Lands::NoRoom).expect("no room is said"),
        json!({ "kind": "noRoom" })
    );
}

/// The one view the terminal's test lays out.
const VIEW: ViewId = ViewId(1);

/// The grid `view` is first drawn at: its Frame's rows and their cells.
fn first_drawn(told: &Receiver<Told>, view: ViewId) -> Grid {
    loop {
        match told.recv_timeout(PATIENCE) {
            Ok(Told::Show(shown, frame)) if shown == view => {
                let cols = frame.rows.first().map_or(0, |row| row.cells.len());
                return Grid {
                    cols: u16::try_from(cols).expect("a row's cells"),
                    rows: u16::try_from(frame.rows.len()).expect("a frame's rows"),
                };
            }
            Ok(_) => {}
            Err(_) => panic!("{view:?} was never drawn"),
        }
    }
}

/// The door and the views count a tile from the same form, area and cell:
/// a terminal opened at the tile door's first size, laid out by the page
/// with its hole's form from the frame door and the stage's area, is drawn
/// at that size, and its program hears no size.
#[test]
fn a_terminal_opened_at_its_tile_s_first_size_hears_no_size_from_its_first_layout() {
    let (tell, told) = channel();
    let home = tempfile::tempdir().unwrap();
    let window = move |_: &AppHandle<MockRuntime>| -> Box<dyn WindowDisplay> {
        Box::new(RecordingWindow::new(move |told| {
            let _ = tell.send(told);
        }))
    };
    let app = crate::tests::mock_app_showing(home.path(), window, test_app::screens);
    let (first, drawn, heard) = meet(app, move |app| {
        let core = app.state::<TerminalCore>().inner().clone();
        let sessions = app.state::<SessionMachine>().inner().clone();
        let (facts, heard) = sink();
        core.claim(theme(), TEXT, facts)
            .expect("the terminals start");
        cell_by_now(app).expect("the display told the cell");
        read_by_now(app);
        let n = window_once(app, |state| state.phase().settled).1.n;
        let first = arrangement_tile(app.state(), app.state(), tile_ask(Some(n)));
        let Ok(FirstSize::Ready { grid }) = first else {
            panic!("no first size: {first:?}");
        };
        let framed = arrangement_frame(app.state(), vec![ask()], None).expect("the chrome is in");
        let hole = framed.frames[0]
            .tiles
            .iter()
            .find(|tile| tile.pane == PaneId(2))
            .expect("pane 2 is on a tile")
            .hole;
        tauri::async_runtime::block_on(async move {
            let (id, _page) = shell_at(&sessions, &core, 2, grid, SAYS_SIZES).await;
            hear(&heard, &title(id, "ready"));
            hear(&heard, &TerminalFact::Launched { session: id });
            // Its hole where the display places it: the view is counted by
            // its form at the stage's area, not by this box.
            let placed = Placed {
                view: VIEW,
                rect: CssRect {
                    x: 6.0,
                    y: 0.0,
                    width: 480.0,
                    height: 560.0,
                },
                clip: None,
            };
            let layout = Layout {
                epoch: Epoch(1),
                shown: vec![placed],
                ghost: None,
                blur: 0.0,
                gone: Vec::new(),
                held: false,
                stage: Some(AREA),
            };
            let view = ViewTerminal {
                view: VIEW,
                session: id,
                form: Some(hole),
                input: true,
            };
            core.layout(layout, &[view]);
            let drawn = first_drawn(&told, VIEW);
            // Past the wait a size settles in: none came.
            std::thread::sleep(QUIET);
            core.input(id, enter());
            let said = next_heard(&heard, id);
            sessions.stop_and_wait(id).await;
            (grid, drawn, said)
        })
    });

    // Pane 2 of two, side by side at 1000 × 600: (1000 − 12 − 6) / 2 − 2 =
    // 489 px across at 8 a cell, 600 − 6 − 2 − 28 = 564 px down at 16.
    assert_eq!(first, Grid { cols: 61, rows: 35 }, "the tile's first size");
    assert_eq!(drawn, first, "the views count the door's grid");
    assert_eq!(
        heard,
        (0, format!("{} {}", first.rows, first.cols)),
        "no size heard: the one it opened at"
    );
}

/// The arrangement's machine alone, started as the app's setup starts it —
/// on the shapes kept in the test's home — on Tauri's test runtime, its
/// doors called with what it manages.
fn started() -> tauri::App<MockRuntime> {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("the app builds on the test runtime");
    super::start(&app).expect("the test's home");
    app
}

/// The home the machine keeps its shapes in: the test's own.
fn home() -> std::path::PathBuf {
    crate::paths::keepdeck_home().expect("the test's home")
}

/// The shapes' file in `home`, as a build writes it.
fn shapes_file(home: &Path) -> std::path::PathBuf {
    home.join("arrangements.json")
}

/// The shapes' file in `home`, keeping [`team`]'s shape as `tree`, said in
/// the file's form, and no arrival — as the machine wrote it before.
fn kept_in(home: &Path, tree: Value) {
    let file = json!({
        "version": 1,
        "teams": {"team-1": {"v": 1, "shape": tree}},
        "arrivals": {},
    });
    std::fs::write(shapes_file(home), file.to_string()).expect("the shapes' file written");
}

/// What the shapes' file in `home` holds, read as JSON.
fn on_disk(home: &Path) -> Value {
    let text = std::fs::read_to_string(shapes_file(home)).expect("the shapes' file");
    serde_json::from_str(&text).expect("the shapes' file is JSON")
}

/// The team the page's messages are about.
fn team() -> TeamId {
    TeamId("team-1".into())
}

/// A member at `pane`, sitting at `address`.
fn member(pane: u64, address: &str) -> PageMember {
    PageMember {
        pane: PaneId(pane),
        seat: Seat::at(address),
    }
}

/// The deck as it loaded whole, [`team`] its one team of `members`.
fn deck(members: Vec<PageMember>) -> Feed {
    Feed::Deck {
        loaded: Load::Loaded,
        rosters: vec![PageRoster {
            team: team(),
            members,
        }],
    }
}

/// `pane`'s tile.
fn leaf(pane: u64) -> Tree {
    Tree::Leaf { pane: PaneId(pane) }
}

/// A split along `axis` of `parts`, each its weight and its tree.
fn split(axis: Axis, parts: Vec<(f64, Tree)>) -> Tree {
    Tree::Split {
        axis,
        parts: parts
            .into_iter()
            .map(|(weight, tree)| Part { weight, tree })
            .collect(),
    }
}

/// The person's arrangement of a lead and two: the lead alone on the left,
/// three fifths of the width; panes 2 and 3 over each other on the right.
fn arranged() -> Tree {
    split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(3))])),
        ],
    )
}

/// [`team`] as the page hears it, arranged with its members at `places` in
/// its tree's order: pane 1 its lead, the even grid and lead + others
/// offered, nothing to undo.
fn arranged_as(places: &[u64]) -> TeamShape {
    TeamShape {
        team: team(),
        custom: true,
        places: places.iter().copied().map(PaneId).collect(),
        lead: Some(PaneId(1)),
        offers: Offers {
            even: Offer::Open,
            lead_others: Offer::Open,
            undo: Offer::Refused {
                refusal: Refusal::NothingToUndo,
            },
        },
        undo: None,
    }
}

/// [`arranged`], in the shapes' file's form.
fn arranged_on_disk() -> Value {
    json!({"kind": "split", "axis": "across", "parts": [
        {"weight": 3.0, "tree": {"kind": "leaf", "pane": "pane-1"}},
        {"weight": 2.0, "tree": {"kind": "split", "axis": "down", "parts": [
            {"weight": 1.0, "tree": {"kind": "leaf", "pane": "pane-2"}},
            {"weight": 1.0, "tree": {"kind": "leaf", "pane": "pane-3"}},
        ]}},
    ]})
}

#[test]
fn the_feed_door_numbers_the_page_s_messages_in_order_and_answers_an_arrival_with_how_it_went() {
    let app = started();
    let app = app.handle();
    read_by_now(app);
    let lead_and_one = vec![member(1, "lead"), member(2, "impl-1")];
    let mut three = lead_and_one.clone();
    three.push(member(3, "impl-2"));
    let answers = [
        feed(app, Feed::Chrome { chrome: CHROME }),
        feed(app, deck(lead_and_one)),
        feed(
            app,
            Feed::Roster(PageRoster {
                team: team(),
                members: three,
            }),
        ),
        feed(
            app,
            Feed::Arrived {
                team: team(),
                pane: PaneId(4),
                after: Source(Some(PaneId(2))),
            },
        ),
        feed(
            app,
            Feed::Roster(PageRoster {
                team: team(),
                members: Vec::new(),
            }),
        ),
    ];

    assert_eq!(
        answers,
        [
            Fed::Numbered { n: 1 },
            Fed::Numbered { n: 2 },
            Fed::Numbered { n: 3 },
            Fed::Arrived {
                arrival: Arrival::Saved
            },
            Fed::Numbered { n: 4 },
        ],
        "each message numbered after the last, an arrival answered with how it went and numbered not"
    );
}

/// A fork heard landing is in the shapes' file by the time its arrival is
/// answered `Saved`: a crash after it leaves the deck holding the fork and
/// the file its source, and the machine started again on that file stands
/// the fork right after its source.
#[test]
fn a_fork_heard_is_on_disk_by_its_answer_and_stands_after_its_source_once_the_machine_starts_again()
{
    let home = home();
    kept_in(&home, arranged_on_disk());
    let three = vec![member(1, "lead"), member(2, "impl-1"), member(3, "impl-2")];
    let mut forked = three.clone();
    forked.push(member(4, "impl-3"));

    let app = started();
    read_by_now(app.handle());
    numbered(app.handle(), deck(three));
    let arrived = feed(
        app.handle(),
        Feed::Arrived {
            team: team(),
            pane: PaneId(4),
            after: Source(Some(PaneId(2))),
        },
    );
    let kept = on_disk(&home);
    drop(app);

    assert_eq!(
        arrived,
        Fed::Arrived {
            arrival: Arrival::Saved
        }
    );
    assert_eq!(
        kept,
        json!({
            "version": 1,
            "teams": {"team-1": {"v": 1, "shape": arranged_on_disk()}},
            "arrivals": {"team-1": {"pane-4": "pane-2"}},
        }),
        "the arrival is in the file, the fork's place not yet"
    );

    let app = started();
    read_by_now(app.handle());
    let n = numbered(app.handle(), deck(forked));
    let snapshot = Snapshot::of(&took(app.handle(), n));

    assert_eq!(
        snapshot.teams,
        [arranged_as(&[1, 2, 4, 3])],
        "the fork right after its source, the deck's order notwithstanding"
    );
}

/// A fork whose landing names as its source no pane's id — a landing
/// another build wrote, or one edited by hand — is read by the door as one
/// naming none: its arrival is answered as any is, and the fork stands as
/// any newcomer does.
#[test]
fn an_arrival_naming_no_pane_as_its_source_is_answered_and_its_fork_stands_as_any_newcomer() {
    kept_in(&home(), arranged_on_disk());
    let three = vec![member(1, "lead"), member(2, "impl-1"), member(3, "impl-2")];
    let mut forked = three.clone();
    forked.push(member(4, "impl-3"));
    let app = started();
    let app = app.handle();
    read_by_now(app);
    numbered(app, deck(three));
    let message: Feed = serde_json::from_value(json!({
        "kind": "arrived", "team": "team-1", "pane": "pane-4", "after": "team-2",
    }))
    .expect("the door reads the page's message");

    assert_eq!(
        feed(app, message),
        Fed::Arrived {
            arrival: Arrival::Saved
        },
        "answered, nothing to wait for"
    );
    let n = numbered(
        app,
        Feed::Roster(PageRoster {
            team: team(),
            members: forked,
        }),
    );
    let state = took(app, n);
    assert!(state.arrivals.is_empty(), "no source kept");
    assert_eq!(
        Snapshot::of(&state).teams,
        [arranged_as(&[1, 2, 3, 4])],
        "the fork after the newest, as any newcomer"
    );
}

/// Who leads is the roles' word on the seat the page tells: a newcomer
/// beside the lead's group halves the newest member's tile, where without
/// a lead it would stand in the group beside it.
#[test]
fn the_member_the_page_seats_at_the_head_s_place_is_the_lead_a_newcomer_stands_by() {
    kept_in(
        &home(),
        json!({"kind": "split", "axis": "across", "parts": [
            {"weight": 3.0, "tree": {"kind": "leaf", "pane": "pane-1"}},
            {"weight": 2.0, "tree": {"kind": "leaf", "pane": "pane-2"}},
        ]}),
    );
    let app = started();
    let app = app.handle();
    read_by_now(app);
    numbered(app, deck(vec![member(1, "lead"), member(2, "impl-1")]));
    let n = numbered(
        app,
        Feed::Roster(PageRoster {
            team: team(),
            members: vec![member(1, "lead"), member(2, "impl-1"), member(3, "impl-2")],
        }),
    );
    let state = took(app, n);

    assert_eq!(
        state.rows.get(&team()).map(|row| &row.shape),
        Some(&Shape::Custom(arranged())),
        "the lead in the newest's group: the newcomer halves the newest's tile"
    );
}

/// The frame door lays a team in the shape the machine keeps for it, not
/// in the even grid.
#[test]
fn the_frame_door_lays_a_team_in_the_shape_kept_for_it() {
    kept_in(&home(), arranged_on_disk());
    let app = started();
    let app = app.handle();
    read_by_now(app);
    numbered(app, Feed::Chrome { chrome: CHROME });
    let n = numbered(
        app,
        deck(vec![
            member(1, "lead"),
            member(2, "impl-1"),
            member(3, "impl-2"),
        ]),
    );
    took(app, n);
    let ask = FrameAsk {
        team: team(),
        members: vec![PaneId(1), PaneId(2), PaneId(3)],
        view: StageView {
            hidden: Vec::new(),
            maximized: None,
        },
        was: None,
    };
    let framed = arrangement_frame(app.state(), vec![ask.clone()], None).expect("the chrome is in");

    let arranged = frame(&CHROME, &ask, &Shape::Custom(arranged()));
    assert_ne!(arranged, frame(&CHROME, &ask, &Shape::Even));
    assert_eq!(framed.frames, [arranged]);
}

/// What the ask door answers `intent` of [`team`] with.
fn asked(app: &AppHandle<MockRuntime>, intent: Intent) -> Answered {
    let answered = tauri::async_runtime::block_on(arrangement_ask(app.state(), team(), intent));
    answered.expect("the machine answered")
}

/// The ask door answers with the machine's outcome, a refusal with its code:
/// a team with nothing done to it has nothing to undo, once the shapes'
/// file is read.
#[test]
fn the_ask_door_answers_undo_on_a_fresh_machine_with_nothing_to_undo() {
    let app = started();
    read_by_now(app.handle());

    assert_eq!(
        asked(app.handle(), Intent::Undo).outcome,
        Outcome::Refused {
            refusal: Refusal::NothingToUndo
        }
    );
}

/// The ask door answers an intent with the version of the state it was
/// answered in: the frame door, asked after it, lays the team as the
/// outcome made it, of that version or a newer one — lead + others, then
/// the even grid once Undo took it back; and then there is nothing to undo.
#[test]
fn the_frame_door_asked_after_the_ask_door_lays_the_team_as_its_answer_made_it() {
    let app = started();
    let app = app.handle();
    read_by_now(app);
    numbered(app, Feed::Chrome { chrome: CHROME });
    let n = numbered(
        app,
        deck(vec![
            member(1, "lead"),
            member(2, "impl-1"),
            member(3, "impl-2"),
        ]),
    );
    took(app, n);
    let ask = FrameAsk {
        team: team(),
        members: vec![PaneId(1), PaneId(2), PaneId(3)],
        view: StageView {
            hidden: Vec::new(),
            maximized: None,
        },
        was: None,
    };
    let framed =
        || arrangement_frame(app.state(), vec![ask.clone()], None).expect("the chrome is in");

    let led = asked(app, Intent::LeadOthers);
    let laid = framed();
    let undone = asked(app, Intent::Undo);
    let even = framed();
    let again = asked(app, Intent::Undo);

    let members: Vec<Member> = [(1, true), (2, false), (3, false)]
        .into_iter()
        .map(|(pane, lead)| Member {
            pane: PaneId(pane),
            lead,
        })
        .collect();
    let lead_and_others = frame(
        &CHROME,
        &ask,
        &Shape::Custom(lead_others(PaneId(1), &members)),
    );
    assert_ne!(lead_and_others, frame(&CHROME, &ask, &Shape::Even));
    assert_eq!(
        led.outcome,
        Outcome::Applied {
            step: UndoKind::LeadOthers { lead: PaneId(1) }
        }
    );
    assert!(laid.rev >= led.rev, "{} before {}", laid.rev, led.rev);
    assert_eq!(laid.frames, [lead_and_others], "lead + others");
    assert_eq!(undone.outcome, Outcome::Undone { unhide: Vec::new() });
    assert!(undone.rev > led.rev, "taken back in a later state");
    assert!(even.rev >= undone.rev, "{} before {}", even.rev, undone.rev);
    assert_eq!(
        even.frames,
        [frame(&CHROME, &ask, &Shape::Even)],
        "the even grid again"
    );
    assert_eq!(
        again.outcome,
        Outcome::Refused {
            refusal: Refusal::NothingToUndo
        }
    );
}

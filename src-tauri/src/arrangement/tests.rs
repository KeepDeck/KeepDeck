//! The arrangement in the glue, on the app as `compose` builds it on Tauri's
//! test runtime: the machine its setup starts judges in the window's least
//! frame, the chrome the page feeds through the feed door is what the frame
//! door lays frames with, what the window's display says a hole's cells are
//! counted with reaches the machine in the call the display says it in, and
//! a tile's hole comes back from the page to the bit. The rules themselves
//! are the crate's tests'.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_arrangement::domain::chrome::{Chrome, Padding, Reference};
use keepdeck_arrangement::domain::frame::{frame, FrameAsk, FrameRefusal, StageView};
use keepdeck_arrangement::domain::machine::Feed;
use keepdeck_arrangement::infrastructure::Arrangement;
use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal::domain::display::{cell_facts, DisplayFact, ScrollerStyle, TerminalDisplay};
use keepdeck_terminal::domain::metrics::{CellMetrics, TextSize};
use keepdeck_terminal::infrastructure::terminals::Terminals;
use keepdeck_terminal_api::{CellFacts, HoleForm};
use keepdeck_window::domain::frame::MIN_FRAME;
use tauri::ipc::Channel;
use tauri::test::MockRuntime;
use tauri::{AppHandle, Manager};

use super::{arrangement_feed, arrangement_frame, arrangement_subscribe};
use crate::terminal_core::recording::{CELL, SCALE};
use crate::terminal_core::tests::{theme, TEXT};
use crate::terminal_core::{term_claim, WindowDisplay, WindowFacts};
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
    let (unfed, took, fed) = in_the_app(|app| {
        let unfed = arrangement_frame(app.state(), vec![ask()]);
        let n = arrangement_feed(app.state(), Feed::Chrome { chrome: CHROME });
        let mut states = app.state::<Arrangement>().state();
        let took = tauri::async_runtime::block_on(async move {
            let took = states.wait_for(|at| at.value.seen >= n);
            tokio::time::timeout(PATIENCE, took)
                .await
                .is_ok_and(|took| took.is_ok())
        });
        (unfed, took, arrangement_frame(app.state(), vec![ask()]))
    });

    assert_eq!(unfed, Err(FrameRefusal::NoChrome), "nothing fed yet");
    assert!(took, "the machine never said it took the page's chrome");
    let fed = fed.expect("a frame, the chrome in");
    assert_eq!(
        fed.frames,
        [frame(&CHROME, &ask())],
        "laid with the chrome fed"
    );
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

/// The cell the machine holds once it took a message of the page's fed now —
/// so once it took every event sent it before.
fn cell_by_now(app: &AppHandle<MockRuntime>) -> Option<CellFacts> {
    let n = arrangement_feed(app.state(), Feed::Chrome { chrome: CHROME });
    let mut states = app.state::<Arrangement>().state();
    tauri::async_runtime::block_on(async move {
        let took = tokio::time::timeout(PATIENCE, states.wait_for(|at| at.value.seen >= n)).await;
        let at = took
            .expect("the machine never said it took the page's message")
            .expect("the machine");
        at.value.cell
    })
}

#[test]
fn the_cell_the_display_says_inside_the_claim_is_the_machine_s_before_the_claim_answers() {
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
                };
                for tile in frame(&chrome, &ask).tiles {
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

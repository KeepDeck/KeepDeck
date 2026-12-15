//! The glue of the app's window: the window Tauri is asked for at a
//! placement, the screens read in points, tauri.conf.json leaving the frame
//! to the machine, and the app on Tauri's test runtime — composed as the
//! host harness composes it — whose window is the one its machine built,
//! from the frame kept in the home, and whose changes are read anew for the
//! machine, and whose phase the page hears through its door. The test
//! runtime keeps no window's place or size, so where the window stands is
//! the domain's tests' and the real window's (scripts/smoke-window.sh).

use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use keepdeck_window::domain::frame::{Frame, Point, Rect, Screen, Seen, Size, DEFAULT_SIZE};
use keepdeck_window::domain::machine::State;
use keepdeck_window::infrastructure::file::WINDOW_FILE;
use keepdeck_window::infrastructure::WindowFrame;
use serde_json::{json, Value};
use tauri::ipc::Channel;
use tauri::test::MockRuntime;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WindowEvent};

use super::{
    built, on_window_event, screen, window_config, window_subscribe, MainWindow, Page, MAIN,
};
use crate::test_app;

/// The window tauri.conf.json declares, as Tauri reads it.
fn entry() -> tauri::utils::config::WindowConfig {
    let context = test_app::context();
    let windows = &context.config().app.windows;
    assert_eq!(windows.len(), 1, "the app has one window");
    windows[0].clone()
}

/// The laptop's screen, the main one, in points.
const LAPTOP: Screen = Screen {
    frame: Rect {
        x: 0.0,
        y: 0.0,
        width: 1512.0,
        height: 982.0,
    },
    main: true,
};

/// A monitor left of the laptop, not the main one.
const LEFT: Screen = Screen {
    frame: Rect {
        x: -1920.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    },
    main: false,
};

fn kept(x: f64, y: f64) -> Frame {
    Frame {
        rect: Some(Rect {
            x,
            y,
            width: 1000.0,
            height: 700.25,
        }),
        fullscreen: false,
    }
}

#[test]
fn a_window_kept_on_a_screen_is_asked_for_in_its_frame() {
    // Most of it on the monitor left of the laptop.
    let config = window_config(&entry(), &kept(-900.0, -20.5), &[LAPTOP, LEFT]);
    assert_eq!((config.x, config.y), (Some(-900.0), Some(-20.5)));
    assert_eq!((config.width, config.height), (1000.0, 700.25));
    assert_eq!(
        (config.min_width, config.min_height),
        (Some(800.0), Some(500.0))
    );
}

/// The hook builds the window where the domain places it among the screens
/// it read: a frame kept on a monitor no longer connected opens at the
/// default size in the middle of the main screen, not out of sight.
#[test]
fn a_window_kept_off_every_screen_is_asked_for_in_the_middle_of_the_main_one() {
    let config = window_config(&entry(), &kept(9000.0, 9000.0), &[LEFT, LAPTOP]);
    assert_eq!((config.x, config.y), (Some(116.0), Some(91.0)));
    assert_eq!((config.width, config.height), (1280.0, 800.0));
    assert_eq!(
        (config.min_width, config.min_height),
        (Some(800.0), Some(500.0))
    );
}

#[test]
fn a_window_with_no_frame_kept_is_placed_by_the_system_at_the_default_size() {
    let config = window_config(&entry(), &Frame::default(), &[LAPTOP]);
    assert_eq!((config.x, config.y), (None, None));
    assert_eq!((config.width, config.height), (1280.0, 800.0));
    assert_eq!(
        (config.min_width, config.min_height),
        (Some(800.0), Some(500.0))
    );
    assert_eq!(
        DEFAULT_SIZE,
        Size {
            width: 1280.0,
            height: 800.0
        }
    );
}

#[test]
fn a_window_looks_as_tauri_conf_json_declares_it() {
    let entry = entry();
    let config = window_config(&entry, &Frame::default(), &[]);
    assert_eq!(entry.label, MAIN);
    assert_eq!(config.label, MAIN);
    assert_eq!(config.title, "KeepDeck");
    assert!(
        entry.background_color.is_some(),
        "the window's background is declared"
    );
    assert_eq!(config.background_color, entry.background_color);
}

/// The window's frame has one owner, its machine: the config leaves the
/// window for the code to build, and names no frame of its own.
#[test]
fn tauri_conf_json_leaves_the_window_to_its_machine() {
    let conf: serde_json::Value = serde_json::from_str(include_str!("../../tauri.conf.json"))
        .expect("tauri.conf.json is JSON");
    let windows = conf["app"]["windows"].as_array().expect("its windows");
    assert_eq!(windows.len(), 1, "the app has one window");
    let window = windows[0].as_object().expect("the window's entry");
    assert_eq!(
        window.get("create"),
        Some(&serde_json::Value::Bool(false)),
        "Tauri builds no window of its own"
    );
    for key in [
        "width",
        "height",
        "minWidth",
        "minHeight",
        "x",
        "y",
        "fullscreen",
    ] {
        assert!(
            !window.contains_key(key),
            "tauri.conf.json names the window's {key}"
        );
    }
}

/// The page's zoom is 1, with no way to change it: no window turns the zoom
/// hotkeys on, and no capability grants the page the zoom. So a CSS pixel
/// is a point, and the page lays itself out in the window's view as the
/// machine reads it.
#[test]
fn the_page_has_no_way_to_zoom() {
    let conf: serde_json::Value = serde_json::from_str(include_str!("../../tauri.conf.json"))
        .expect("tauri.conf.json is JSON");
    for window in conf["app"]["windows"].as_array().expect("its windows") {
        assert_ne!(
            window.get("zoomHotkeysEnabled"),
            Some(&serde_json::Value::Bool(true)),
            "a window turns the zoom hotkeys on"
        );
    }
    let capabilities = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let mut read = 0;
    for entry in std::fs::read_dir(&capabilities).expect("the capabilities") {
        let path = entry.expect("a capability").path();
        assert_eq!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("json"),
            "{} is not JSON, as this test reads a capability",
            path.display()
        );
        let text = std::fs::read_to_string(&path).expect("a capability reads");
        let capability: serde_json::Value =
            serde_json::from_str(&text).expect("a capability is JSON");
        for permission in capability["permissions"]
            .as_array()
            .expect("its permissions")
        {
            let name = permission
                .as_str()
                .or_else(|| permission["identifier"].as_str())
                .expect("a permission names itself");
            assert_ne!(
                name,
                "core:webview:allow-set-webview-zoom",
                "{} grants the page the zoom",
                path.display()
            );
        }
        read += 1;
    }
    assert!(read > 0, "the capabilities were read");
}

#[test]
fn a_monitor_is_a_screen_in_points() {
    // A retina screen right of the main one: Tauri gives pixels at 2.
    let right = screen(
        PhysicalPosition::new(3024, 0),
        PhysicalSize::new(3840, 2160),
        2.0,
        false,
    );
    assert_eq!(
        right,
        Screen {
            frame: Rect {
                x: 1512.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0
            },
            main: false
        }
    );
    // Above and left of the main one, at 1.
    let left = screen(
        PhysicalPosition::new(-1920, -300),
        PhysicalSize::new(1920, 1080),
        1.0,
        true,
    );
    assert_eq!(
        left,
        Screen {
            frame: Rect {
                x: -1920.0,
                y: -300.0,
                width: 1920.0,
                height: 1080.0
            },
            main: true
        }
    );
}

/// The app, composed as the host harness composes it, builds its window
/// through its machine, from the frame kept in the home: the hook reads the
/// screens once, on the main thread, while the machine holds the frame
/// read from the file; the window is the one the hook built — the test
/// builds none — and it is in its slot by the time the machine has its
/// view.
#[test]
fn the_app_s_window_is_built_by_its_machine_from_the_frame_kept() {
    let home = crate::paths::keepdeck_home().expect("the test's home");
    std::fs::write(
        home.join(WINDOW_FILE),
        r#"{"v":1,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":false}"#,
    )
    .unwrap();
    let journal = tempfile::tempdir().unwrap();
    // As the hook reads the screens, the window is not built yet: what the
    // machine holds then is what it asked the window built from.
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asking = Arc::clone(&asked);
    let app = crate::tests::mock_app(journal.path(), move |app| {
        let saved = app.state::<WindowFrame>().state().borrow().value.saved;
        asking.lock().unwrap().push((thread::current().id(), saved));
        Vec::new()
    });
    let met = Arc::new(Mutex::new(None));
    let meeting = Arc::clone(&met);
    test_app::run_with_main_window(
        app,
        move |app, window| {
            let windows: Vec<String> = app.webview_windows().into_keys().collect();
            *meeting.lock().unwrap() = Some((window.label().to_owned(), windows));
        },
        |_, _| (),
    );

    let kept = Frame {
        rect: Some(Rect {
            x: 10.0,
            y: 20.0,
            width: 1000.0,
            height: 700.0,
        }),
        fullscreen: false,
    };
    assert_eq!(
        *asked.lock().unwrap(),
        [(thread::current().id(), kept)],
        "read once, on the main thread, as the frame kept is built"
    );
    let (label, windows) = met.lock().unwrap().take().expect("the window came");
    assert_eq!(label, MAIN);
    assert_eq!(windows, [MAIN], "the app's one window is the machine's");
}

/// The build done again builds no second window, which Tauri would refuse
/// and the app end on: the window in its slot is told to the machine again.
#[test]
fn the_build_done_again_builds_no_second_window() {
    let journal = tempfile::tempdir().unwrap();
    let app = crate::tests::mock_app(journal.path(), test_app::screens);
    let met = Arc::new(Mutex::new(None));
    let meeting = Arc::clone(&met);
    test_app::run_with_main_window(
        app,
        move |app, _| {
            let slot = app.state::<MainWindow<MockRuntime>>().inner().clone();
            let page: Page<MockRuntime> = Arc::new(test_app::page);
            built(app, Frame::default(), &[], &slot, &page);
            let windows: Vec<String> = app.webview_windows().into_keys().collect();
            let slotted = slot.get().map(|window| window.label().to_owned());
            *meeting.lock().unwrap() = Some((windows, slotted));
        },
        |_, _| (),
    );

    let (windows, slotted) = met.lock().unwrap().take().expect("the window came");
    assert_eq!(windows, [MAIN], "one window");
    assert_eq!(slotted.as_deref(), Some(MAIN));
}

/// How long the machine, or the door, may take to say something before the
/// wait for it fails rather than hang.
const PATIENCE: Duration = Duration::from_secs(30);

/// The machine's state once it says `fact` of it.
fn once(machine: &WindowFrame, fact: impl Fn(&State) -> bool) -> State {
    let mut states = machine.state();
    let said = tauri::async_runtime::block_on(async move {
        let said = states.wait_for(|at| fact(&at.value));
        let said = tokio::time::timeout(PATIENCE, said).await;
        // Let go at once: the machine publishes under it.
        said.map(|at| at.map(|at| at.value.clone()))
    });
    said.expect("the machine never said so")
        .expect("the machine runs")
}

/// The next phase the page hears, as JSON.
fn next(phases: &Receiver<Value>) -> Value {
    phases
        .recv_timeout(PATIENCE)
        .expect("the door told no phase")
}

/// The page hears the window's phase as it stands, then each change of it,
/// in the form its TS type reads; a change of the machine's that leaves the
/// phase as it was is not told again.
#[test]
fn the_page_hears_the_window_s_phase_as_it_stands_and_each_change_of_it() {
    let journal = tempfile::tempdir().unwrap();
    let app = crate::tests::mock_app(journal.path(), test_app::screens);
    let heard = Arc::new(Mutex::new(None));
    let hearing = Arc::clone(&heard);
    test_app::run_with_main_window(
        app,
        move |app, _| {
            let machine = app.state::<WindowFrame>();
            let n = once(&machine, |state| state.phase().settled).n;
            let (tell, phases) = channel();
            let tell = Mutex::new(tell);
            window_subscribe(
                app.state(),
                Channel::new(move |phase| {
                    let phase: Value = phase.deserialize().expect("a phase is JSON");
                    let _ = tell.lock().unwrap().send(phase);
                    Ok(())
                }),
            );
            let as_it_stands = next(&phases);
            // Moved, its view another size: no longer settled.
            let at = |x| Seen {
                at: Point { x, y: x },
                view: Size {
                    width: 900.5,
                    height: 600.0,
                },
                page: Size {
                    width: 900.5,
                    height: 600.0,
                },
                fullscreen: false,
            };
            machine.changed(at(5.0));
            let moving = next(&phases);
            // Moved again, its view the same: the machine's state changes,
            // its phase does not.
            machine.changed(at(6.0));
            once(&machine, |state| state.seen == Some(at(6.0)));
            let settled = next(&phases);
            *hearing.lock().unwrap() = Some((n, [as_it_stands, moving, settled]));
        },
        |_, _| (),
    );

    let (n, heard) = heard.lock().unwrap().take().expect("the window came");
    let view = json!({ "width": 900.5, "height": 600.0 });
    assert_eq!(
        heard,
        [
            json!({ "settled": true, "n": n, "view": { "width": 0.0, "height": 0.0 } }),
            json!({ "settled": false, "n": n, "view": view }),
            json!({ "settled": true, "n": n + 1, "view": view }),
        ],
        "as it stands, moving once, settled anew"
    );
}

/// The machine's state once it has taken every event told it before:
/// macOS's word that the displays changed, posted after them as AppKit posts
/// it — the machine's observer tells it on this thread — and waited for, is
/// taken after them.
#[cfg(target_os = "macos")]
fn after_all(machine: &WindowFrame) -> State {
    use objc2_app_kit::NSApplicationDidChangeScreenParametersNotification;
    use objc2_foundation::NSNotificationCenter;

    let mut states = machine.state();
    let grace = states.borrow().value.grace;
    // SAFETY: AppKit's constant, set before any code runs; posted with no
    // object, as AppKit posts its own.
    unsafe {
        NSNotificationCenter::defaultCenter()
            .postNotificationName_object(NSApplicationDidChangeScreenParametersNotification, None);
    }
    let taken = tauri::async_runtime::block_on(async move {
        let taken = states.wait_for(|at| at.value.grace != grace);
        let taken = tokio::time::timeout(PATIENCE, taken).await;
        taken.map(|at| at.map(|at| at.value.clone()))
    });
    taken
        .expect("the machine took its events")
        .expect("the machine runs")
}

/// Each change of the window's size or place is read anew and told to its
/// machine; another event of the window is not. (A change of scale cannot be
/// made outside Tauri.) The window is read with the measure of the page the
/// app was given, as it was built: its page apart from its view, and
/// measured anew on each read — the measure here gives a page a pixel
/// taller each time it is asked.
#[cfg(target_os = "macos")]
#[test]
fn the_window_s_changes_are_read_anew_and_told_to_its_machine() {
    let journal = tempfile::tempdir().unwrap();
    let page = |taller: u32| Size {
        width: 800.0,
        height: 572.0 + f64::from(taller),
    };
    let measured = std::sync::atomic::AtomicU32::new(0);
    let window = |_: &AppHandle<MockRuntime>| -> Box<dyn crate::terminal_core::WindowDisplay> {
        Box::new(crate::terminal_core::recording::RecordingWindow::new(
            |_| (),
        ))
    };
    let app =
        crate::tests::mock_app_showing(journal.path(), window, test_app::screens, move |_, _| {
            Ok(page(
                measured.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
            ))
        });
    // Not the test runtime's window, which reads as nothing at the origin.
    let away = Seen {
        at: Point { x: 5.0, y: 5.0 },
        view: Size {
            width: 900.0,
            height: 600.0,
        },
        page: Size {
            width: 900.0,
            height: 600.0,
        },
        fullscreen: false,
    };
    let told = Arc::new(Mutex::new(Vec::new()));
    let telling = Arc::clone(&told);
    test_app::run_with_main_window(
        app,
        move |app, window| {
            let machine = app.state::<WindowFrame>();
            telling
                .lock()
                .unwrap()
                .push(machine.state().borrow().value.seen);
            let window = window.as_ref().window();
            for event in [
                WindowEvent::Focused(true),
                WindowEvent::Resized(PhysicalSize::new(1800, 1200)),
                WindowEvent::Moved(PhysicalPosition::new(10, 10)),
            ] {
                machine.changed(away);
                on_window_event(&window, &event);
                telling.lock().unwrap().push(after_all(&machine).seen);
            }
        },
        |_, _| (),
    );

    let read = |taller| Seen {
        at: Point { x: 0.0, y: 0.0 },
        view: Size {
            width: 0.0,
            height: 0.0,
        },
        page: page(taller),
        fullscreen: false,
    };
    assert_eq!(
        *told.lock().unwrap(),
        [Some(read(0)), Some(away), Some(read(1)), Some(read(2))],
        "Built, Focused, Resized, Moved"
    );
}

//! What the window's scenarios on the runtime share: the window's machine
//! started the way the app starts it, on a real `window.json` in a home of
//! its own, against a window that only says what it was asked; and the
//! facts they wait for. Each scenario file uses a part of it.
#![allow(dead_code)]

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_window::domain::frame::{Frame, Point, Rect, Seen, Size};
use keepdeck_window::domain::machine::{Phase, State};
use keepdeck_window::domain::port::{FrameStore, WindowControl};
use keepdeck_window::infrastructure::file::{FrameFile, WINDOW_FILE};
use keepdeck_window::infrastructure::WindowFrame;
use tokio::time::sleep;

pub const MS: Duration = Duration::from_millis(1);

/// How long a scenario waits for the machine's word before it fails rather
/// than hang: paused time jumps to it once nothing else is due.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// The frame kept in the files the scenarios start on.
pub const KEPT: Rect = Rect {
    x: 10.0,
    y: 20.0,
    width: 1000.0,
    height: 700.0,
};

pub const WINDOWED: &str =
    r#"{"v":1,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":false}"#;

/// What the machine asked of the window, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    Build(Frame),
    EnterFullscreen,
}

/// A window that only says what it was asked.
#[derive(Default)]
pub struct Window {
    calls: Mutex<Vec<Call>>,
}

impl Window {
    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

impl WindowControl for Window {
    fn build(&self, frame: Frame) {
        self.calls.lock().unwrap().push(Call::Build(frame));
    }

    fn enter_fullscreen(&self) {
        self.calls.lock().unwrap().push(Call::EnterFullscreen);
    }
}

/// The window's machine on a home of its own, holding `window_json` when
/// it is given.
pub struct Run {
    pub home: tempfile::TempDir,
    pub window: Arc<Window>,
    pub frame: WindowFrame,
}

impl Run {
    pub fn start(window_json: Option<&str>) -> Run {
        let home = tempfile::tempdir().unwrap();
        if let Some(text) = window_json {
            fs::write(home.path().join(WINDOW_FILE), text).unwrap();
        }
        let window = Arc::new(Window::default());
        let frame =
            WindowFrame::start_at(home.path(), Arc::clone(&window) as Arc<dyn WindowControl>);
        Run {
            home,
            window,
            frame,
        }
    }

    pub async fn until(&self, fact: impl Fn(&State) -> bool) -> State {
        until(&self.frame, fact).await
    }

    pub fn now(&self) -> State {
        self.frame.state().borrow().value.clone()
    }

    /// The frame in the home's `window.json`, once the saves under way have
    /// landed: a save is blocking work, and paused time does not move while
    /// one runs.
    pub async fn kept(&self) -> Option<Frame> {
        sleep(MS).await;
        FrameFile::new(self.home.path().join(WINDOW_FILE)).load()
    }
}

/// The machine's state once `fact` holds of it.
pub async fn until(frame: &WindowFrame, fact: impl Fn(&State) -> bool) -> State {
    let mut states = frame.state();
    let said = tokio::time::timeout(PATIENCE, states.wait_for(|at| fact(&at.value))).await;
    let at = said
        .expect("the machine said so in time")
        .expect("the machine");
    at.value.clone()
}

/// The window read at `rect`, out of full screen.
pub fn seen(rect: Rect) -> Seen {
    Seen {
        at: Point {
            x: rect.x,
            y: rect.y,
        },
        view: Size {
            width: rect.width,
            height: rect.height,
        },
        fullscreen: false,
    }
}

pub fn moved(x: f64) -> Rect {
    Rect { x, ..KEPT }
}

pub fn windowed(rect: Rect) -> Frame {
    Frame {
        rect: Some(rect),
        fullscreen: false,
    }
}

pub fn building(state: &State) -> bool {
    state.phase == Phase::Building
}

pub fn moving(state: &State) -> bool {
    matches!(state.phase, Phase::Moving { .. })
}

pub fn settled(n: u32) -> impl Fn(&State) -> bool {
    move |state| state.phase == Phase::Settled && state.n == n
}

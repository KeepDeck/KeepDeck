//! A feeder handed its messages one by one on the test's thread, with a real
//! emulator and the real packer: what it owes the history, the bytes it
//! tells the machine it read, and the timers it arms for the machine, its
//! own timer stepped by hand.

use std::ops::ControlFlow;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::{LineNo, RowId, Toward};

use super::{Feeder, Inbound};
use crate::domain::display::ScrollerStyle;
use crate::domain::keys::{Input, Writer};
use crate::domain::layout::ViewId;
use crate::domain::terminal::{self, Grid, PtyWriter, HOLD_BYTES, WAITS};
use crate::domain::views::{self, BLINK};
use crate::infrastructure::packer::Packer;
use crate::infrastructure::terminals::shown::Shown;
use crate::infrastructure::terminals::tests::{
    holes, lines, terminals_of, text, theme, view, Heard, Hole, Line, Pasteboard, Recorder, Said,
    A, CELL, GRID, OPEN, SCALE, WAIT,
};
use crate::infrastructure::terminals::{Common, Credit};

/// A PTY that takes everything and keeps nothing: these tests ask no
/// answer.
struct NoPty;

impl PtyWriter for NoPty {
    fn write(&self, _: Vec<u8>) {}

    fn resize(&self, _: Grid) {}
}

/// The view of A these tests show it in.
const VIEW: ViewId = ViewId(1);

/// [`VIEW`] showing `session`, in a hole of [`GRID`].
fn listed(session: SessionId) -> [Hole; 1] {
    [view(session, GRID).as_view(VIEW.0)]
}

/// `listed` laid out as the page lays it out, on `shown`.
fn lay(shown: &Shown, listed: &[Hole]) {
    shown.lay(holes(listed), &terminals_of(listed), |_, _| ());
}

/// A's feeder with its screen built and shown in [`VIEW`], its inbox, and
/// what its display is told after that view's first Frame.
fn feeder() -> (Feeder, Receiver<Inbound>, Receiver<Heard>) {
    let (inbox, inbound) = mpsc::channel();
    let (tell, heard) = mpsc::channel();
    let shown = Arc::new(Shown::default());
    shown.attach(Arc::new(Recorder(Line::to(tell))));
    lay(&shown, &listed(A));
    let mut feeder = Feeder::new(
        A,
        GRID,
        Box::new(NoPty),
        inbox,
        Arc::new(Credit::default()),
        Common {
            theme: theme(),
            waits: WAITS,
            blink: BLINK,
            packer: Arc::new(Packer::start().expect("the packer's thread")),
            out: Arc::new(|_, _| ()),
            clipboard: Arc::new(Pasteboard::default()),
            references: |_| Vec::new(),
            shown,
            closing: Arc::new(AtomicBool::new(false)),
        },
    );
    feeder.build(terminal::setup(GRID, 10_000, &theme()));
    // The display's cell, which the view is counted in, and its scrollbar
    // beside the grid.
    feeder.handle(Inbound::View(views::Event::Metrics(views::Metrics {
        cell: CELL,
        scale: SCALE,
    })));
    feeder.handle(Inbound::View(views::Event::Scroller(ScrollerStyle::Legacy)));
    feeder.handle(Inbound::View(views::Event::Laid(vec![
        listed(A)[0].listed()
    ])));
    assert!(
        matches!(said(&heard)[..], [Said::Shown(_)]),
        "the view's first Frame"
    );
    (feeder, inbound, heard)
}

/// What the display was told of the views since it was last asked: the
/// page's layouts it placed are not these tests'.
fn said(heard: &Receiver<Heard>) -> Vec<Said> {
    heard
        .try_iter()
        .map(|heard| heard.said)
        .filter(|said| !matches!(said, Said::Placed(_)))
        .collect()
}

/// The next reply of the packer, handed to the feeder.
fn reply(feeder: &mut Feeder, inbound: &Receiver<Inbound>) {
    let packed = inbound.recv_timeout(WAIT).expect("a packer's reply");
    assert!(matches!(packed, Inbound::Packed(_)), "a packer's reply");
    feeder.handle(packed);
}

#[test]
fn every_closed_block_goes_to_the_packer_and_every_reply_to_the_history() {
    let (mut feeder, inbound, _) = feeder();
    // 596 lines leave the screen: two closed blocks of 256, both sent.
    feeder.handle(Inbound::Output(lines(0..600)));
    // The view moves onto the oldest block while both are out.
    let screen = feeder.screen.as_mut().expect("the screen");
    let oldest = RowId {
        line: screen.view().first(),
        sub: 0,
    };
    screen.show(
        VIEW.0,
        usize::from(GRID.cols),
        oldest,
        usize::from(GRID.rows),
    );
    reply(&mut feeder, &inbound);
    reply(&mut feeder, &inbound);
    // Back at the bottom with the next piece: the history offers again the
    // block whose reply came while it was shown — only a reply it took.
    feeder.handle(Inbound::Output(lines(600..601)));
    reply(&mut feeder, &inbound);
    let screen = feeder.screen.as_mut().expect("the screen");
    assert!(
        screen.take_pack_job().is_none(),
        "every closed block packed"
    );
    let mut texts = Vec::new();
    screen.scan(LineNo(0), Toward::Newer, |_, text| {
        texts.push(text.text().to_string());
        ControlFlow::Continue(())
    });
    let fed: Vec<String> = (0..601).map(|n| format!("line {n}")).collect();
    assert_eq!(texts[..fed.len()], fed[..], "every line as it was fed");
}

#[test]
fn an_update_ends_once_the_bytes_read_inside_it_reach_the_limit() {
    let (mut feeder, _inbound, heard) = feeder();
    feeder.handle(Inbound::Output(OPEN.as_bytes().to_vec()));
    assert!(
        matches!(said(&heard)[..], [Said::Shown(_)]),
        "what stood before the opening"
    );
    // No timer runs here: only the count can end the update.
    feeder.handle(Inbound::Output(vec![0; HOLD_BYTES - 1]));
    assert!(said(&heard).is_empty(), "one byte short: still held");
    feeder.handle(Inbound::Output(vec![0]));
    assert!(
        matches!(said(&heard)[..], [Said::Shown(_)]),
        "the limit ends it"
    );
}

#[test]
fn a_second_opening_counts_the_timeout_anew_and_the_timeout_ends_the_update() {
    let (mut feeder, _inbound, heard) = feeder();
    feeder.handle(Inbound::Output(OPEN.as_bytes().to_vec()));
    assert!(
        matches!(said(&heard)[..], [Said::Shown(_)]),
        "what stood before the opening"
    );
    let first = feeder.timers.next().expect("the update's timeout");
    feeder.handle(Inbound::Output(format!("A{OPEN}").into_bytes()));
    assert!(said(&heard).is_empty(), "still held");
    let last = feeder.timers.next().expect("the update's timeout");
    assert!(last > first, "counted from the last opening");
    let over = feeder.timers.due(last).expect("its timeout, once it ends");
    assert!(matches!(over, terminal::Event::HoldOver(_)));
    feeder.handle(Inbound::Event(over));
    let shown = said(&heard);
    let [Said::Shown(frame)] = &shown[..] else {
        panic!("one Frame, not {shown:?}");
    };
    assert_eq!(text(frame), "A", "the update shown");
    let screen = feeder.screen.as_ref().expect("the screen");
    assert!(!screen.modes().synchronized_output, "and ended");
}

#[test]
fn a_feeders_end_closes_its_output_in_flight() {
    let (feeder, _inbound, _heard) = feeder();
    let credit = Arc::clone(&feeder.credit);
    drop(feeder);
    assert!(
        !credit.take(1),
        "no output waits on a feeder gone, or is let in"
    );
}

#[test]
fn a_view_routed_away_is_shown_nothing_more_and_not_let_go() {
    let (mut feeder, _inbound, heard) = feeder();
    // The layout moves the view to another terminal before A's views hear
    // of it.
    lay(&feeder.shown, &listed(SessionId(2)));
    feeder.handle(Inbound::Output(b"late".to_vec()));
    feeder.handle(Inbound::Event(terminal::Event::Release));
    assert!(said(&heard).is_empty(), "the view is the other's");
}

#[test]
fn two_views_keep_both_their_windows_from_packing_at_two_widths_or_one() {
    // A second view 8 columns wide, then one as wide as the first.
    for cols in [8, GRID.cols] {
        a_second_view_keeps_the_first_s_window_from_packing(cols);
    }
}

/// The first view pinned on the history's first block, a second `cols`
/// wide drawn after it at the bottom: the first's block is not packed
/// until the first leaves it.
fn a_second_view_keeps_the_first_s_window_from_packing(cols: u16) {
    const SECOND: ViewId = ViewId(2);
    let second = Grid { cols, rows: 5 };
    let (mut feeder, inbound, _) = feeder();
    feeder.handle(Inbound::Output(lines(0..100)));
    // The first view, at A's 20 columns, scrolled up to line 0.
    scrolled_up(&mut feeder);
    // The second view, drawn after it, at the bottom.
    let both = [listed(A)[0], view(A, second).as_view(SECOND.0)];
    lay(&feeder.shown, &both);
    feeder.handle(Inbound::View(views::Event::Laid(
        both.iter().map(Hole::listed).collect(),
    )));
    // Blocks 0 and 1 close: the first view shows block 0, so the packer
    // gets block 1 alone.
    feeder.handle(Inbound::Output(lines(100..600)));
    reply(&mut feeder, &inbound);
    let screen = feeder.screen.as_mut().expect("the screen");
    assert!(screen.take_pack_job().is_none(), "block 0 is shown");
    // The person's input brings the first view down: block 0 is free.
    feeder.handle(Inbound::Input(Input::Paste {
        text: "x".into(),
        submit: false,
        by: Writer::Person,
    }));
    let screen = feeder.screen.as_mut().expect("the screen");
    assert!(
        screen.take_pack_job().is_some(),
        "block 0, held back while shown"
    );
}

/// [`VIEW`] scrolled up to the history's first line.
fn scrolled_up(feeder: &mut Feeder) {
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: 10_000.0,
        at: Duration::ZERO,
    }));
}

#[test]
fn a_view_let_go_keeps_no_block_from_packing_while_its_screen_is_silent() {
    let (mut feeder, inbound, _) = feeder();
    feeder.handle(Inbound::Output(lines(0..100)));
    scrolled_up(&mut feeder);
    // Blocks 0 and 1 close while the view shows block 0: the packer gets
    // block 1 alone.
    feeder.handle(Inbound::Output(lines(100..600)));
    reply(&mut feeder, &inbound);
    let screen = feeder.screen.as_mut().expect("the screen");
    assert!(screen.take_pack_job().is_none(), "block 0 is shown");
    // The page lets the view go, and its program prints nothing more.
    let mut layout = holes(&[]);
    layout.gone = vec![VIEW];
    feeder.shown.lay(layout, &[], |_, _| ());
    feeder.handle(Inbound::View(views::Event::Gone(vec![VIEW])));
    let screen = feeder.screen.as_mut().expect("the screen");
    assert!(
        screen.take_pack_job().is_some(),
        "block 0, kept for the view no more"
    );
}

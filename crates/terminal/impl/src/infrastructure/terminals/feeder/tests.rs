//! A feeder handed its messages one by one on the test's thread, with a real
//! emulator and the real packer: what it owes the history, the bytes it
//! tells the machine it read, and the timers it arms for the machine, its
//! own timer stepped by hand.

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::ops::ControlFlow;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::record::prepare_spill;
use keepdeck_vt::{
    pack, LineNo, Mods, ProtectedTail, ReadKind, Reserve, RowId, ScanStop, SpillJob, Toward,
    WindowAction, WindowBoundary, WindowFacts, WindowOutcome,
};

use super::{window_rows, Copying, Feeder, Flow, Inbound, LinkAnswer, PackedReply, Step};
use crate::domain::clipboard::{Copied, Turns};
use crate::domain::display::{Drawn, FrameSource, ScrollerStyle};
use crate::domain::frame::{TextPoint, Thumb};
use crate::domain::gesture::CssPoint;
use crate::domain::jumps::{self, Refusal};
use crate::domain::keys::{Input, Writer};
use crate::domain::layout::{Listed, Measure, ViewId};
use crate::domain::packing::{
    Kind, Priority as WaitPriority, Sender as PackingSender, MAX_RESERVATIONS, MAX_RESERVED_BYTES,
};
use crate::domain::pointer::{Action, Button, Hit, Pointer, TextHit};
use crate::domain::reads;
use crate::domain::search::{Search, SearchOptions};
use crate::domain::selection::{Unit, LINE_END};
use crate::domain::spilling::{self, AttemptId, Phase, Stop};
use crate::domain::terminal::{self, Grid, PtyWriter, HOLD_BYTES, WAITS};
use crate::domain::theme::Rgba;
use crate::domain::views::{self, BLINK};
use crate::domain::window::{overload, Facts, RESUME_BEYOND_WINDOW_BYTES};
use crate::infrastructure::lock;
use crate::infrastructure::packer::{
    Packer, Reserved, SpillReadData, SpillReadFailure, SpillWriteOutcome, SpillWriteResult,
};
use crate::infrastructure::spill_file::tests::TemporaryDir;
use crate::infrastructure::spill_file::{Quota, WriteError};
use crate::infrastructure::terminals::ordered_clipboard::OrderedClipboard;
use crate::infrastructure::terminals::shown::Shown;
use crate::infrastructure::terminals::tests::{
    holes, lines, terminals_of, text, theme, view, Heard, Hole, Line, Pasteboard, Recorder, Said,
    A, CELL, CLOSE, GRID, OPEN, SCALE, WAIT,
};
use crate::infrastructure::terminals::{Common, Credit, Out, Outs, OUTPUT_IN_FLIGHT};

#[cfg(feature = "bench-window")]
mod between;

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
    feeder_over(Arc::new(Packer::start().expect("the packer's thread")))
}

/// The same, its history packed and written through `packer`.
fn feeder_over(packer: Arc<Packer>) -> (Feeder, Receiver<Inbound>, Receiver<Heard>) {
    feeder_with(packer, Arc::new(|_, _| ()))
}

/// The same, what it hands out handed to `out`.
fn feeder_with(packer: Arc<Packer>, out: Outs) -> (Feeder, Receiver<Inbound>, Receiver<Heard>) {
    feeder_of(A, packer, out)
}

/// The same, `session`'s.
fn feeder_of(
    session: SessionId,
    packer: Arc<Packer>,
    out: Outs,
) -> (Feeder, Receiver<Inbound>, Receiver<Heard>) {
    let (inbox, inbound) = mpsc::channel();
    let (tell, heard) = mpsc::channel();
    let shown = Arc::new(Shown::default());
    shown.attach(Arc::new(Recorder::on(Line::to(tell))));
    lay(&shown, &listed(session));
    let mut feeder = Feeder::new(
        session,
        GRID,
        Box::new(NoPty),
        inbox,
        Arc::new(Credit::default()),
        Common {
            theme: theme(),
            waits: WAITS,
            blink: BLINK,
            packer,
            out,
            clipboard: Arc::new(OrderedClipboard::over(Arc::new(Pasteboard::default()))),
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
        listed(session)[0].listed()
    ])));
    assert!(
        matches!(said(&heard)[..], [Said::Shown(_)]),
        "the view's first Frame"
    );
    // The first message saw the window's signal for the first time: its
    // policy was asked to look, through one continuation posted to the
    // inbox. It is handled here, as the run loop would, before any test
    // begins: the inbox holds nothing then.
    let first = inbound.try_recv().expect("the window's first continuation");
    assert!(matches!(first, Inbound::WindowContinue), "the window's first look");
    assert!(feeder.receive(first) == Flow::On);
    assert!(!receive_all(&mut feeder, &inbound), "no reply waits yet");
    (feeder, inbound, heard)
}

/// A piece of the program's output. None of these tests has it write to the
/// clipboard, so each may have the same turn.
fn printed(bytes: Vec<u8>) -> Inbound {
    Inbound::Output(Turns::default().issue(), bytes)
}

/// Every message waiting in A's inbox handed to it in order, as its run
/// loop hands them — the continuations it posts itself among them — until
/// none waits: whether a nudge for replies came.
fn receive_all(feeder: &mut Feeder, inbound: &Receiver<Inbound>) -> bool {
    let mut nudged = false;
    for _ in 0..1_000 {
        let Ok(message) = inbound.try_recv() else {
            return nudged;
        };
        nudged |= matches!(message, Inbound::Ahead);
        assert!(feeder.receive(message) == Flow::On);
    }
    panic!("the inbox never emptied");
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

/// Waits until `packer`'s worker did every job it was given before now: one
/// given after them is done.
fn worker_done(packer: &Packer) {
    let (done, finished) = mpsc::channel();
    assert!(packer.retry_cleanup(move || {
        let _ = done.send(());
    }));
    finished
        .recv_timeout(WAIT)
        .expect("the worker's earlier jobs are done");
}

/// Every reply the packer owes A by now, handed to it as its run loop hands
/// them: they wait ahead of the inbox, and one nudge for them waits in it,
/// after whatever the feeder posted itself before.
fn replies(feeder: &mut Feeder, inbound: &Receiver<Inbound>) {
    worker_done(&feeder.packer);
    assert!(receive_all(feeder, inbound), "the replies' nudge");
}

/// Every slot of `packer`'s budget still free, taken by another terminal; it
/// asks for none after.
fn slots_taken(packer: &Packer) -> Vec<Reserved> {
    let held = std::iter::from_fn(|| {
        packer.reserve(PACKER_OF_ALL, Kind::Packing, 1, WaitPriority::Background)
    })
    .collect();
    packer.withdraw(PACKER_OF_ALL, Kind::Packing);
    held
}

/// A write of A's oldest packed block, taken here with its slot: no worker
/// has it, and A's own machine asked for none.
fn write_taken(feeder: &mut Feeder) -> (SpillJob, Reserved) {
    let reserve = Reserve {
        session: A.0,
        generation: feeder.sender.generation,
        id: 1,
    };
    let screen = feeder.screen.as_mut().expect("the screen");
    let job = screen
        .take_spill_job(reserve, 0)
        .expect("a packed block to write");
    let reservation = feeder
        .packer
        .reserve(feeder.sender, Kind::Write, 1, WaitPriority::Background)
        .expect("a slot for the write");
    (job, reservation)
}

/// How many slots of `packer`'s budget another terminal finds free.
fn free_slots(packer: &Packer) -> usize {
    slots_taken(packer).len()
}

#[test]
fn replies_are_handled_before_the_output_that_waited_ahead_of_them() {
    let packer = Arc::new(Packer::start().expect("the packer's thread"));
    let (mut feeder, inbound, _) = feeder_over(Arc::clone(&packer));
    // Two more pieces of output wait in the inbox before any reply can,
    // then two closed blocks go to the packer, each with a slot of the
    // budget.
    for piece in [600..601, 601..602] {
        feeder
            .inbox
            .send(printed(lines(piece)))
            .expect("the inbox is open");
    }
    feeder.handle(printed(lines(0..600)));
    worker_done(&packer);
    // The first piece is read: both replies are handled before it, their
    // slots given back.
    let first = inbound.recv_timeout(WAIT).expect("the first piece");
    assert!(matches!(first, Inbound::Output(..)));
    assert!(feeder.receive(first) == Flow::On);
    assert_eq!(free_slots(&packer), MAX_RESERVATIONS, "no reply waits");
    // The output keeps its order. The nudge comes after it, with nothing
    // left for it, and so does a continuation the replies may have the
    // feeder post.
    let second = inbound.recv_timeout(WAIT).expect("the second piece");
    assert!(matches!(second, Inbound::Output(..)), "the output's order");
    assert!(feeder.receive(second) == Flow::On);
    assert!(receive_all(&mut feeder, &inbound), "the nudge, after the output");
    let screen = feeder.screen.as_mut().expect("the screen");
    assert!(screen.take_pack_job().is_none(), "every closed block packed");
    let mut texts = Vec::new();
    screen.scan(LineNo(0), Toward::Newer, |_, text| {
        texts.push(text.text().to_string());
        ControlFlow::Continue(())
    });
    let fed: Vec<String> = (0..602).map(|n| format!("line {n}")).collect();
    assert_eq!(texts[..fed.len()], fed[..], "every line in its order");
}

#[test]
fn a_feeders_end_gives_back_the_slots_of_its_replies_waiting_and_late() {
    // The replies wait ahead as the feeder ends. What they wait in outlives
    // it here: only its closing gives their slots back.
    let packer = Arc::new(Packer::start().expect("the packer's thread"));
    let (mut feeder, _inbound, _) = feeder_over(Arc::clone(&packer));
    let ahead = Arc::clone(&feeder.ahead);
    feeder.handle(printed(lines(0..600)));
    worker_done(&packer);
    drop(feeder);
    assert_eq!(free_slots(&packer), MAX_RESERVATIONS, "the replies dropped");
    assert!(!ahead.send(Inbound::Wake(Kind::Packing)), "a late reply refused");
    drop(ahead);
    // The replies come after it ended, and are dropped as they come.
    let packer = Arc::new(Packer::start().expect("the packer's thread"));
    let (mut feeder, _inbound, _) = feeder_over(Arc::clone(&packer));
    let ahead = Arc::clone(&feeder.ahead);
    feeder.handle(printed(lines(0..600)));
    drop(feeder);
    worker_done(&packer);
    assert_eq!(free_slots(&packer), MAX_RESERVATIONS, "the late replies dropped");
    assert!(!ahead.send(Inbound::Wake(Kind::Packing)), "a late reply refused");
    drop(ahead);
}

#[test]
fn a_failed_write_keeps_its_place_behind_room_freed_and_a_written_one_goes_ahead() {
    let (mut feeder, inbound, _) = feeder();
    feeder.handle(printed(lines(0..600)));
    replies(&mut feeder, &inbound);
    let (job, reservation) = write_taken(&mut feeder);
    // Another terminal's files left the disk before this write failed.
    assert!(feeder.ahead.send(Inbound::RoomFreed));
    assert!(feeder.ahead.send(Inbound::SpillWritten(SpillWriteResult {
        sender: feeder.sender,
        job,
        outcome: SpillWriteOutcome::Failed(WriteError::NoSpace { missing: 1 }),
        reservation,
    })));
    assert!(matches!(inbound.try_recv(), Ok(Inbound::RoomFreed)));
    let Ok(Inbound::SpillWritten(failed)) = inbound.try_recv() else {
        panic!("the failed write's result, behind RoomFreed");
    };
    assert!(inbound.try_recv().is_err(), "nothing went ahead");
    // The same record written: its result goes ahead.
    let SpillWriteResult {
        sender,
        job,
        reservation,
        ..
    } = failed;
    let receipt = prepare_spill(&job).expect("the record prepares").confirm();
    assert!(feeder.ahead.send(Inbound::SpillWritten(SpillWriteResult {
        sender,
        job,
        outcome: SpillWriteOutcome::Written(receipt),
        reservation,
    })));
    assert!(matches!(inbound.try_recv(), Ok(Inbound::Ahead)), "it goes ahead");
}

#[test]
fn every_closed_block_goes_to_the_packer_and_every_reply_to_the_history() {
    let (mut feeder, inbound, _) = feeder();
    // 596 lines leave the screen: two closed blocks of 256, both sent.
    feeder.handle(printed(lines(0..600)));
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
    replies(&mut feeder, &inbound);
    // Back at the bottom with the next piece: the history offers again the
    // block whose reply came while it was shown — only a reply it took.
    feeder.handle(printed(lines(600..601)));
    replies(&mut feeder, &inbound);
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
    feeder.handle(printed(OPEN.as_bytes().to_vec()));
    assert!(
        matches!(said(&heard)[..], [Said::Shown(_)]),
        "what stood before the opening"
    );
    // No timer runs here: only the count can end the update.
    feeder.handle(printed(vec![0; HOLD_BYTES - 1]));
    assert!(said(&heard).is_empty(), "one byte short: still held");
    feeder.handle(printed(vec![0]));
    assert!(
        matches!(said(&heard)[..], [Said::Shown(_)]),
        "the limit ends it"
    );
}

#[test]
fn a_second_opening_counts_the_timeout_anew_and_the_timeout_ends_the_update() {
    let (mut feeder, _inbound, heard) = feeder();
    feeder.handle(printed(OPEN.as_bytes().to_vec()));
    assert!(
        matches!(said(&heard)[..], [Said::Shown(_)]),
        "what stood before the opening"
    );
    let first = feeder.timers.next().expect("the update's timeout");
    feeder.handle(printed(format!("A{OPEN}").into_bytes()));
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
    feeder.handle(printed(b"late".to_vec()));
    feeder.handle(Inbound::Event(terminal::Event::Release));
    assert!(said(&heard).is_empty(), "the view is the other's");
}

#[test]
fn a_view_moved_to_another_terminal_tells_no_frame_of_the_one_before() {
    let (mut feeder, _inbound, _heard) = feeder();
    let other = SessionId(2);
    feeder.handle(printed(b"same".to_vec()));
    let shown = Arc::clone(&feeder.shown);
    let drawn = shown.drawn(A, VIEW).expect("A's frame");
    assert_eq!(drawn.source.session, A);

    lay(&shown, &listed(other));
    assert!(shown.drawn(A, VIEW).is_none(), "the view is the other's");
    assert!(shown.drawn(other, VIEW).is_none(), "the frame is still A's");

    // The other shows the same; A's last words come after it.
    let source = FrameSource {
        session: other,
        ..drawn.source
    };
    assert!(shown.show(VIEW, Arc::clone(&drawn.frame), source));
    feeder.handle(printed(b"late".to_vec()));
    feeder.handle(Inbound::Event(terminal::Event::Release));
    let told = shown.drawn(other, VIEW).expect("the other's frame");
    assert!(Arc::ptr_eq(&told.frame, &drawn.frame));
    assert_eq!(told.source, source);
    assert!(shown.drawn(A, VIEW).is_none());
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
    feeder.handle(printed(lines(0..100)));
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
    feeder.handle(printed(lines(100..600)));
    replies(&mut feeder, &inbound);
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

/// A's screen twice as wide as [`VIEW`], as one is whose size was frozen as
/// the view narrowed: the heights of its history are not known at the view's
/// width, and a count there takes every line.
fn widened(feeder: &mut Feeder) {
    let screen = feeder.screen.as_mut().expect("the screen");
    screen.resize(2 * usize::from(GRID.cols), GRID.rows.into());
}

/// [`VIEW`] at the bottom of a history longer than one portion of a count,
/// its thumb dragged halfway: the first portion is counted, and the next
/// waits in the inbox.
fn counting(feeder: &mut Feeder) -> views::jump::Wanted {
    widened(feeder);
    feeder.handle(printed(lines(0..6_000)));
    // Grabbed 15 points below its top.
    feeder.handle(grabbed(20.0, 0.2, views::Position::Follow));
    feeder.handle(on_bar(Action::Move, 17.5, None));
    assert!(feeder.counted.is_some(), "more is left to count");
    feeder.views.wanted(VIEW).expect("a height to wait for")
}

/// The left button `y` points down [`VIEW`]'s scrollbar.
fn bar_pointer(action: Action, y: f64) -> Pointer {
    Pointer {
        at: CssPoint { x: 85.0, y },
        button: Button::Left,
        action,
        clicks: 1,
        mods: Mods::default(),
    }
}

/// [`bar_pointer`] as the page sends it: a press sees what is on screen.
fn on_shown_bar(action: Action, y: f64) -> Inbound {
    Inbound::Input(Input::Pointer {
        view: VIEW,
        pointer: bar_pointer(action, y),
    })
}

/// [`bar_pointer`] told to the views alone, a press with what it saw there.
fn on_bar(action: Action, y: f64, seen: Option<views::Seen>) -> Inbound {
    Inbound::View(views::Event::Pointer {
        view: VIEW,
        pointer: bar_pointer(action, y),
        hit: Box::new(Hit {
            text: None,
            link: None,
        }),
        tracking: false,
        thumb: seen.is_some(),
        seen,
    })
}

/// A press `y` points down on a thumb seen from `top` of the grid, 20 of its
/// 25 points tall, the view seen at `position`.
fn grabbed(y: f64, top: f32, position: views::Position) -> Inbound {
    let thumb = Thumb {
        top,
        height: 0.8,
        shown: true,
        color: Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        },
    };
    on_bar(Action::Down, y, Some(views::Seen { thumb, position }))
}

#[test]
fn a_drag_goes_from_the_row_shown_through_output_and_once_that_row_left() {
    let (mut feeder, inbound, heard) = feeder();
    widened(&mut feeder);
    feeder.handle(printed(lines(0..6_000)));
    // Line 5996 is at the top at the bottom.
    let shown = |line: u64| -> String {
        let rows: Vec<String> = (line..line + 5).map(|n| format!("line {n}")).collect();
        rows.join("\n")
    };
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: (5_996.0 - 1_000.0) * 5.0,
        at: Duration::ZERO,
    }));
    receive_all(&mut feeder, &inbound);
    assert_eq!(frames(&said(&heard)).last(), Some(&shown(1_000)));

    // Seen halfway down the 5 points of its way, as an estimate may put it.
    let position = views::Position::Pinned {
        top: RowId {
            line: LineNo(1_000),
            sub: 0,
        },
        cell: Some(0),
        into: 0.0,
        wipes: 0,
        revealed: false,
    };
    feeder.handle(grabbed(10.0, 0.1, position));
    let moved = |feeder: &mut Feeder, y: f64, during: Option<Inbound>| {
        let _ = said(&heard);
        feeder.handle(on_bar(Action::Move, y, None));
        if let Some(during) = during {
            assert!(feeder.counted.is_some(), "more is left to count");
            feeder.handle(during);
        }
        receive_all(feeder, &inbound);
        assert!(feeder.counted.is_none(), "all is counted, or nothing");
        frames(&said(&heard)).pop()
    };
    // A hundredth of the way: a fiftieth of the rows below the one shown, whatever is
    // printed before the count ends.
    let output = Some(printed(b"more\r\n".to_vec()));
    assert_eq!(moved(&mut feeder, 10.05, output), Some(shown(1_100)));
    assert_eq!(moved(&mut feeder, 10.0, None), Some(shown(1_000)));

    // The row leaves with all before line 1997: the oldest is in its place.
    feeder.handle(Inbound::HistoryLimit(4_000));
    receive_all(&mut feeder, &inbound);
    assert_eq!(moved(&mut feeder, 10.1, None), Some(shown(2_157)));
    assert_eq!(moved(&mut feeder, 10.0, None), Some(shown(1_997)));
}

/// The Frames of `said`, each as its text.
fn frames(said: &[Said]) -> Vec<String> {
    said.iter()
        .filter_map(|said| match said {
            Said::Shown(frame) => Some(text(frame)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_refused_jump_shows_what_was_printed_while_it_waited_with_no_other_event() {
    let (mut feeder, inbound, heard) = feeder();
    let wanted = counting(&mut feeder);
    let _ = said(&heard);
    feeder.handle(printed(b"last".to_vec()));
    assert!(frames(&said(&heard)).is_empty(), "the frame from before stays");
    assert_eq!(feeder.views.wanted(VIEW), Some(wanted), "it waits on");

    let answer = views::jump::Answer::Refused(Refusal::Untold);
    feeder.handle(Inbound::View(views::Event::Jumped { wanted, answer }));
    let shown = frames(&said(&heard));
    assert_eq!(shown, ["line 5996\nline 5997\nline 5998\nline 5999\nlast"]);
    assert!(feeder.counted.is_none(), "its count is dropped");
    // The portion that waited counts for no one now.
    receive_all(&mut feeder, &inbound);
    assert!(feeder.counted.is_none(), "and not begun again");
    assert!(frames(&said(&heard)).is_empty(), "shown once");
}

/// An update that wipes the history and the screen, and prints 6 000 lines
/// from line `from` on.
fn reprinted(from: usize) -> Inbound {
    let mut bytes = reprinting(from);
    bytes.extend(CLOSE.as_bytes());
    printed(bytes)
}

/// The same update, not closed.
fn reprinting(from: usize) -> Vec<u8> {
    let mut bytes = format!("{OPEN}\x1b[2J\x1b[H\x1b[3J").into_bytes();
    bytes.extend(lines(from..from + 6_000));
    bytes
}

/// [`VIEW`]'s thumb dragged halfway, and the history wiped and printed again
/// three times, each before its height was counted to the end: the view shows
/// nothing new and waits on.
fn wiped_under_a_jump(feeder: &mut Feeder, heard: &Receiver<Heard>) {
    counting(feeder);
    let _ = said(heard);
    for time in 1..=3 {
        feeder.handle(reprinted(time * 6_000));
        let wipes = feeder.screen.as_ref().expect("the screen").wipes();
        assert_eq!(wipes, u64::try_from(time).expect("a few"));
        assert!(feeder.views.wanted(VIEW).is_some(), "it waits on");
        assert!(feeder.counted.is_some(), "counted anew, more left");
        assert!(
            frames(&said(heard)).is_empty(),
            "the frame from before stays"
        );
    }
}

#[test]
fn a_jump_is_shown_once_counted_after_three_wipes_of_the_history() {
    let (mut feeder, inbound, heard) = feeder();
    wiped_under_a_jump(&mut feeder, &heard);
    receive_all(&mut feeder, &inbound);
    assert!(feeder.counted.is_none(), "all is counted");
    assert_eq!(feeder.views.wanted(VIEW), None, "shown");
    // Halfway down the 5 996 rows above the bottom's.
    let shown = "line 20998\nline 20999\nline 21000\nline 21001\nline 21002";
    assert_eq!(
        frames(&said(&heard)).last().map(String::as_str),
        Some(shown)
    );
}

#[test]
fn a_fourth_wipe_ends_a_jump_not_shown_yet_and_shows_the_view_where_it_stood() {
    let (mut feeder, inbound, heard) = feeder();
    wiped_under_a_jump(&mut feeder, &heard);
    feeder.handle(reprinted(24_000));
    let shown = frames(&said(&heard));
    assert_eq!(shown.len(), 1, "{shown:?}");
    let bottom = "line 29996\nline 29997\nline 29998\nline 29999";
    assert!(shown[0].starts_with(bottom), "{shown:?}");
    assert_eq!(feeder.views.wanted(VIEW), None);
    assert!(feeder.counted.is_none(), "its count is dropped");
    // The portions that waited count for no one now.
    receive_all(&mut feeder, &inbound);
    assert!(feeder.counted.is_none(), "and not begun again");
    assert!(frames(&said(&heard)).is_empty(), "it stays there");
}

#[test]
fn updates_that_wipe_nothing_end_no_jump_however_many_come() {
    let (mut feeder, inbound, heard) = feeder();
    counting(&mut feeder);
    for _ in 0..6 {
        feeder.handle(printed(format!("{OPEN}more\r\n{CLOSE}").into_bytes()));
    }
    assert!(feeder.views.wanted(VIEW).is_some(), "it waits on");
    let _ = said(&heard);
    receive_all(&mut feeder, &inbound);
    assert!(feeder.counted.is_none(), "all is counted");
    // Halfway down the 5 996 rows above the bottom's as the count began: the
    // updates neither begin it anew nor add their rows to it.
    let shown = "line 2998\nline 2999\nline 3000\nline 3001\nline 3002";
    assert_eq!(
        frames(&said(&heard)).last().map(String::as_str),
        Some(shown)
    );
}

#[test]
fn a_screen_fallen_while_a_jump_is_counted_leaves_no_count_and_no_wait() {
    let (mut feeder, _inbound, _) = feeder();
    counting(&mut feeder);
    assert!(feeder.guarded(|_| panic!("the screen falls, as this test asks")) == Flow::On);
    assert!(feeder.screen.is_none(), "fallen");
    assert!(feeder.counted.is_none());
    assert_eq!(feeder.views.wanted(VIEW), None);
}

#[test]
fn a_view_let_go_keeps_no_block_from_packing_while_its_screen_is_silent() {
    let (mut feeder, inbound, _) = feeder();
    feeder.handle(printed(lines(0..100)));
    scrolled_up(&mut feeder);
    // Blocks 0 and 1 close while the view shows block 0: the packer gets
    // block 1 alone.
    feeder.handle(printed(lines(100..600)));
    replies(&mut feeder, &inbound);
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

/// The other terminal the write budget is shared with in
/// [`a_write_waiting_for_the_budget_keeps_its_place_while_its_tail_moves`].
const PACKER_OF_ALL: PackingSender = PackingSender {
    session: SessionId(2),
    generation: 0,
};

/// What A's feeder is handed, one message at a time, until its inbox is
/// empty; whether any came, and whether a write was admitted — its attempt
/// active — right after one of them.
fn pump(feeder: &mut Feeder, inbound: &Receiver<Inbound>) -> (bool, bool) {
    let (mut any, mut admitted) = (false, false);
    for _ in 0..1_000 {
        let Ok(message) = inbound.try_recv() else {
            return (any, admitted);
        };
        any = true;
        feeder.receive(message);
        admitted |= matches!(feeder.spilling.phase(), Phase::Active { .. });
    }
    panic!("the inbox never emptied");
}

/// The other terminal takes each slot it is woken for, and asks for one
/// more, which waits: whether it was woken.
fn take_each_slot(packer: &Packer, woken: &Receiver<Kind>, held: &mut Vec<Reserved>) -> bool {
    let mut any = false;
    while woken.try_recv().is_ok() {
        any = true;
        if let Some(reserved) =
            packer.reserve(PACKER_OF_ALL, Kind::Packing, 1, WaitPriority::Background)
        {
            held.push(reserved);
        }
        let more = packer.reserve(PACKER_OF_ALL, Kind::Packing, 1, WaitPriority::Background);
        assert!(more.is_none(), "every slot is taken: it waits");
    }
    any
}

/// The window policy looks again now, and what that hands A is handled.
fn look(feeder: &mut Feeder, inbound: &Receiver<Inbound>) -> bool {
    feeder.window_facts_changed();
    feeder.handle(Inbound::WindowContinue);
    matches!(feeder.spilling.phase(), Phase::Active { .. }) || pump(feeder, inbound).1
}

/// A's history beyond its window packed, none of it written, and every
/// slot of the budget the other terminal's: A's write of its oldest body
/// waits for one ([`write_waiting`]).
struct WriteWaiting {
    feeder: Feeder,
    inbound: Receiver<Inbound>,
    packer: Arc<Packer>,
    /// The other terminal's slots.
    held: Vec<Reserved>,
    /// The other terminal's wakes.
    woken: Receiver<Kind>,
    _heard: Receiver<Heard>,
    /// Outlives the packer, whose worker writes in it until its last owner,
    /// the feeder or `packer`, is gone. Taken apart, it is bound first, as
    /// bindings are dropped from the last to the first.
    _dir: TemporaryDir,
}

/// A's history of its first `count` lines, no closed block of it packed, and
/// every slot of the budget the other terminal's, one more request of its
/// waiting ahead of A's packing.
fn history_closed(count: usize) -> WriteWaiting {
    let dir = TemporaryDir::new();
    let packer = Arc::new(
        Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
    );
    let (mut feeder, inbound, heard) = feeder_over(Arc::clone(&packer));
    packer.register(feeder.sender, feeder.waker());
    let (wake, woken) = mpsc::channel();
    packer.register(PACKER_OF_ALL, move |kind| wake.send(kind).is_ok());
    // The other terminal packs without end: it holds every slot of the
    // budget, and one more request of its waits ahead of anything of A's.
    let mut held = Vec::new();
    while let Some(reserved) =
        packer.reserve(PACKER_OF_ALL, Kind::Packing, 1, WaitPriority::Background)
    {
        held.push(reserved);
    }
    feeder.handle(printed(lines(0..count)));
    WriteWaiting {
        feeder,
        inbound,
        packer,
        held,
        woken,
        _heard: heard,
        _dir: dir,
    }
}

/// Each closed block of A's packed here, as the budget has no room for A's
/// own packing, none of them written. What that waited for is packed: A's own
/// pack step finds no job and gives up its request, as it does when woken for
/// one, and the budget's queue holds no request of A's but a write's.
fn packed_here(feeder: &mut Feeder) {
    let screen = feeder.screen.as_mut().expect("the screen");
    while let Some(job) = screen.take_pack_job() {
        let _ = screen.install_packed(pack(&job));
    }
    feeder.pack();
    assert!(
        !feeder.packer.is_waiting(feeder.sender, Kind::Packing),
        "A waits for no packing"
    );
}

/// The lines of [`history_packed`]. With 5 rows on the screen the history
/// holds all of them but the last 4: 24 closed blocks, the last from line
/// 5_888 on, and 2 lines of the open one from 6_144 on. The window's 25 rows
/// begin inside the last closed block, which 23 lines more take out of the
/// window with no other block closed.
const PACKED: usize = 6_150;

/// A's history beyond its window packed, every slot of the budget the other
/// terminal's, one more request of its waiting, and no request of A's.
fn history_packed() -> WriteWaiting {
    let mut waiting = history_closed(PACKED);
    packed_here(&mut waiting.feeder);
    waiting
}

/// [`history_packed`], and A's write of its oldest body waiting for the
/// budget.
fn write_waiting() -> WriteWaiting {
    let mut waiting = history_packed();
    let WriteWaiting { feeder, inbound, .. } = &mut waiting;
    assert!(!look(feeder, inbound), "no slot for the write");
    assert!(
        matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }),
        "the oldest body's write waits for the budget, not {:?}",
        feeder.spilling.phase()
    );
    waiting
}

/// One slot let go: the other terminal's request ahead takes it and asks
/// for one more, which waits behind A's write, now the queue's head with
/// no room.
fn a_write_at_the_head(waiting: &mut WriteWaiting) {
    drop(waiting.held.remove(0));
    assert!(
        take_each_slot(&waiting.packer, &waiting.woken, &mut waiting.held),
        "the request ahead of A's is served first"
    );
    assert!(waiting.inbound.try_recv().is_err(), "A is not woken yet");
}

/// The protected tail of A's history at its window's rows, and the one
/// its write waiting for the budget was asked by.
fn tails(feeder: &Feeder) -> (ProtectedTail, ProtectedTail) {
    let tail = protected(feeder);
    let Phase::WaitingBudget { tail: asked } = feeder.spilling.phase() else {
        panic!("the write waits for the budget, not {:?}", feeder.spilling.phase());
    };
    (tail, asked)
}

#[test]
fn a_write_waiting_for_the_budget_keeps_its_place_while_its_tail_moves() {
    let mut waiting = write_waiting();
    // With 5 rows on the screen, the history holds all lines but the last
    // 4. Up to line 6_171 it holds 6_168, 24 of them in A's open block, and
    // the window's 25 rows begin inside the block of lines 5_888 to 6_143;
    // the lines come within the open block, which ends at 6_400, so A packs
    // nothing.
    waiting.feeder.handle(printed(lines(PACKED..6_172)));
    assert!(!look(&mut waiting.feeder, &waiting.inbound), "no slot yet");
    let crossing_5888 = ProtectedTail::Crossing {
        first: LineNo(5_888),
    };
    assert_eq!(tails(&waiting.feeder), (crossing_5888, crossing_5888));
    // The other terminal's request ahead is served: A's write is the head.
    a_write_at_the_head(&mut waiting);
    let WriteWaiting {
        feeder,
        inbound,
        held,
        woken,
        ..
    } = &mut waiting;
    // Four lines more, 6_172 held: the window begins in the next block,
    // and the write is asked again by that tail while it waits.
    feeder.handle(printed(lines(6_172..6_176)));
    assert!(!look(feeder, inbound), "still no slot");
    let crossing_6144 = ProtectedTail::Crossing {
        first: LineNo(6_144),
    };
    assert_eq!(
        tails(feeder),
        (crossing_6144, crossing_6144),
        "the same body's write asked by the tail it moved to"
    );
    // Asked again where it waits, it is still the head: the slot let go
    // next is A's, and the other's request waits behind. A write given up
    // and asked anew would wait behind the other's request instead.
    drop(held.remove(0));
    assert!(woken.try_recv().is_err(), "the other's request waits behind");
    assert!(pump(feeder, inbound).1, "A's write admitted first");
}

/// The turn after a write is done releases its body and asks for the next
/// write at once, on the facts gathered once: the budget's request is a new
/// one, behind the other terminal's that waits, and asked only once.
#[test]
fn the_turn_that_releases_a_written_body_asks_for_the_next_write_behind_others() {
    // A's history packed here, with no slot of A's own: no packing of A's
    // holds a slot, waits for one or has a reply to come. The other
    // terminal gives up its request and lets every slot go: the budget is
    // empty, and nothing waits on it.
    let WriteWaiting {
        _dir,
        mut feeder,
        inbound,
        packer,
        held,
        woken,
        _heard,
    } = history_packed();
    packer.withdraw(PACKER_OF_ALL, Kind::Packing);
    drop(held);
    assert!(!packer.is_waiting(PACKER_OF_ALL, Kind::Packing));
    assert!(woken.try_recv().is_err(), "the other terminal waits for nothing");
    // The oldest body's write is admitted in the look's own turn and goes
    // out; the worker writes it, and its answer waits ahead of the inbox,
    // not taken yet.
    feeder.window_facts_changed();
    feeder.handle(Inbound::WindowContinue);
    assert!(
        matches!(feeder.spilling.phase(), Phase::Active { .. }),
        "the oldest body's write admitted, not {:?}",
        feeder.spilling.phase()
    );
    worker_done(&packer);
    // The other terminal takes every slot left, and one more request of its
    // waits: the slot the write lets go is that request's.
    let mut held = Vec::new();
    while let Some(reserved) =
        packer.reserve(PACKER_OF_ALL, Kind::Packing, 1, WaitPriority::Background)
    {
        held.push(reserved);
    }
    // One message: the write's answer, whose handling takes the window's
    // turn, then the window's look, which asks nothing anew.
    assert!(feeder.receive(Inbound::WindowContinue) == Flow::On);
    let screen = feeder.screen.as_ref().expect("the screen");
    assert_eq!(
        screen.held_records().records.first().map(|record| record.first),
        Some(LineNo(0)),
        "the oldest block's record accepted"
    );
    assert_eq!(
        body_holding(&screen.window_facts(window_rows(screen)), LineNo(0)),
        None,
        "its body released in that turn"
    );
    assert!(
        matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }),
        "the next write asked for in the same turn, not {:?}",
        feeder.spilling.phase()
    );
    // The slot the write let go is the other terminal's: it was woken, takes
    // it, and asks for one more, behind A's request.
    assert!(
        take_each_slot(&packer, &woken, &mut held),
        "the other terminal's request served first"
    );
    assert!(packer.is_waiting(feeder.sender, Kind::Write));
    // The turns the window posted look again and ask nothing anew: the next
    // slot let go is A's, ahead of the other terminal's new request.
    let _ = pump(&mut feeder, &inbound);
    assert!(
        matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }),
        "still waiting, not {:?}",
        feeder.spilling.phase()
    );
    drop(held.remove(0));
    assert!(woken.try_recv().is_err(), "the other's new request waits behind");
    assert!(pump(&mut feeder, &inbound).1, "A's request, kept in its place, admitted");
}

/// What A's inbox holds now handled as messages, with none of the replies
/// waiting ahead of it taken: a write's answer stays there.
fn handled(feeder: &mut Feeder, inbound: &Receiver<Inbound>) {
    for _ in 0..1_000 {
        let Ok(message) = inbound.try_recv() else {
            return;
        };
        assert!(feeder.handle(message) == Flow::On);
    }
    panic!("the inbox never emptied");
}

/// `waiting`, its other terminal gone from the budget, and A's oldest body
/// written: the write's attempt, and its answer waiting ahead of the inbox.
fn oldest_written(mut waiting: WriteWaiting) -> (WriteWaiting, AttemptId) {
    // The other terminal lets every slot go and asks for none: the budget is
    // empty.
    waiting.packer.withdraw(PACKER_OF_ALL, Kind::Packing);
    waiting.held.clear();
    // The oldest body's write admitted, and what the window posted handled
    // as the run loop would, with the write's answer not taken.
    let WriteWaiting { feeder, inbound, .. } = &mut waiting;
    handled(feeder, inbound);
    feeder.window_facts_changed();
    assert!(feeder.handle(Inbound::WindowContinue) == Flow::On);
    handled(feeder, inbound);
    let Phase::Active { attempt, .. } = feeder.spilling.phase() else {
        panic!("the oldest body's write out, not {:?}", feeder.spilling.phase());
    };
    // The worker writes it.
    worker_done(&waiting.packer);
    (waiting, attempt)
}

/// The protected tail of A's history at its window's rows.
fn protected(feeder: &Feeder) -> ProtectedTail {
    let screen = feeder.screen.as_ref().expect("the screen");
    screen.protected_tail(window_rows(screen)).expect("the tail")
}

/// A record written lets the window take its turn in the handling of its
/// answer, ahead of the output that waits in the inbox: the next write is
/// out, taken by the tail the history had before that output, and it is
/// the one write of A's out.
#[test]
fn a_record_written_starts_the_next_write_ahead_of_the_output_that_waits() {
    // A's history packed with no slot of A's own, and its oldest body
    // written; the program's output comes next.
    let (waiting, oldest) = oldest_written(history_packed());
    let WriteWaiting {
        _dir,
        mut feeder,
        inbound,
        packer,
        _heard,
        ..
    } = waiting;
    let before = protected(&feeder);
    assert!(feeder.receive(printed(lines(PACKED..PACKED + 30))) == Flow::On);
    let after = protected(&feeder);
    assert_ne!(before, after, "the output moves the protected tail");
    let screen = feeder.screen.as_ref().expect("the screen");
    assert_eq!(
        screen.held_records().records.first().map(|record| record.first),
        Some(LineNo(0)),
        "the oldest block's record accepted"
    );
    assert_eq!(
        body_holding(&screen.window_facts(window_rows(screen)), LineNo(0)),
        None,
        "its body released"
    );
    let Phase::Active { attempt, tail } = feeder.spilling.phase() else {
        panic!(
            "the next write out before the output, not {:?}",
            feeder.spilling.phase()
        );
    };
    assert_ne!(attempt, oldest, "a new attempt");
    assert_eq!(tail, before, "taken by the tail from before the output");
    // With the write out, neither it nor the body released asks for a look.
    assert!(!looks_again(&inbound), "no look before the write's answer");
    // One asked for otherwise finds the write out: no other is asked for.
    feeder.window_facts_changed();
    assert!(feeder.handle(Inbound::WindowContinue) == Flow::On);
    handled(&mut feeder, &inbound);
    assert_eq!(
        feeder.spilling.phase(),
        Phase::Active { tail, attempt },
        "the one write of A's out"
    );
    assert!(!packer.is_waiting(feeder.sender, Kind::Write));
}

#[test]
fn a_write_woken_is_admitted_before_the_output_that_waited_ahead_of_its_wake() {
    let mut waiting = write_waiting();
    a_write_at_the_head(&mut waiting);
    let WriteWaiting {
        feeder,
        inbound,
        packer,
        held,
        woken,
        ..
    } = &mut waiting;
    // The output waiting opens a frame: a write decided after it is
    // deferred and gives its place up, so only a wake handled before it
    // admits the write.
    feeder
        .inbox
        .send(printed(format!("A{OPEN}").into_bytes()))
        .expect("the inbox is open");
    // A slot let go wakes A's write, the head: the wake waits ahead.
    drop(held.remove(0));
    assert!(woken.try_recv().is_err(), "the other's request waits behind");
    assert!(
        matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }),
        "not admitted before the wake is handled"
    );
    let output = inbound.try_recv().expect("the output first");
    assert!(matches!(output, Inbound::Output(..)));
    assert!(feeder.receive(output) == Flow::On);
    assert!(feeder.machine.holds(), "the output opened its frame");
    assert!(
        matches!(feeder.spilling.phase(), Phase::Active { .. }),
        "admitted on its wake, before the frame opened, not {:?}",
        feeder.spilling.phase()
    );
    assert!(
        packer.is_waiting(PACKER_OF_ALL, Kind::Packing),
        "the other's request still waits, behind"
    );
}

/// A write started alone, its body the only change, asks for no look at the
/// window's facts, and neither does its answer: the body goes and the next
/// write is asked for by what the look before left to write.
#[test]
fn a_write_started_alone_and_its_answer_ask_for_no_look() {
    let mut waiting = write_waiting();
    a_write_at_the_head(&mut waiting);
    let WriteWaiting {
        feeder,
        inbound,
        packer,
        held,
        ..
    } = &mut waiting;
    // A slot let go wakes A's write, which goes out in the wake's own turn.
    drop(held.remove(0));
    let wake = inbound.try_recv().expect("A's write woken");
    assert!(matches!(wake, Inbound::Ahead), "the wake waits ahead");
    assert!(feeder.receive(wake) == Flow::On);
    assert!(
        matches!(feeder.spilling.phase(), Phase::Active { .. }),
        "the write out, not {:?}",
        feeder.spilling.phase()
    );
    assert!(!looks_again(inbound), "no look asked for by the start");
    assert!(feeder.window_output_deadline().is_none(), "nor put off");
    // Its answer lets the body go; the write asked for after it waits for the
    // budget.
    worker_done(packer);
    assert!(feeder.receive(Inbound::Ahead) == Flow::On);
    let screen = feeder.screen.as_ref().expect("the screen");
    assert_eq!(
        body_holding(&screen.window_facts(window_rows(screen)), LineNo(0)),
        None,
        "the body released"
    );
    assert!(
        matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }),
        "the next write waits, not {:?}",
        feeder.spilling.phase()
    );
    assert!(!looks_again(inbound), "no look asked for by the answer");
    assert!(feeder.window_output_deadline().is_none(), "nor put off");
}

/// A write started once the overload is overdue, as it alone brings what waits
/// back within the allowance, asks for a look at once, as a cut may be left to
/// make: not at its answer, at output to come or at the interval's end.
#[test]
fn a_write_started_once_overdue_asks_for_a_look_at_once() {
    let mut waiting = history_closed(0);
    let WriteWaiting {
        feeder, inbound, ..
    } = &mut waiting;
    past_the_allowance_by_less_than_the_oldest(feeder);
    assert!(!look(feeder, inbound), "no slot for the write");
    a_write_at_the_head(&mut waiting);
    let WriteWaiting {
        feeder,
        inbound,
        held,
        woken,
        ..
    } = &mut waiting;
    // The overload is overdue, and the look that asks for is had: the write
    // waits on where it did, and no look is left to come.
    every_wait_passes(feeder);
    assert!(!look(feeder, inbound), "still no slot");
    assert!(inbound.try_recv().is_err(), "no look posted");
    assert!(feeder.window_output_deadline().is_none(), "nor put off");

    // A slot let go wakes A's write, which goes out in the wake's own turn.
    drop(held.remove(0));
    assert!(
        woken.try_recv().is_err(),
        "the other's request waits behind"
    );
    woken_alone(feeder, inbound);
    assert!(
        matches!(feeder.spilling.phase(), Phase::Active { .. }),
        "the write out, its answer not taken, not {:?}",
        feeder.spilling.phase()
    );
    // An overload that had ended would have begun anew, with a wait to pass.
    assert!(feeder.window.timers.next().is_none(), "overdue all along");
    let screen = feeder.screen.as_ref().expect("the screen");
    assert_eq!(screen.view().first(), LineNo(0), "nothing cut");
    assert!(
        body_holding(&screen.window_facts(window_rows(screen)), LineNo(0)).is_some(),
        "nothing released"
    );
    assert!(
        feeder.window_output_deadline().is_none(),
        "no interval to wait"
    );
    assert!(looks_again(inbound), "the look the start asks for");
}

/// An overload begun behind the policy's back, on a history within its
/// allowance: the next look at the facts ends it, so its timer tells whether
/// there was one.
fn unlooked(feeder: &mut Feeder) {
    feeder.step_overload(overload::Event::Over);
    assert!(feeder.window.timers.next().is_some(), "the overload's wait");
}

/// A's write, the budget's head, takes the slot let go: the wake waits ahead,
/// and A handles it and nothing else.
fn woken_alone(feeder: &mut Feeder, inbound: &Receiver<Inbound>) {
    let wake = inbound.try_recv().expect("A's write woken");
    assert!(matches!(wake, Inbound::Ahead), "the wake waits ahead");
    assert!(feeder.receive(wake) == Flow::On);
}

#[test]
fn a_write_woken_with_nothing_changed_is_admitted_with_no_look_at_the_facts() {
    let mut waiting = write_waiting();
    a_write_at_the_head(&mut waiting);
    let WriteWaiting {
        feeder,
        inbound,
        held,
        ..
    } = &mut waiting;
    unlooked(feeder);
    drop(held.remove(0));
    woken_alone(feeder, inbound);
    assert!(
        matches!(feeder.spilling.phase(), Phase::Active { .. }),
        "admitted, not {:?}",
        feeder.spilling.phase()
    );
    assert!(feeder.window.timers.next().is_some(), "the facts not looked at");
}

/// The window asked to look, and its turn taken ahead of the continuation
/// posted for that, as a write's answer or its wake takes it: the
/// continuation, taken out of the inbox and still to be handled, is left
/// nothing to look at.
fn looked_ahead(feeder: &mut Feeder, inbound: &Receiver<Inbound>) {
    feeder.window_facts_changed();
    feeder.window_after_event();
    assert!(looks_again(inbound), "the continuation posted");
    assert!(feeder.window_turn() == Flow::On);
}

/// The output's interval passed with nothing coming: what A's run loop does
/// then. Nothing when no interval runs.
fn interval_passes(feeder: &mut Feeder) {
    if let Some(at) = feeder.window_output_deadline() {
        thread::sleep(at.saturating_duration_since(Instant::now()));
        feeder.window_after_event();
    }
}

/// Output or a packing that comes once the window looked, ahead of the
/// continuation posted for that look, gives it something to write. The
/// continuation finds nothing to look at, and nothing else ever comes: the
/// interval alone has the window look again.
#[test]
fn a_change_ahead_of_a_continuation_left_nothing_to_do_is_looked_at_in_the_end() {
    for packing in [false, true] {
        // The oldest block, of lines 0 to 255, lies inside the window's 25
        // rows and packed, with 10 lines held after it; or outside them, its
        // packing not come yet, the next block inside with 14 after that.
        let mut waiting = history_closed(if packing { 530 } else { 270 });
        let WriteWaiting {
            feeder,
            inbound,
            packer,
            held,
            ..
        } = &mut waiting;
        let mut late = None;
        if packing {
            let screen = feeder.screen.as_mut().expect("the screen");
            let mut jobs: Vec<_> = std::iter::from_fn(|| screen.take_pack_job()).collect();
            // Handed out newest first.
            late = jobs.pop();
            for job in &jobs {
                let _ = screen.install_packed(pack(job));
            }
        }
        packed_here(feeder);
        looked_ahead(feeder, inbound);
        assert_eq!(feeder.spilling.phase(), Phase::Idle, "nothing to write, packing {packing}");
        assert!(!packer.is_waiting(feeder.sender, Kind::Write));
        let change = match late {
            Some(job) => Inbound::Packed(PackedReply {
                packed: pack(&job),
                reservation: held.remove(0),
            }),
            None => printed(lines(270..570)),
        };
        assert!(feeder.handle(change) == Flow::On);
        assert!(feeder.handle(Inbound::WindowContinue) == Flow::On);
        assert_eq!(
            feeder.spilling.phase(),
            Phase::Idle,
            "the continuation looked at nothing, packing {packing}"
        );
        interval_passes(feeder);
        assert!(looks_again(inbound), "a look asked for, packing {packing}");
        assert!(feeder.handle(Inbound::WindowContinue) == Flow::On);
        assert!(
            packer.is_waiting(feeder.sender, Kind::Write),
            "the block's write asked for, packing {packing}, not {:?}",
            feeder.spilling.phase()
        );
    }
}

/// A continuation that does look, after a change that began the interval,
/// looks for that change too: the interval asks for no second look.
#[test]
fn a_continuation_that_looks_leaves_no_look_to_the_interval() {
    // The one closed block lies inside the window: nothing to write.
    let mut waiting = history_closed(270);
    let WriteWaiting { feeder, inbound, .. } = &mut waiting;
    packed_here(feeder);
    looked_ahead(feeder, inbound);
    assert!(feeder.handle(printed(lines(270..271))) == Flow::On);
    assert!(feeder.window_output_deadline().is_some(), "the interval begun");
    // The history's limit told anew asks for a look at once.
    assert!(feeder.handle(Inbound::HistoryLimit(10_000)) == Flow::On);
    unlooked(feeder);
    assert!(feeder.handle(Inbound::WindowContinue) == Flow::On);
    assert!(feeder.window.timers.next().is_none(), "the facts looked at");
    assert!(feeder.window_output_deadline().is_none(), "no interval runs on");
    assert!(!looks_again(inbound), "no second look");
}

/// A change that waits for the output's interval asks for no look yet, but
/// the write woken meanwhile is decided on anew: with a continuation still to
/// come, left nothing to look at, as with none.
#[test]
fn a_write_woken_after_output_or_a_packing_is_decided_on_anew() {
    for (packing, queued) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut waiting = write_waiting();
        a_write_at_the_head(&mut waiting);
        let WriteWaiting {
            feeder,
            inbound,
            held,
            ..
        } = &mut waiting;
        // One more block closes, still inside the window, and is taken to be
        // packed.
        feeder.handle(printed(lines(PACKED..6_420)));
        let screen = feeder.screen.as_mut().expect("the screen");
        let job = screen.take_pack_job().expect("the block closed");
        feeder.pack();
        // The decision is on the history with it, and then something changes.
        assert!(!look(feeder, inbound), "no slot for the write");
        if queued {
            looked_ahead(feeder, inbound);
        }
        unlooked(feeder);
        let slot = held.remove(0);
        if packing {
            feeder.handle(Inbound::Packed(PackedReply {
                packed: pack(&job),
                reservation: slot,
            }));
        } else {
            feeder.handle(printed(lines(6_420..6_421)));
            drop(slot);
        }
        assert!(feeder.window.timers.next().is_some(), "no look yet");
        woken_alone(feeder, inbound);
        assert!(
            feeder.window.timers.next().is_none(),
            "the facts looked at, packing {packing}, queued {queued}"
        );
        assert!(
            matches!(feeder.spilling.phase(), Phase::Active { .. }),
            "admitted, packing {packing}, queued {queued}, not {:?}",
            feeder.spilling.phase()
        );
    }
}

/// A slot let go wakes A's write, and a read a person waits for takes it
/// before A handles the wake. The write, taken again as decided or decided on
/// anew, finds no room and waits on where it did: that turn does not give its
/// request up, and the next slot is A's, ahead of the other terminal's.
#[test]
fn a_write_woken_whose_slot_a_visible_read_took_keeps_its_place() {
    for anew in [false, true] {
        let mut waiting = write_waiting();
        a_write_at_the_head(&mut waiting);
        let WriteWaiting {
            feeder,
            inbound,
            packer,
            held,
            woken,
            ..
        } = &mut waiting;
        if anew {
            feeder.window_facts_changed();
        }
        unlooked(feeder);
        drop(held.remove(0));
        let read = packer.reserve(PACKER_OF_ALL, Kind::Read, 1, WaitPriority::Visible);
        assert!(read.is_some(), "the read takes the slot A was woken for");

        woken_alone(feeder, inbound);
        assert_eq!(
            feeder.window.timers.next().is_none(),
            anew,
            "the facts looked at only to decide anew"
        );
        assert!(
            packer.is_waiting(feeder.sender, Kind::Write),
            "A's request still in the queue, anew {anew}"
        );
        assert!(
            matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }),
            "the write waits on, anew {anew}, not {:?}",
            feeder.spilling.phase()
        );

        // Given up and asked for again, it would wait behind the other's.
        drop(read);
        assert!(
            woken.try_recv().is_err(),
            "the other's request waits behind, anew {anew}"
        );
        assert!(
            pump(feeder, inbound).1,
            "A's write woken again and admitted, anew {anew}"
        );
    }
}

/// The body gone from VT, with the feeder not told as it always is: VT gives
/// no job for it, and the policy decides anew in the next turn.
#[test]
fn a_write_woken_whose_body_is_gone_is_refused_and_another_decided_on() {
    let mut waiting = write_waiting();
    a_write_at_the_head(&mut waiting);
    let WriteWaiting {
        feeder,
        inbound,
        packer,
        held,
        ..
    } = &mut waiting;
    let screen = feeder.screen.as_mut().expect("the screen");
    let tail = screen.protected_tail(window_rows(screen)).expect("the tail");
    let gone = WindowAction::Evict {
        through: LineNo(255),
    };
    let outcome = screen.apply_window(gone, window_rows(screen), tail);
    assert!(matches!(outcome, WindowOutcome::Applied), "{outcome:?}");
    drop(held.remove(0));
    woken_alone(feeder, inbound);
    assert!(
        matches!(feeder.spilling.phase(), Phase::Idle),
        "nothing taken, not {:?}",
        feeder.spilling.phase()
    );
    assert!(!packer.is_waiting(feeder.sender, Kind::Write), "its place given up");
    assert!(looks_again(inbound), "a look asked for");
    assert!(feeder.handle(Inbound::WindowContinue) == Flow::On);
    assert!(
        packer.is_waiting(feeder.sender, Kind::Write),
        "the next body's write asked for, not {:?}",
        feeder.spilling.phase()
    );
}

/// Whether the window posted itself a look, by what A's inbox holds now,
/// taken out and not handled.
fn looks_again(inbound: &Receiver<Inbound>) -> bool {
    inbound
        .try_iter()
        .any(|message| matches!(message, Inbound::WindowContinue))
}

#[test]
fn a_write_wake_for_no_waiting_request_decides_nothing() {
    let mut waiting = write_waiting();
    let WriteWaiting {
        feeder,
        inbound,
        packer,
        ..
    } = &mut waiting;
    // The budget holds no request of A's any longer, while the policy has
    // something to look at on its next continuation.
    packer.withdraw(feeder.sender, Kind::Write);
    feeder.window_facts_changed();
    assert!(inbound.try_recv().is_err(), "nothing waits in the inbox");
    // A turn on the wake would ask for the write anew, where no slot is
    // free, and leave the window looked at.
    assert!(feeder.receive(Inbound::Wake(Kind::Write)) == Flow::On);
    assert!(
        !packer.is_waiting(feeder.sender, Kind::Write),
        "the wake is ignored: nothing asked anew"
    );
    assert!(
        matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }),
        "nothing admitted, not {:?}",
        feeder.spilling.phase()
    );
    // The look is left to the one continuation the dirty window posts.
    assert!(
        matches!(inbound.try_recv(), Ok(Inbound::WindowContinue)),
        "the window's continuation"
    );
    assert!(inbound.try_recv().is_err(), "and nothing else");
}

/// The budget wakes a request once: a screen that falls while A answers its
/// wake answers nothing, and A's request would stand before the other
/// terminal's, too large to pass beside it, for as long as A is open. The fall
/// gives it up, and the other is woken with nothing more told to A.
#[test]
fn a_screen_fallen_as_its_write_was_woken_lets_the_other_terminal_s_request_go() {
    let mut waiting = write_waiting();
    // The other terminal lets all go: A's write, alone in the queue, is woken,
    // and its wake is taken as the run loop takes it.
    waiting.packer.withdraw(PACKER_OF_ALL, Kind::Packing);
    waiting.held.clear();
    let WriteWaiting {
        feeder,
        packer,
        woken,
        ..
    } = &mut waiting;
    let mut replies = Vec::new();
    feeder.ahead.take(&mut replies, false);
    assert!(
        matches!(replies[..], [Inbound::Wake(Kind::Write)]),
        "A's one wake"
    );
    // Nothing is reserved, so a job of any size passes, but not beside A's.
    let large = || {
        packer.reserve(
            PACKER_OF_ALL,
            Kind::Packing,
            MAX_RESERVED_BYTES + 1,
            WaitPriority::Background,
        )
    };
    assert!(large().is_none(), "A's share is kept for it");
    assert!(packer.is_waiting(PACKER_OF_ALL, Kind::Packing));
    assert!(woken.try_recv().is_err(), "the other is not woken yet");

    let mut answering = false;
    let flow = feeder.guarded(|feeder| {
        answering = feeder.window_write_wake();
        panic!("the screen falls, as this test asks")
    });
    assert!(flow == Flow::On, "A lives on");
    assert!(answering, "A's request was being answered");
    assert!(feeder.screen.is_none(), "fallen");
    assert!(
        !packer.is_waiting(feeder.sender, Kind::Write),
        "A's request is given up in the fall"
    );
    assert_eq!(woken.try_recv(), Ok(Kind::Packing), "the other is woken");
    assert!(large().is_some(), "and granted what it asked for");
}

/// A write that waits is asked again by a new attempt, which is active before
/// its body is taken: a screen that falls as it is taken leaves the request of
/// before in the budget's queue, and gives it up all the same.
#[test]
fn a_screen_fallen_as_its_waiting_write_was_asked_again_gives_the_request_up() {
    let mut waiting = write_waiting();
    let WriteWaiting {
        feeder,
        inbound,
        packer,
        ..
    } = &mut waiting;
    // The same body chosen again, up to its take, which is where VT falls.
    let (_, tail) = tails(feeder);
    let chosen = spilling::update(
        &feeder.spilling,
        &feeder.spill_records,
        spilling::Event::WindowChoice {
            target: feeder.spilling.target(),
            first: LineNo(0),
            tail,
            ready: true,
        },
    );
    assert!(
        matches!(chosen.effects[..], [spilling::Effect::Take { .. }]),
        "the body to be taken, and nothing withdrawn: {:?}",
        chosen.effects
    );
    feeder.spilling = chosen.state.expect("a new attempt");
    assert!(
        matches!(feeder.spilling.phase(), Phase::Active { .. }),
        "active, not {:?}",
        feeder.spilling.phase()
    );
    assert!(
        packer.is_waiting(feeder.sender, Kind::Write),
        "the request of before still waits"
    );
    assert!(inbound.try_recv().is_err(), "and is not woken");

    assert!(feeder.guarded(|_| panic!("the screen falls, as this test asks")) == Flow::On);
    assert!(feeder.screen.is_none(), "fallen");
    assert!(
        !packer.is_waiting(feeder.sender, Kind::Write),
        "the request is given up in the fall"
    );
}

/// A's request of `kind`, the one just woken: its wake is taken as the run loop
/// takes it, and the screen falls before the request is answered. The fall
/// itself gives the request up, with nothing told to A after.
fn given_up_in_the_fall(feeder: &mut Feeder, kind: Kind) {
    let mut replies = Vec::new();
    feeder.ahead.take(&mut replies, false);
    assert!(
        matches!(replies[..], [Inbound::Wake(woken)] if woken == kind),
        "A's one wake, for {kind:?}"
    );
    assert!(
        feeder.packer.is_waiting(feeder.sender, kind),
        "{kind:?} not answered yet"
    );
    assert!(feeder.guarded(|_| panic!("the screen falls, as this test asks")) == Flow::On);
    assert!(feeder.screen.is_none(), "fallen");
    assert!(
        !feeder.packer.is_waiting(feeder.sender, kind),
        "{kind:?} given up in the fall"
    );
}

#[test]
fn a_screen_fallen_as_its_packing_was_woken_gives_the_request_up() {
    // Two closed blocks, neither packed.
    let mut waiting = history_closed(600);
    waiting.packer.withdraw(PACKER_OF_ALL, Kind::Packing);
    waiting.held.clear();
    given_up_in_the_fall(&mut waiting.feeder, Kind::Packing);
}

#[test]
fn a_screen_fallen_as_its_read_was_woken_gives_the_request_up() {
    let dir = TemporaryDir::new();
    let packer =
        Arc::new(Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"));
    let mut terminal = on_disk_after(A, &packer, lines(0..256));
    let held = slots_taken(&packer);
    // At the history's start the view needs the oldest record, on the disk
    // alone.
    let OnDisk {
        feeder, inbound, ..
    } = &mut terminal;
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: 1_000_000.0,
        at: Duration::ZERO,
    }));
    settled(feeder, inbound, |_| ());
    drop(held);
    given_up_in_the_fall(feeder, Kind::Read);
}

#[test]
fn a_write_woken_in_an_open_frame_lets_the_next_head_go_and_asks_again_once_it_closes() {
    let mut waiting = write_waiting();
    a_write_at_the_head(&mut waiting);
    let WriteWaiting {
        feeder,
        inbound,
        packer,
        held,
        woken,
        ..
    } = &mut waiting;
    feeder.handle(printed(format!("A{OPEN}").into_bytes()));
    pump(feeder, inbound);
    // A's write is woken while the frame is open: the other terminal's
    // request behind it waits until A gives the head up.
    drop(held.remove(0));
    assert!(woken.try_recv().is_err(), "the head is A's");
    let (handled, admitted) = pump(feeder, inbound);
    assert!(handled && !admitted, "the wake handled, the write deferred");
    assert!(
        !packer.is_waiting(feeder.sender, Kind::Write),
        "the woken head given up"
    );
    assert!(take_each_slot(packer, woken, held), "the next head is served");
    // The frame closes: the write is asked for anew, behind the other.
    feeder.handle(printed(CLOSE.as_bytes().to_vec()));
    pump(feeder, inbound);
    assert!(
        packer.is_waiting(feeder.sender, Kind::Write),
        "the write asked for again, not {:?}",
        feeder.spilling.phase()
    );
    assert!(matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }));
}

/// `count` wide lines of A's output from line `from` on, each 2 048
/// characters long — its number, then letters drawn from `seed` — which
/// packing hardly shrinks.
fn noise(from: usize, count: usize, seed: &mut u64) -> Vec<u8> {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(count * 2_050);
    for n in from..from + count {
        bytes.extend(format!("{n:08} ").as_bytes());
        for _ in 0..2_039 {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            bytes.push(LETTERS[usize::try_from(*seed >> 58).expect("six bits")]);
        }
        bytes.extend(b"\r\n");
    }
    bytes
}

/// About 20 MiB of A's history past its window — over the allowance, under
/// the last limit — each block [`packed_here`], and hardly smaller packed.
fn past_the_allowance(feeder: &mut Feeder) {
    noise_held(feeder, 80);
}

/// What the letters of [`noise_held`] are drawn from.
const NOISE_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// `pieces` of 256 KiB of [`noise`] more in A's history, numbered as after
/// its first [`PACKED`] lines, each block [`packed_here`].
fn noise_held(feeder: &mut Feeder, pieces: usize) {
    feeder.handle(Inbound::HistoryLimit(2_000_000));
    let mut seed = NOISE_SEED;
    for piece in 0..pieces {
        feeder.handle(printed(noise(PACKED + piece * 128, 128, &mut seed)));
    }
    packed_here(feeder);
}

/// [`noise`] in A's history, empty before, each block [`packed_here`], until
/// what waits outside the window is over the allowance, and by no more than
/// the oldest body takes: its write alone brings the rest back within it.
fn past_the_allowance_by_less_than_the_oldest(feeder: &mut Feeder) {
    // The lines of one block.
    const BLOCK: usize = 32;
    feeder.handle(Inbound::HistoryLimit(2_000_000));
    let mut seed = NOISE_SEED;
    // The first line is longer than any other, and so the oldest body larger:
    // the one that crosses the allowance takes less, however each packs.
    let mut longer = noise(0, 1, &mut seed);
    longer.truncate(1_000);
    feeder.handle(printed(longer));
    for block in 0..400 {
        feeder.handle(printed(noise(block * BLOCK, BLOCK, &mut seed)));
        packed_here(feeder);
        let screen = feeder.screen.as_ref().expect("the screen");
        let facts = screen.window_facts(window_rows(screen));
        let oldest = body_holding(&facts, LineNo(0));
        let bytes = facts.bodies.iter().find(|body| Some(body.id) == oldest);
        let bytes = bytes.map_or(0, |body| body.bytes);
        let memory = Facts::from_vt(facts).memory().expect("the tail is known");
        if memory.over_limit() {
            assert!(
                memory.waiting() - bytes <= memory.limit,
                "the oldest body, of {bytes} bytes, is enough: {memory:?}"
            );
            return;
        }
    }
    panic!("the allowance is never crossed");
}

/// A write the budget woke whose turn cuts the history instead — the
/// overload overdue, and no one body's write enough to bring what waits
/// back within the allowance — gives the queue up in that very turn: the
/// other terminal, waiting behind it, is woken at once, and A's write,
/// asked for anew, waits behind it. That the history lost lines is told in
/// that turn too, once, with no output to come and show the screen.
#[test]
fn a_write_woken_whose_turn_trims_gives_the_queue_up_in_that_turn() {
    let mut waiting = write_waiting();
    a_write_at_the_head(&mut waiting);
    let WriteWaiting {
        _dir,
        mut feeder,
        inbound,
        packer,
        mut held,
        woken,
        _heard,
    } = waiting;
    past_the_allowance(&mut feeder);
    // The policy looks: the write keeps its place at the head, with no
    // room, and the overload's wait begins; its timer is stepped to its
    // time, the overload overdue.
    assert!(!look(&mut feeder, &inbound), "no slot for the write");
    assert!(matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }));
    let at = feeder.window.timers.next().expect("the overload's wait");
    let passed = feeder.window.timers.due(at).expect("it passes at its time");
    feeder.step_overload(passed);
    let first = feeder.screen.as_ref().expect("the screen").view().first();

    // A slot let go wakes A's write, the head; the other terminal's request
    // waits behind it.
    drop(held.remove(0));
    assert!(woken.try_recv().is_err(), "the other terminal waits behind A");
    let wake = inbound.try_recv().expect("A's write woken");
    assert!(matches!(wake, Inbound::Ahead), "the wake waits ahead");
    let lost = lost_told(&mut feeder);
    assert!(feeder.receive(wake) == Flow::On);
    let now = feeder.screen.as_ref().expect("the screen").view().first();
    assert!(now > first, "the woken turn cut the history: {first:?}, then {now:?}");
    assert_eq!(lost(), [(A, Out::HistoryLost { lost: true })], "told in that turn");
    assert!(
        !packer.is_waiting(feeder.sender, Kind::Write),
        "A's write gave its place up"
    );
    assert_eq!(
        woken.try_recv(),
        Ok(Kind::Packing),
        "the other terminal woken in that turn"
    );

    // A's next turns ask for the write anew: behind the other terminal,
    // woken first, though a slot is free.
    assert!(!receive_all(&mut feeder, &inbound), "A is not woken");
    assert!(
        packer.is_waiting(feeder.sender, Kind::Write),
        "A asks for its write anew"
    );
    assert!(
        matches!(feeder.spilling.phase(), Phase::WaitingBudget { .. }),
        "the write waits, not {:?}",
        feeder.spilling.phase()
    );
    let taken = packer.reserve(PACKER_OF_ALL, Kind::Packing, 1, WaitPriority::Background);
    assert!(taken.is_some(), "the other terminal takes the slot it was woken for");
    assert!(inbound.try_recv().is_err(), "no slot is left for A");

    // The screen shown again with nothing more cut: no second word of it.
    assert!(feeder.handle(Inbound::Event(terminal::Event::Limited)) == Flow::On);
    let then = feeder.screen.as_ref().expect("the screen").view().first();
    assert_eq!(then, now, "nothing more cut");
    assert_eq!(lost(), [], "told once");
}

/// What the feeder hands out from now on, listened to: whether a history lost
/// lines, and whose, each time it told since asked last.
fn lost_told(feeder: &mut Feeder) -> impl Fn() -> Vec<(SessionId, Out)> {
    let (told, outs) = mpsc::channel();
    feeder.out = Arc::new(move |session, out| {
        let _ = told.send((session, out));
    });
    move || {
        outs.try_iter()
            .filter(|(_, out)| matches!(out, Out::HistoryLost { .. }))
            .collect()
    }
}

/// Past the last limit with the overload overdue, the history is evicted
/// under the view that stands on its oldest line, where nothing may be
/// trimmed. The page is told of the lines lost in that very turn, with no
/// output to come and show the screen; and not again as more of them go.
#[test]
fn an_eviction_tells_at_once_that_the_history_lost_lines_and_the_next_one_nothing() {
    let mut waiting = history_packed();
    let WriteWaiting {
        feeder, inbound, ..
    } = &mut waiting;
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: 1_000_000.0,
        at: Duration::ZERO,
    }));
    let lost = lost_told(feeder);
    // About 25 MiB, over the last limit of 24 MiB; then, brought back to the
    // allowance of 16 MiB, over it again.
    for (pieces, told) in [
        (100, vec![(A, Out::HistoryLost { lost: true })]),
        (36, vec![]),
    ] {
        noise_held(feeder, pieces);
        // The policy looks, and the overload's wait begins; every timer is
        // stepped to its time, the overload overdue.
        assert!(!look(feeder, inbound), "no slot for the write");
        every_wait_passes(feeder);
        let screen = feeder.screen.as_ref().expect("the screen");
        let first = screen.view().first();
        let facts = Facts::from_vt(screen.window_facts(window_rows(screen)));
        let memory = facts.memory().expect("the tail is known");
        assert!(memory.over_last() && !memory.over_most(), "{memory:?}");
        assert_eq!(facts.trim_before, Some(first), "nothing may be trimmed");
        assert_eq!(lost(), [], "nothing told before the cut, {pieces} pieces");

        assert!(feeder.handle(Inbound::WindowContinue) == Flow::On);
        let now = feeder.screen.as_ref().expect("the screen").view().first();
        assert!(now > first, "evicted: {first:?}, then {now:?}");
        assert_eq!(lost(), told, "told in that turn, {pieces} pieces");
        // Back within the allowance: the look ends the overload, and the next
        // one has a wait of its own.
        look(feeder, inbound);
    }
}

/// What A's feeder handed out since: whether its history lost lines, each
/// time it told.
fn history_lost(outs: &Receiver<Out>) -> Vec<Out> {
    outs.try_iter()
        .filter(|out| matches!(out, Out::HistoryLost { .. }))
        .collect()
}

/// A cut VT makes, told here directly rather than chosen by the window's
/// policy, tells the page through the feeder's own out that the history
/// lost lines: once, as the next output shows the screen.
#[test]
fn a_cut_vt_makes_tells_the_page_once_that_the_history_lost_lines() {
    for cut in [
        WindowAction::Trim {
            through: LineNo(9),
        },
        WindowAction::Evict {
            through: LineNo(9),
        },
    ] {
        let (told, outs) = mpsc::channel();
        let (mut feeder, inbound, _heard) = feeder_with(
            Arc::new(Packer::start().expect("the packer's thread")),
            Arc::new(move |_, out| {
                let _ = told.send(out);
            }),
        );
        feeder.handle(printed(lines(0..600)));
        replies(&mut feeder, &inbound);
        assert!(history_lost(&outs).is_empty(), "{cut:?}: nothing lost before");
        let screen = feeder.screen.as_mut().expect("the screen");
        let tail = screen.protected_tail(0).expect("the tail at the width");
        let outcome = screen.apply_window(cut, 0, tail);
        assert!(
            matches!(outcome, WindowOutcome::Applied | WindowOutcome::AppliedNeed(_)),
            "{cut:?} applied: {outcome:?}"
        );
        feeder.handle(printed(lines(600..601)));
        assert_eq!(
            history_lost(&outs),
            [Out::HistoryLost { lost: true }],
            "{cut:?} told"
        );
        feeder.handle(printed(lines(601..602)));
        assert!(history_lost(&outs).is_empty(), "{cut:?} told once");
    }
}

/// A's inbox handed to it in order, as its run loop hands it, each message
/// once the packer's worker did every job given before — what it was asked
/// to pack, write or read on the way — until neither holds more for A.
/// `each` sees every message before A takes it.
fn settled(feeder: &mut Feeder, inbound: &Receiver<Inbound>, mut each: impl FnMut(&Inbound)) {
    for _ in 0..10_000 {
        worker_done(&feeder.packer);
        let Ok(message) = inbound.try_recv() else {
            return;
        };
        each(&message);
        assert!(feeder.receive(message) == Flow::On);
    }
    panic!("A never settled");
}

/// The bytes a sender has in flight that A was never handed: whatever A
/// gives back, these stay.
const NOT_HANDED: usize = 7;

/// A's output held, its history [`past_the_allowance`] and its write waiting
/// for a slot, with [`NOT_HANDED`] bytes in flight.
fn output_held() -> WriteWaiting {
    let mut waiting = write_waiting();
    let WriteWaiting { feeder, inbound, .. } = &mut waiting;
    past_the_allowance(feeder);
    assert!(!look(feeder, inbound), "no slot for the write");
    assert!(feeder.window.holds_output(), "held past the allowance");
    assert!(feeder.credit.take(NOT_HANDED));
    waiting
}

/// `bytes` of output sent to A and handled by it, as [`Terminals::output`]
/// and its run loop do.
///
/// [`Terminals::output`]: crate::infrastructure::terminals::Terminals::output
fn sent(feeder: &mut Feeder, bytes: Vec<u8>) {
    assert!(feeder.credit.take(bytes.len()), "let in");
    assert!(feeder.receive(printed(bytes)) == Flow::On);
}

/// The bytes counted in flight.
fn in_flight(credit: &Credit) -> usize {
    lock(&credit.flight).unread
}

/// The window's timers stepped, each at its time, until one lets the output
/// in.
fn hold_passes(feeder: &mut Feeder) {
    while feeder.window.holds_output() {
        let at = feeder.window.timers.next().expect("the hold's wait");
        let passed = feeder.window.timers.due(at).expect("it passes at its time");
        feeder.step_overload(passed);
    }
}

/// The window's timers stepped, each at its time, until none is left.
fn every_wait_passes(feeder: &mut Feeder) {
    while let Some(at) = feeder.window.timers.next() {
        let passed = feeder.window.timers.due(at).expect("it passes at its time");
        feeder.step_overload(passed);
    }
}

/// While the output is held, A reads what was let in before and gives none
/// of it back, so its sender waits once the flight is full; the hold's timer
/// alone, with no output and no answer, gives it all back, once.
#[test]
fn held_output_stays_in_flight_until_the_holds_time_passes() {
    let mut waiting = output_held();
    let feeder = &mut waiting.feeder;
    let live = |feeder: &Feeder| feeder.screen.as_ref().expect("the screen").view().live();
    let before = live(feeder);
    let piece = noise(PACKED + 10_240, 128, &mut 1);
    let len = piece.len();
    sent(feeder, piece);
    assert!(live(feeder) > before, "read as it came");
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED + len);
    assert!(NOT_HANDED + len >= OUTPUT_IN_FLIGHT, "the next piece has to wait");
    hold_passes(feeder);
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "given back once");
    sent(feeder, b"let in\r\n".to_vec());
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "out as it is handled");
}

/// The writing goes on while the output is held and lets it in by itself: the
/// bodies written are let go of one after another until few enough wait, and
/// only then is what the hold kept given back, with no timer stepped and no
/// output to come. The output goes on, and the history has every line of
/// before the hold, of it and of after it, in order: none was cut, and the
/// page is told of none lost.
#[test]
fn writing_that_catches_up_lets_the_held_output_go_on_and_loses_no_line() {
    let WriteWaiting {
        _dir,
        mut feeder,
        inbound,
        packer,
        held,
        _heard,
        ..
    } = output_held();
    let lost = lost_told(&mut feeder);
    let mut seed = NOISE_SEED;
    let before = [lines(0..PACKED), noise(PACKED, 10_240, &mut seed)].concat();
    let [kept, after] = [10_240, 10_368].map(|from| noise(PACKED + from, 128, &mut seed));
    let output = [before, kept.clone(), after.clone()].concat();
    let flight = NOT_HANDED + kept.len();
    assert!(flight >= OUTPUT_IN_FLIGHT, "the next piece has to wait");
    sent(&mut feeder, kept);

    // The other terminal lets every slot go: A's bodies are written.
    packer.withdraw(PACKER_OF_ALL, Kind::Packing);
    drop(held);
    for _ in 0..10_000 {
        if !feeder.window.holds_output() {
            break;
        }
        assert_eq!(in_flight(&feeder.credit), flight, "kept until it is let in");
        worker_done(&packer);
        let message = inbound.try_recv().expect("the writing goes on");
        assert!(!matches!(message, Inbound::Output(..)), "no output comes");
        assert!(feeder.receive(message) == Flow::On);
    }
    assert!(!feeder.window.holds_output(), "let in by the writing");
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "given back then");
    let screen = feeder.screen.as_ref().expect("the screen");
    let facts = Facts::from_vt(screen.window_facts(window_rows(screen)));
    let memory = facts.memory().expect("the tail is known");
    assert!(
        memory.waiting() + memory.in_flight <= RESUME_BEYOND_WINDOW_BYTES,
        "let in for what was written, not for want of writing: {memory:?}"
    );
    assert_eq!(screen.view().first(), LineNo(0), "and for no cut");

    sent(&mut feeder, after);
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "the output goes on");
    settled(&mut feeder, &inbound, |_| ());

    // All of it copied, its records read back from the disk.
    let pasteboard = Arc::new(Pasteboard::default());
    feeder.clipboard = Arc::new(OrderedClipboard::over(pasteboard.clone()));
    let (done, copied) = mpsc::channel();
    let answer = Box::new(move |answer: Copied| {
        let _ = done.send(answer);
    });
    let copy = Inbound::Copy(Turns::default().issue(), Copying::Buffer, answer);
    assert!(feeder.receive(copy) == Flow::On);
    settled(&mut feeder, &inbound, |_| ());
    let answer = copied.try_recv().expect("the copy answers");
    assert!(matches!(answer, Copied::Text { .. }), "{answer:?}");
    let text = pasteboard.texts().pop().expect("the text copied");
    let output = String::from_utf8(output).expect("letters alone");
    let mut lines = text.lines().zip(output.lines());
    let differs = lines.position(|(copied, printed)| copied != printed);
    assert_eq!(differs, None, "the first line that is not as printed");
    assert_eq!(text.lines().count(), output.lines().count());
    assert_eq!(lost(), [], "nothing told lost");
}

/// A write answered after the hold's time passed gives nothing back again;
/// its body let go of lets the output be held anew, and the bodies written
/// one after another end that hold and give back what it kept, with no output
/// in between.
#[test]
fn a_late_answer_holds_the_output_anew_and_the_writing_lets_it_in() {
    let WriteWaiting {
        _dir,
        mut feeder,
        inbound,
        packer,
        held,
        _heard,
        ..
    } = output_held();
    sent(&mut feeder, b"held\r\n".to_vec());
    // The other terminal lets every slot go: A's write goes out on its wake,
    // and its answer waits ahead of the inbox.
    packer.withdraw(PACKER_OF_ALL, Kind::Packing);
    drop(held);
    assert!(feeder.receive(Inbound::WindowContinue) == Flow::On);
    assert!(
        matches!(feeder.spilling.phase(), Phase::Active { .. }),
        "the write out, not {:?}",
        feeder.spilling.phase()
    );
    worker_done(&packer);
    assert!(feeder.window.holds_output(), "a write out lets nothing in");
    hold_passes(&mut feeder);
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED);
    // The answer, then the window's look.
    assert!(feeder.receive(Inbound::WindowContinue) == Flow::On);
    assert!(feeder.window.holds_output(), "held anew after the release");
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "nothing given back twice");
    // The new hold keeps output of its own. Written to the end, no timer
    // stepped.
    sent(&mut feeder, b"held anew\r\n".to_vec());
    assert!(in_flight(&feeder.credit) > NOT_HANDED, "kept by the new hold");
    settled(&mut feeder, &inbound, |message| {
        assert!(!matches!(message, Inbound::Output(..)), "no output comes");
    });
    assert!(!feeder.window.holds_output(), "let in by the writing");
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "given back once");
}

/// A frame opened by output let in before gives everything back at once: what
/// closes it may still wait to be let in. Closed, the output is held again.
#[test]
fn a_frame_opened_while_the_output_is_held_lets_it_in() {
    let mut waiting = output_held();
    let WriteWaiting { feeder, inbound, .. } = &mut waiting;
    sent(feeder, b"held\r\n".to_vec());
    assert!(in_flight(&feeder.credit) > NOT_HANDED);
    sent(feeder, format!("A{OPEN}").into_bytes());
    assert!(!feeder.window.holds_output());
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "given back in that turn");
    sent(feeder, CLOSE.as_bytes().to_vec());
    assert!(!look(feeder, inbound), "still no slot");
    assert!(feeder.window.holds_output(), "held again");
}

/// A new size that waits for quiet gives everything back at once, as nothing
/// is written by a width about to change. The size back as it was, the output
/// is held again, and the next one gives back nothing more.
#[test]
fn a_size_that_waits_while_the_output_is_held_lets_it_in() {
    let mut waiting = output_held();
    let (feeder, inbound) = (&mut waiting.feeder, &waiting.inbound);
    let narrower = [view(A, Grid { cols: 10, ..GRID }).as_view(VIEW.0)];
    sent(feeder, b"held\r\n".to_vec());
    assert!(in_flight(&feeder.credit) > NOT_HANDED);
    laid(feeder, &narrower);
    assert!(terminal::unsettled(&feeder.machine), "the size waits");
    assert!(!feeder.window.holds_output());
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "given back");
    laid(feeder, &listed(A));
    assert!(!terminal::unsettled(&feeder.machine), "no size waits");
    assert!(!look(feeder, inbound), "still no slot");
    assert!(feeder.window.holds_output(), "held again");
    laid(feeder, &narrower);
    assert!(!feeder.window.holds_output());
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "and only once");
}

/// A write that fails while the output is held stops the writing, and the
/// window's look that its answer asks for gives everything back, with no
/// output to come; the hold's timer, passing later, gives back nothing more.
#[test]
fn a_write_that_fails_while_the_output_is_held_lets_it_in() {
    let WriteWaiting {
        _dir: dir,
        mut feeder,
        inbound,
        packer,
        held,
        _heard,
        ..
    } = output_held();
    sent(&mut feeder, b"held\r\n".to_vec());
    let flight = in_flight(&feeder.credit);
    assert!(flight > NOT_HANDED);
    // The history's directory is gone before anything of A's is written in
    // it, and the other terminal lets every slot go.
    fs::remove_dir_all(&dir.0).expect("the directory goes");
    packer.withdraw(PACKER_OF_ALL, Kind::Packing);
    drop(held);
    assert!(feeder.receive(Inbound::WindowContinue) == Flow::On);
    assert!(
        matches!(feeder.spilling.phase(), Phase::Active { .. }),
        "the write out, not {:?}",
        feeder.spilling.phase()
    );
    assert!(feeder.window.holds_output(), "a write out lets nothing in");
    assert_eq!(in_flight(&feeder.credit), flight);
    settled(&mut feeder, &inbound, |message| {
        assert!(!matches!(message, Inbound::Output(..)), "no output comes");
    });
    assert!(
        matches!(
            feeder.spilling.phase(),
            Phase::Paused {
                stop: Stop::Failed,
                ..
            }
        ),
        "the writing stopped, not {:?}",
        feeder.spilling.phase()
    );
    assert!(!feeder.window.holds_output());
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "given back");
    every_wait_passes(&mut feeder);
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "and only once");
}

/// A screen that falls while the output is held gives everything back in the
/// fall itself, with no timer to wait for; the hold's timer, passing later,
/// gives back nothing more.
#[test]
fn a_screen_fallen_while_the_output_is_held_lets_it_in() {
    let mut waiting = output_held();
    let feeder = &mut waiting.feeder;
    sent(feeder, b"held\r\n".to_vec());
    assert!(in_flight(&feeder.credit) > NOT_HANDED);
    assert!(feeder.guarded(|_| panic!("the screen falls, as this test asks")) == Flow::On);
    assert!(feeder.screen.is_none(), "fallen");
    assert!(!feeder.window.holds_output());
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "given back in the fall");
    every_wait_passes(feeder);
    assert_eq!(in_flight(&feeder.credit), NOT_HANDED, "and only once");
}

/// Stopped while the output is held, A closes its flight and gives nothing
/// back: whoever waits returns, and nothing more is let in.
#[test]
fn a_feeder_stopped_while_the_output_is_held_closes_its_flight() {
    let mut waiting = output_held();
    let feeder = &mut waiting.feeder;
    sent(feeder, b"held\r\n".to_vec());
    let credit = Arc::clone(&feeder.credit);
    let counted = in_flight(&credit);
    assert!(counted > NOT_HANDED);
    assert!(feeder.receive(Inbound::Stop) == Flow::End);
    drop(waiting);
    assert_eq!(in_flight(&credit), counted, "nothing given back");
    assert!(!credit.take(1), "closed");
}

/// The body that holds `line` in memory, of those `facts` tell.
fn body_holding(facts: &WindowFacts, line: LineNo) -> Option<u64> {
    facts
        .bodies
        .iter()
        .find(|body| body.refs.iter().any(|at| at.first <= line && line <= at.last))
        .map(|body| body.id)
}

/// A's oldest block, far past its window, written to a real directory and
/// let go of in memory by the window's policy alone, is read back from the
/// disk when its view moves to it, and the view shows it once it is loaded.
///
/// Proven here, on that one block: its body in memory before; after, its
/// record on the disk with its lines held and its body gone — a release,
/// not a cut, as no line is lost and nothing lost is told; a scan of its
/// first line needing that record read whole; the view's move asking that
/// very read of the packer, the disk answering it with the body; the body
/// installed, the line read from memory again; and the view's Frame of it
/// shown only after that. Besides, the next block written as well, found by
/// its own first line, not the history's. Not proven here: the policy's decisions apart
/// from what they did (the window's own tests), and search and copy (the
/// terminals' test of an old hit on the disk).
#[test]
fn an_old_block_written_and_let_go_of_is_read_back_for_its_view() {
    let dir = TemporaryDir::new();
    let packer = Arc::new(
        Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
    );
    let (told, outs) = mpsc::channel();
    let (mut feeder, inbound, heard) = feeder_with(
        Arc::clone(&packer),
        Arc::new(move |_, out| {
            let _ = told.send(out);
        }),
    );
    packer.register(feeder.sender, feeder.waker());
    let first = LineNo(0);
    let mut output = b"old marker\r\n".to_vec();
    output.extend(lines(1..6_000));
    feeder.handle(printed(output));
    let screen = feeder.screen.as_mut().expect("the screen");
    let old = body_holding(&screen.window_facts(window_rows(screen)), first)
        .expect("the oldest block's body in memory");
    assert!(screen.held_records().records.is_empty(), "nothing on the disk yet");

    // Every block packed. The policy's look after output is due on the run
    // loop's timer, which nothing runs here: it is asked to look now, as a
    // material change asks it, and each write's answer asks it again.
    settled(&mut feeder, &inbound, |_| ());
    feeder.window_facts_changed();
    feeder.handle(Inbound::WindowContinue);
    settled(&mut feeder, &inbound, |_| ());
    let screen = feeder.screen.as_mut().expect("the screen");
    let facts = screen.window_facts(window_rows(screen));
    assert!(
        facts.bodies.iter().all(|body| body.id != old),
        "the oldest block's body let go of"
    );
    assert_eq!(body_holding(&facts, first), None, "nothing holds its line in memory");
    let held = screen.held_records();
    let record = held.records.first().expect("the oldest block's record");
    assert_eq!(record.first, first, "its record holds the history's first line");
    // The next block's write was asked by its own first held line, 256, and
    // found there: a write asked by another line, the history's first, finds
    // the oldest block, not this one, and writes nothing.
    let written: Vec<LineNo> = held.records.iter().map(|record| record.first).collect();
    assert!(
        written.contains(&LineNo(256)),
        "the block from line 256 written too: {written:?}"
    );
    let need = match screen.try_scan(first, Toward::Newer, |_, _| ControlFlow::Break(())) {
        ControlFlow::Break(ScanStop::Need { need, from, .. }) if from == first => need,
        other => panic!("the first line needs its record read, not {other:?}"),
    };
    assert_eq!(need.kind, ReadKind::Full, "the body, its text");
    assert!(history_lost(&outs).is_empty(), "no line lost");
    let _ = said(&heard);

    // The view moves to the history's top: its Frame needs the record.
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: 1_000_000.0,
        at: Duration::ZERO,
    }));
    let mut read = None;
    let mut before = Vec::new();
    settled(&mut feeder, &inbound, |message| {
        let Inbound::ReadFinished(result) = message else {
            return;
        };
        if read.is_some() || result.request.job.reserve() != need.reserve {
            return;
        }
        match &result.data {
            Ok(SpillReadData::Full(done)) => read = Some(done.job().descriptor().base),
            // Its rows' shapes alone, which a move may ask for first.
            Ok(SpillReadData::Geometry(_)) => return,
            Err(_) => panic!("the disk answers the read with the record"),
        }
        before = said(&heard);
    });
    assert_eq!(read, Some(first.0), "the record of the first line, read whole");
    let old_shown =
        |said: &Said| matches!(said, Said::Shown(frame) if text(frame).contains("old marker"));
    assert!(!before.iter().any(old_shown), "nothing of it shown before it is read");
    let mut lines_read = Vec::new();
    let screen = feeder.screen.as_mut().expect("the screen");
    let stop = screen.try_scan(first, Toward::Newer, |at, text| {
        lines_read.push((at, text.text().to_string()));
        ControlFlow::Break(())
    });
    assert_eq!(stop, ControlFlow::Break(ScanStop::Visitor), "its body installed");
    assert_eq!(lines_read, [(first, "old marker".to_string())]);
    let after = said(&heard);
    let Some(Said::Shown(frame)) = after.iter().rev().find(|said| matches!(said, Said::Shown(_)))
    else {
        panic!("the view's Frame after the read, not {after:?}")
    };
    assert_eq!(
        text(frame),
        "old marker\nline 1\nline 2\nline 3\nline 4",
        "the history's first lines, in their order"
    );
    assert!(history_lost(&outs).is_empty(), "no line lost");
}

/// The bytes a [`small_quota`] has room for: more than the records of these
/// tests take, until others take the rest.
const SMALL_QUOTA: u64 = 1 << 20;

/// A packer writing under `dir`, its files under a quota of [`SMALL_QUOTA`].
fn small_quota(dir: &TemporaryDir) -> (Arc<Packer>, Arc<Quota>) {
    let quota = Arc::new(Quota::with_available(SMALL_QUOTA, 0, |_| Ok(u64::MAX)));
    let packer = Packer::start_with_history_and_quota(Some(dir.0.clone()), Arc::clone(&quota));
    (Arc::new(packer.expect("the packer's thread")), quota)
}

/// A terminal whose history past its window is on the disk.
struct OnDisk {
    feeder: Feeder,
    inbound: Receiver<Inbound>,
    outs: Receiver<Out>,
    heard: Receiver<Heard>,
}

/// How many records [`on_disk`] has written: 23 closed blocks of its 6_000
/// lines, all outside the window's 25 rows, which begin in the open block of
/// the lines from 5_888 on.
const ON_DISK: u64 = 23;

/// The first line of each of the `count` oldest blocks.
fn blocks(count: u64) -> Vec<LineNo> {
    (0..count).map(|block| LineNo(block * 256)).collect()
}

/// `session`'s terminal, the records of its [`ON_DISK`] blocks written
/// through `packer`: the first of blank lines, so the smallest.
fn on_disk(session: SessionId, packer: &Arc<Packer>) -> OnDisk {
    on_disk_after(session, packer, b"\r\n".repeat(256))
}

/// The same, the 256 lines of the first record those of `oldest`.
fn on_disk_after(session: SessionId, packer: &Arc<Packer>, oldest: Vec<u8>) -> OnDisk {
    let (told, outs) = mpsc::channel();
    let out: Outs = Arc::new(move |_, out| {
        let _ = told.send(out);
    });
    let (mut feeder, inbound, heard) = feeder_of(session, Arc::clone(packer), out);
    packer.register(feeder.sender, feeder.waker());
    let output = [oldest, lines(256..6_000)].concat();
    feeder.handle(printed(output));
    settled(&mut feeder, &inbound, |_| ());
    feeder.window_facts_changed();
    feeder.handle(Inbound::WindowContinue);
    settled(&mut feeder, &inbound, |_| ());
    let terminal = OnDisk {
        feeder,
        inbound,
        outs,
        heard,
    };
    assert_eq!(terminal.records(), blocks(ON_DISK));
    terminal
}

impl OnDisk {
    /// The first line of each record held.
    fn records(&self) -> Vec<LineNo> {
        let screen = self.feeder.screen.as_ref().expect("the screen");
        let held = screen.held_records().records;
        held.iter().map(|record| record.first).collect()
    }

    /// The first line held.
    fn first(&self) -> LineNo {
        self.feeder.screen.as_ref().expect("the screen").view().first()
    }

    /// The block from line 5_888 on leaves the window, and its write is refused
    /// by the quota, which others filled: what its record takes, and the
    /// messages that wait then, the window's look among them, kept back.
    fn refused(&mut self) -> (u64, Vec<Inbound>) {
        let OnDisk {
            feeder, inbound, ..
        } = self;
        // The block closes and is packed while still inside the window; the
        // lines after take it out with no other block closed.
        feeder.handle(printed(lines(6_000..PACKED)));
        settled(feeder, inbound, |_| ());
        feeder.handle(printed(lines(PACKED..PACKED + 30)));
        feeder.window_facts_changed();
        feeder.handle(Inbound::WindowContinue);
        for _ in 0..1_000 {
            if let Phase::Paused { stop, .. } = feeder.spilling.phase() {
                let Stop::Quota { needed, missing } = stop else {
                    panic!("the quota refuses the write, not {stop:?}");
                };
                assert_eq!(missing, needed, "no room at all");
                worker_done(&feeder.packer);
                let kept: Vec<Inbound> = inbound.try_iter().collect();
                let look = |message: &Inbound| matches!(message, Inbound::WindowContinue);
                assert!(kept.iter().any(look), "the window's look is to come");
                return (needed, kept);
            }
            worker_done(&feeder.packer);
            let message = inbound.try_recv().expect("the write's refusal");
            assert!(feeder.receive(message) == Flow::On);
        }
        panic!("the write was never refused");
    }

    /// The page lays its view out at `grid`, then hides it before the size
    /// settles: the terminal takes the size with no view shown.
    fn hidden_at(&mut self, grid: Grid) {
        let feeder = &mut self.feeder;
        laid(feeder, &[view(A, grid).as_view(VIEW.0)]);
        laid(feeder, &[]);
        size_settles(feeder);
        let screen = feeder.screen.as_ref().expect("the screen");
        assert_eq!(screen.view().cols(), usize::from(grid.cols), "the size taken");
    }

    /// With no view shown, the window looks and does all it finds to do: it
    /// tells its protected tail, keeps no body older than that in memory, and
    /// reads no record.
    fn window_holds(&mut self) {
        self.feeder.window_facts_changed();
        self.feeder.handle(Inbound::WindowContinue);
        settled(&mut self.feeder, &self.inbound, |message| {
            let read = matches!(message, Inbound::ReadStarted(_) | Inbound::ReadFinished(_));
            assert!(!read, "a record read for no view");
        });
        let screen = self.feeder.screen.as_ref().expect("the screen");
        let facts = screen.window_facts(window_rows(screen));
        let WindowBoundary::Ready(tail) = facts.boundary else {
            panic!("the window's boundary told, not {:?}", facts.boundary);
        };
        let first = tail.first().expect("a protected line");
        let within = facts
            .bodies
            .iter()
            .all(|body| body.refs.iter().any(|line| line.last >= first));
        assert!(within, "a body older than line {first:?} still in memory");
    }

    /// The messages `kept` back handed to it now.
    fn handed(&mut self, kept: Vec<Inbound>) {
        for message in kept {
            assert!(self.feeder.receive(message) == Flow::On);
        }
    }
}

/// Another terminal's room is found by the window's look itself when the word
/// of it waits behind that look: the write refused goes out, and no history
/// is dropped for a room no longer missing.
#[test]
fn room_another_freed_is_found_by_a_look_ahead_of_its_word_and_no_line_is_lost() {
    let dir = TemporaryDir::new();
    let (packer, quota) = small_quota(&dir);
    let mut other = on_disk(SessionId(2), &packer);
    let mut terminal = on_disk(A, &packer);
    let _rest = quota
        .reserve(SMALL_QUOTA - quota.used_bytes(), &dir.0)
        .expect("the rest of the quota");
    let (needed, kept) = terminal.refused();
    // The other terminal's history is wiped, its files with it.
    other.feeder.handle(printed(b"\x1b[3J".to_vec()));
    worker_done(&packer);
    assert_eq!(quota.missing(needed), 0, "room enough");
    let word = terminal.inbound.try_recv().expect("the word of it");
    assert!(matches!(word, Inbound::RoomFreed));

    terminal.handed(kept);
    assert_eq!(terminal.first(), LineNo(0), "nothing dropped");
    assert!(
        !matches!(terminal.feeder.spilling.phase(), Phase::Paused { .. }),
        "writing goes on before the word"
    );
    terminal.handed(vec![word]);
    settled(&mut terminal.feeder, &terminal.inbound, |_| ());
    assert_eq!(terminal.records(), blocks(ON_DISK + 1));
    assert_eq!(terminal.first(), LineNo(0));
    assert_eq!(history_lost(&terminal.outs), []);
}

/// The history dropped for the quota is what it lacks at the window's look:
/// all the write needs when nobody freed any, and no more than the rest when
/// others freed a part.
#[test]
fn history_goes_only_for_what_the_quota_lacks_at_the_look() {
    for left in [None, Some(1)] {
        let dir = TemporaryDir::new();
        let (packer, quota) = small_quota(&dir);
        let mut terminal = on_disk(A, &packer);
        let room = SMALL_QUOTA - quota.used_bytes();
        let others = quota.reserve(room, &dir.0).expect("the rest of the quota");
        let (needed, kept) = terminal.refused();
        let screen = terminal.feeder.screen.as_ref().expect("the screen");
        let records = screen.held_records().records;
        assert!(records[0].bytes < needed, "one record is not all it needs");
        let missing = left.unwrap_or(needed);
        // The others keep all of it, or all but what leaves `missing`.
        others.commit(room - (needed - missing));
        assert_eq!(quota.missing(needed), missing);
        let mut freed = 0;
        let gone = records
            .iter()
            .take_while(|record| {
                let more = freed < missing;
                freed += record.bytes;
                more
            })
            .count();

        terminal.handed(kept);
        settled(&mut terminal.feeder, &terminal.inbound, |_| ());
        let all = blocks(ON_DISK + 1);
        let held = &all[gone..];
        assert_eq!(terminal.records(), held, "{left:?} bytes left missing");
        assert_eq!(terminal.first(), held[0], "{left:?} bytes left missing");
    }
}

/// `listed` laid out by the page, on the display and for the views' machine.
fn laid(feeder: &mut Feeder, listed: &[Hole]) {
    lay(&feeder.shown, listed);
    let listed = listed.iter().map(Hole::listed).collect();
    feeder.handle(Inbound::View(views::Event::Laid(listed)));
}

/// The wait of a new size passes: the terminal takes it.
fn size_settles(feeder: &mut Feeder) {
    while terminal::unsettled(&feeder.machine) {
        let at = feeder.timers.next().expect("the size's wait");
        if let Some(passed) = feeder.timers.due(at) {
            feeder.handle(Inbound::Event(passed));
        }
    }
}

/// A terminal hidden while its oldest record on the disk, cut at its start by
/// the history's limit, is too wide for a new size, and back at the old one:
/// its window goes on with the output that comes then. Shown at the history's
/// start after, its view waits for the budget, is woken, and has each record
/// read once.
#[test]
fn a_hidden_terminal_narrowed_and_back_moves_its_window_on_and_shows_its_cut_oldest_record() {
    let wide = |n: u64| format!("{n:016}");
    let dir = TemporaryDir::new();
    let packer = Arc::new(
        Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
    );
    let oldest: String = (0..256).map(|n| wide(n) + "\r\n").collect();
    let mut terminal = on_disk_after(A, &packer, oldest.into_bytes());
    terminal.feeder.handle(Inbound::HistoryLimit(5_950));
    terminal.window_holds();
    let cut = terminal.first();
    assert!(LineNo(0) < cut && cut < LineNo(256), "cut in the oldest record: {cut:?}");

    // Narrower than the oldest record's lines, and no other's.
    terminal.hidden_at(Grid { cols: 10, ..GRID });
    terminal.window_holds();
    terminal.hidden_at(GRID);
    terminal.window_holds();
    let mut records = blocks(ON_DISK);
    records[0] = cut;
    assert_eq!(terminal.records(), records);

    // The block from line 5_888 on closes, and then leaves the window.
    terminal.feeder.handle(printed(lines(6_000..PACKED)));
    terminal.window_holds();
    terminal.feeder.handle(printed(lines(PACKED..PACKED + 30)));
    terminal.window_holds();
    let first = terminal.first();
    assert!(cut < first && first < LineNo(256), "cut further in it: {first:?}");
    let mut records = blocks(ON_DISK + 1);
    records[0] = first;
    assert_eq!(terminal.records(), records, "the window went on");

    let held = slots_taken(&packer);
    let OnDisk {
        feeder,
        inbound,
        heard,
        ..
    } = &mut terminal;
    laid(feeder, &listed(A));
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: 1_000_000.0,
        at: Duration::ZERO,
    }));
    settled(feeder, inbound, |message| {
        assert!(!matches!(message, Inbound::ReadStarted(_)), "no slot to read in");
    });
    assert!(packer.is_waiting(feeder.sender, Kind::Read), "the view's read waits");
    drop(held);
    let mut reads = Vec::new();
    settled(feeder, inbound, |message| {
        if let Inbound::ReadFinished(result) = message {
            assert!(result.data.is_ok(), "the disk answers");
            let read = (result.request.job.reserve(), result.request.kind);
            assert!(!reads.contains(&read), "read again: {read:?}");
            reads.push(read);
        }
    });
    assert!(!reads.is_empty(), "the oldest record read");
    assert!(!packer.is_waiting(feeder.sender, Kind::Read), "nothing waits");
    let said = said(heard);
    let Some(Said::Shown(frame)) = said.iter().rev().find(|said| matches!(said, Said::Shown(_)))
    else {
        panic!("the view's Frame after the read, not {said:?}")
    };
    let shown: Vec<String> = (first.0..first.0 + 5).map(wide).collect();
    assert_eq!(text(frame), shown.join("\n"), "the history's first lines");
}

/// The left button over the text at cell `col` of `line`, `mods` held.
fn pointed(action: Action, mods: Mods, line: u64, col: u32) -> Inbound {
    let point = TextPoint {
        line: LineNo(line),
        col,
    };
    Inbound::View(views::Event::Pointer {
        view: VIEW,
        pointer: Pointer {
            at: CssPoint { x: 10.0, y: 10.0 },
            button: Button::Left,
            action,
            clicks: 1,
            mods,
        },
        hit: Box::new(Hit {
            text: Some(TextHit {
                point,
                row: Unit {
                    start: TextPoint { col: 0, ..point },
                    end: TextPoint {
                        col: LINE_END,
                        ..point
                    },
                },
                beyond: 0,
                word: None,
                line: None,
            }),
            link: None,
        }),
        tracking: false,
        thumb: false,
        seen: None,
    })
}

/// The rows and columns the selection covers in each Frame shown.
fn selections(heard: &Receiver<Heard>) -> Vec<Vec<(u16, u16, u16)>> {
    let spans = |said| match said {
        Said::Shown(frame) => Some(
            frame
                .highlights
                .iter()
                .map(|span| (span.row, span.start_col, span.end_col))
                .collect(),
        ),
        _ => None,
    };
    said(heard).into_iter().filter_map(spans).collect()
}

/// The scrollbar over the grid: a press and a click at its strip, over a link,
/// go by the thumb of the frame on screen — whatever the last one made has.
#[test]
fn a_thumb_on_screen_keeps_a_press_and_a_click_from_the_link_under_it() {
    let (mut feeder, _inbound, heard) = feeder();
    // A hole of the same grid with no track beside it. The view is hidden
    // while the style changes, so the terminal is never asked another size.
    let over_grid = Listed {
        measure: Measure::Rect {
            width: 80.0,
            height: 25.0,
        },
        ..listed(A)[0].listed()
    };
    for event in [
        views::Event::Laid(Vec::new()),
        views::Event::Scroller(ScrollerStyle::Overlay),
        views::Event::Laid(vec![over_grid]),
    ] {
        feeder.handle(Inbound::View(event));
    }
    // The bottom row a link from edge to edge, with nothing above the view;
    // then the same again, a row above it now.
    let linked = "\x1b]8;;https://x.dev\x1b\\a link over the edge\x1b]8;;\x1b\\";
    let mut printed_on = |before: &str| {
        feeder.handle(printed(format!("{before}{linked}").into_bytes()));
        feeder.shown.drawn(A, VIEW).expect("a frame on screen")
    };
    let bare = printed_on("\r\n\r\n\r\n\r\n");
    let thumbed = printed_on("\r\n");
    assert_eq!((bare.has_thumb(), thumbed.has_thumb()), (false, true));

    // With `drawn` on screen: the link a click on the strip opens, and
    // whether a drag along the row from there selects.
    let mut tried = |drawn: &Drawn| {
        let shown = Arc::clone(&feeder.shown);
        let on_screen = || assert!(shown.show(VIEW, Arc::clone(&drawn.frame), drawn.source));
        let at = |x| CssPoint { x, y: 22.5 };
        on_screen();
        let (tell, told) = mpsc::channel();
        feeder.handle(Inbound::Link {
            view: VIEW,
            point: at(74.0),
            drawn: Some(drawn.clone()),
            answer: LinkAnswer::new(move |link| {
                let _ = tell.send(link);
            }),
        });
        let link = told.try_recv().expect("answered at once");
        let _ = said(&heard);
        for (action, x) in [(Action::Down, 74.0), (Action::Move, 2.0), (Action::Up, 2.0)] {
            on_screen();
            feeder.handle(Inbound::Input(Input::Pointer {
                view: VIEW,
                pointer: Pointer {
                    at: at(x),
                    ..bar_pointer(action, 22.5)
                },
            }));
        }
        let selects = selections(&heard).iter().any(|spans| !spans.is_empty());
        (link.map(|link| link.target), selects)
    };
    assert_eq!(tried(&thumbed), (None, false), "the thumb's");
    let target = "https://x.dev".to_string();
    assert_eq!(tried(&bare), (Some(target), true), "the text's");
}

/// The link a click at `point` of [`VIEW`] opens, answered at once.
fn clicked(feeder: &mut Feeder, point: CssPoint) -> Option<String> {
    let (tell, told) = mpsc::channel();
    feeder.handle(Inbound::Link {
        view: VIEW,
        point,
        drawn: feeder.shown.drawn(A, VIEW),
        answer: LinkAnswer::new(move |link| {
            let _ = tell.send(link);
        }),
    });
    let link = told.try_recv().expect("answered at once");
    link.map(|link| link.target)
}

/// An update held back: the screen has the rest of an address as a line of its
/// own, of the same text, while the frame on screen shows them as one.
#[test]
fn a_click_in_a_held_update_opens_no_part_of_an_address_shown_longer() {
    let (mut feeder, inbound, _heard) = feeder();
    // The address starts on the 256th row of its line, the last the history
    // takes as one; its end is the first row of the screen.
    let (head, tail) = ("http://a.b/ccccccccc", "$/c.ts");
    let before = "w".repeat(255 * 20 - 1);
    let line = format!("{before} {head}{tail}");
    feeder.handle(printed(format!("{line}{}", "\r\ny".repeat(4)).into_bytes()));
    // Two rows up.
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: 10.0,
        at: Duration::ZERO,
    }));
    receive_all(&mut feeder, &inbound);
    let on_screen = |feeder: &Feeder| {
        let drawn = feeder.shown.drawn(A, VIEW).expect("a frame on screen");
        text(&drawn.frame)
    };
    let shown = format!("{}\n{head}\n{tail}\ny\ny", "w".repeat(19));
    assert_eq!(on_screen(&feeder), shown);
    let on_head = CssPoint { x: 10.0, y: 7.5 };
    assert_eq!(clicked(&mut feeder, on_head), Some(format!("{head}{tail}")));

    feeder.handle(printed(OPEN.as_bytes().to_vec()));
    feeder.handle(printed(format!("\x1b[1;1H\x1b[2K{tail}").into_bytes()));
    assert_eq!(on_screen(&feeder), shown, "still held");
    assert_eq!(clicked(&mut feeder, on_head), None);

    // The frame after it reads the same, and shows two lines.
    feeder.handle(printed(CLOSE.as_bytes().to_vec()));
    receive_all(&mut feeder, &inbound);
    assert_eq!(on_screen(&feeder), shown);
    assert_eq!(clicked(&mut feeder, on_head), Some(head.to_string()));
}

const SHIFT: Mods = Mods {
    shift: true,
    alt: false,
    ctrl: false,
    meta: false,
};
const ALT: Mods = Mods {
    shift: false,
    alt: true,
    ctrl: false,
    meta: false,
};

/// A terminal shown at the bottom, a rectangle's anchor pressed on the second
/// row of its first line, 30 cells long, whose record is on the disk alone.
/// The line starts with a `wide` character, and then only its record tells
/// where its rows break; or it has none, and its length does.
fn anchored_on_disk(packer: &Arc<Packer>, wide: bool) -> OnDisk {
    let first = if wide {
        format!("界{:028}", 0)
    } else {
        format!("{:030}", 0)
    };
    let others = (1..256).map(|n| format!("{n:030}"));
    let oldest: String = std::iter::once(first)
        .chain(others)
        .map(|line| line + "\r\n")
        .collect();
    let mut terminal = on_disk_after(A, packer, oldest.into_bytes());
    let feeder = &mut terminal.feeder;
    feeder.handle(pointed(Action::Down, ALT, 0, 25));
    feeder.handle(pointed(Action::Up, Mods::default(), 0, 25));
    let _ = said(&terminal.heard);
    // It reads and unpacks nothing into memory.
    let screen = terminal.feeder.screen.as_ref().expect("the screen");
    let row = screen.view().row_holding(LineNo(0), 25);
    assert_eq!(row.is_err(), wide, "the anchor's row needs the record: {row:?}");
    terminal
}

/// The inbox handed to A until it settles, each read answered by the disk, or
/// with the `failure` told: the records read, in order, none twice the same.
fn reads_answered(
    feeder: &mut Feeder,
    inbound: &Receiver<Inbound>,
    failure: impl Fn() -> Option<SpillReadFailure>,
) -> Vec<Reserve> {
    let mut reads = Vec::new();
    for _ in 0..10_000 {
        worker_done(&feeder.packer);
        let Ok(mut message) = inbound.try_recv() else {
            let mut records: Vec<Reserve> = reads.iter().map(|&(record, _)| record).collect();
            records.dedup();
            return records;
        };
        if let Inbound::ReadFinished(result) = &mut message {
            let read = (result.request.job.reserve(), result.request.kind);
            assert!(!reads.contains(&read), "read again: {read:?}");
            reads.push(read);
            if let Some(failure) = failure() {
                result.data = Err(failure);
            }
        }
        assert!(feeder.receive(message) == Flow::On);
    }
    panic!("A never settled");
}

/// The inbox handed to A until the disk answers a read: that answer, kept
/// back.
fn read_kept_back(feeder: &mut Feeder, inbound: &Receiver<Inbound>) -> Inbound {
    for _ in 0..10_000 {
        worker_done(&feeder.packer);
        match inbound.try_recv().expect("the record's read") {
            message @ Inbound::ReadFinished(_) => return message,
            message => assert!(feeder.receive(message) == Flow::On),
        }
    }
    panic!("no read ended");
}

/// A thumb pressed on a frame only refreshed since it was drawn is dragged to
/// a row whose record is on the disk alone. Let go while that is read, it
/// still takes the view there; dragged on to a row in memory, it leaves the
/// late answer nothing to show.
#[test]
fn a_thumb_let_go_while_its_row_is_read_takes_the_view_there_and_one_dragged_on_does_not() {
    let rows = |line: u64| -> String {
        let rows: Vec<String> = (line..line + 5).map(|n| format!("line {n}")).collect();
        rows.join("\n")
    };
    for let_go in [true, false] {
        let dir = TemporaryDir::new();
        let packer = Arc::new(
            Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
        );
        let OnDisk {
            mut feeder,
            inbound,
            heard,
            ..
        } = on_disk_after(A, &packer, lines(0..256));
        let bottom = "line 5996\nline 5997\nline 5998\nline 5999";
        let _ = said(&heard);
        // A click on it moves nothing: the frame on screen is made again.
        feeder.handle(on_shown_bar(Action::Down, 20.0));
        feeder.handle(on_shown_bar(Action::Up, 20.0));
        assert_eq!(frames(&said(&heard)), [bottom, bottom]);

        // From the end of its 5 points of way to a tenth of it: row 600 of
        // the 5996 above the bottom's, in the record of line 512.
        feeder.handle(on_shown_bar(Action::Down, 20.0));
        feeder.handle(on_shown_bar(Action::Move, 15.5));
        let late = read_kept_back(&mut feeder, &inbound);
        assert!(feeder.counted.is_none(), "the row is read, not the height");
        let shown = frames(&said(&heard));
        assert!(shown.iter().all(|shown| shown == bottom), "{shown:?}");

        let before = if let_go {
            feeder.handle(on_shown_bar(Action::Up, 15.5));
            bottom.to_string()
        } else {
            // A hundredth of the way back from its end, in the open block.
            feeder.handle(on_shown_bar(Action::Move, 19.95));
            settled(&mut feeder, &inbound, |_| ());
            assert_eq!(frames(&said(&heard)).last(), Some(&rows(5_936)));
            rows(5_936)
        };
        assert!(feeder.receive(late) == Flow::On);
        settled(&mut feeder, &inbound, |_| ());
        let mut after = frames(&said(&heard));
        if let_go {
            assert_eq!(after.last(), Some(&rows(600)), "and it stays there");
        }
        after.retain(|shown| *shown != before);
        after.dedup();
        let expected = if let_go { vec![rows(600)] } else { Vec::new() };
        assert_eq!(after, expected, "let go: {let_go}");
        assert_eq!(feeder.views.wanted(VIEW), None, "let go: {let_go}");
        assert!(feeder.counted.is_none(), "let go: {let_go}");
    }
}

/// `answer`, a read's, come to `failure`.
fn failed(mut answer: Inbound, failure: SpillReadFailure) -> Inbound {
    let Inbound::ReadFinished(result) = &mut answer else {
        panic!("a read's answer");
    };
    result.data = Err(failure);
    answer
}

/// A terminal shown at the bottom, its thumb dragged from a row whose line's
/// record, on the disk alone, tells where its rows break: the count waits for
/// that read.
fn height_on_disk(packer: &Arc<Packer>) -> OnDisk {
    let oldest = format!("界{:028}", 0) + &"\r\n".repeat(256);
    let mut terminal = on_disk_after(A, packer, oldest.into_bytes());
    let position = views::Position::Pinned {
        top: RowId {
            line: LineNo(0),
            sub: 1,
        },
        cell: Some(20),
        into: 0.0,
        wipes: 0,
        revealed: false,
    };
    terminal.feeder.handle(grabbed(10.0, 0.1, position));
    terminal.feeder.handle(on_bar(Action::Move, 10.1, None));
    terminal
}

/// What A's feeder handed out since of places its view was not taken to and
/// of frames that cannot be read.
fn unread_told(outs: &Receiver<Out>) -> Vec<Out> {
    let of_reads = |out: &Out| matches!(out, Out::Unreached { .. } | Out::Unreadable { .. });
    outs.try_iter().filter(of_reads).collect()
}

/// The height a thumb waits for takes a record that cannot be read: the page
/// is told once that the view was not taken there, and the view is shown
/// where it stood. Of a read the closed history gave up, or one the thumb
/// left since, it is told nothing.
#[test]
fn a_jump_whose_read_failed_is_told_to_the_page_once_and_one_given_up_is_not() {
    for (fails, left) in [(true, false), (false, false), (true, true)] {
        let case = format!("failed: {fails}, left: {left}");
        let dir = TemporaryDir::new();
        let packer = Arc::new(
            Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
        );
        let OnDisk {
            mut feeder,
            inbound,
            outs,
            heard,
        } = height_on_disk(&packer);
        let failure = if fails {
            SpillReadFailure::Panicked
        } else {
            SpillReadFailure::Error(io::Error::from(io::ErrorKind::NotConnected).into())
        };
        let answer = failed(read_kept_back(&mut feeder, &inbound), failure);
        if left {
            // To the end of its track, which takes no height.
            feeder.handle(on_bar(Action::Move, 500.0, None));
        }
        let _ = said(&heard);
        assert!(feeder.receive(answer) == Flow::On);
        settled(&mut feeder, &inbound, |message| {
            assert!(!matches!(message, Inbound::ReadStarted(_)), "{case}: read again");
        });
        let told = unread_told(&outs);
        if fails && !left {
            assert_eq!(told, [Out::Unreached { view: VIEW }], "{case}");
        } else {
            assert!(told.is_empty(), "{case}: {told:?}");
        }
        assert_eq!(feeder.views.wanted(VIEW), None, "{case}");
        assert!(feeder.counted.is_none(), "{case}");
        let shown = frames(&said(&heard));
        let bottom = "line 5996\nline 5997\nline 5998\nline 5999";
        let expected = if left { vec![] } else { vec![bottom] };
        assert_eq!(shown, expected, "{case}");
    }
}

/// The height is counted, and the row chosen by it cannot be read: the page is
/// told that of the frame, through the output after it too, and not that the
/// view was not taken there as well.
#[test]
fn a_row_chosen_and_not_read_is_told_to_the_page_as_its_frame_alone() {
    let dir = TemporaryDir::new();
    let packer = Arc::new(
        Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
    );
    let OnDisk {
        mut feeder,
        inbound,
        outs,
        ..
    } = on_disk_after(A, &packer, lines(0..256));
    // From the end of its way to a tenth of it, in the record of line 512.
    feeder.handle(on_shown_bar(Action::Down, 20.0));
    feeder.handle(on_shown_bar(Action::Move, 15.5));
    let answer = read_kept_back(&mut feeder, &inbound);
    assert!(feeder.counted.is_none(), "the row is read, not the height");
    let answer = failed(answer, SpillReadFailure::Panicked);
    assert!(feeder.receive(answer) == Flow::On);
    settled(&mut feeder, &inbound, |_| ());
    feeder.handle(printed(b"more".to_vec()));
    settled(&mut feeder, &inbound, |_| ());
    let told = Out::Unreadable {
        view: VIEW,
        unreadable: true,
    };
    assert_eq!(unread_told(&outs), [told]);
}

/// A count waits for the record of the row a thumb is dragged from. One read
/// that failed and one that brought nothing end the wait and show the view
/// where it stood the same way, but are told apart.
#[test]
fn a_jump_whose_record_brings_nothing_is_told_from_one_whose_read_failed() {
    for fails in [false, true] {
        let dir = TemporaryDir::new();
        let packer = Arc::new(
            Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
        );
        let OnDisk {
            mut feeder,
            inbound,
            heard,
            ..
        } = height_on_disk(&packer);
        // The disk's own answer is kept back.
        let late = read_kept_back(&mut feeder, &inbound);
        let _ = said(&heard);
        feeder.handle(printed(b"last".to_vec()));
        assert!(frames(&said(&heard)).is_empty(), "the frame from before stays");

        let attempt = feeder.reads.attempt().expect("the read").id;
        let outcome = match fails {
            true => reads::Outcome::Failed,
            false => reads::Outcome::Cancelled,
        };
        let mut queue = VecDeque::new();
        feeder.queue_read(reads::Event::Finished { attempt, outcome }, &mut queue);
        let told: Vec<bool> = queue
            .iter()
            .filter_map(|step| match step {
                Step::Jumps(jumps::Event::Failed { .. }) => Some(true),
                Step::Jumps(jumps::Event::Dropped { .. }) => Some(false),
                _ => None,
            })
            .collect();
        assert_eq!(told, [fails]);

        assert!(feeder.run_steps(queue) == Flow::On);
        assert_eq!(feeder.views.wanted(VIEW), None, "failed: {fails}");
        assert!(feeder.counted.is_none(), "failed: {fails}");
        let shown = frames(&said(&heard));
        let bottom = "line 5996\nline 5997\nline 5998\nline 5999\nlast";
        assert_eq!(shown, [bottom], "failed: {fails}");

        // Not read again, and the late answer is no one's.
        assert!(feeder.receive(late) == Flow::On);
        settled(&mut feeder, &inbound, |message| {
            assert!(!matches!(message, Inbound::ReadStarted(_)), "read again");
        });
        assert!(frames(&said(&heard)).is_empty(), "shown once");
    }
}

/// The record a count waits for leaves the history before the disk answers:
/// the count ends without it, and the view goes where the thumb is by the
/// lines still held.
#[test]
fn a_jump_whose_record_leaves_while_it_is_read_takes_the_view_there() {
    let dir = TemporaryDir::new();
    let packer = Arc::new(
        Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
    );
    let mut terminal = height_on_disk(&packer);
    let late = read_kept_back(&mut terminal.feeder, &terminal.inbound);
    terminal.feeder.handle(printed(lines(6_000..11_000)));
    assert_eq!(terminal.first(), LineNo(996), "the record of line 0 left whole");
    assert!(terminal.feeder.views.wanted(VIEW).is_some(), "it waits on");
    let _ = said(&terminal.heard);

    assert!(terminal.feeder.receive(late) == Flow::On);
    settled(&mut terminal.feeder, &terminal.inbound, |_| ());
    // The row it was dragged from left too, so the way starts at the oldest.
    // A twenty-fifth of the rest is 200 of the 5000 rows from there to the
    // bottom as the count began.
    let shown = frames(&said(&terminal.heard)).pop();
    let there = "line 1196\nline 1197\nline 1198\nline 1199\nline 1200";
    assert_eq!(shown.as_deref(), Some(there));
    assert_eq!(terminal.feeder.views.wanted(VIEW), None, "it waits no more");
    assert!(terminal.feeder.counted.is_none(), "all is counted");
    assert!(unread_told(&terminal.outs).is_empty(), "nothing failed");
}

/// A rectangle's anchor is on the second row of a line whose record is on the
/// disk alone, far above the frame, and Shift+click brings the rectangle into
/// the frame, where the view stands: the frame on screen cannot be refreshed,
/// as the row is not known without the record.
#[test]
fn a_shift_click_whose_rectangle_starts_in_a_record_on_the_disk_is_shown_after_one_read() {
    for refused in [false, true] {
        let dir = TemporaryDir::new();
        let packer = Arc::new(
            Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
        );
        let OnDisk {
            mut feeder,
            inbound,
            heard,
            ..
        } = anchored_on_disk(&packer, true);

        feeder.handle(pointed(Action::Down, SHIFT, 5_998, 3));
        assert!(selections(&heard).is_empty(), "the corner's record is read first");
        let failure = || refused.then_some(SpillReadFailure::Panicked);
        let reads = reads_answered(&mut feeder, &inbound, failure);
        assert_eq!(reads.len(), 1, "refused: {refused}");
        // Its anchor stands in column 5 of its row.
        let covered = |rows: std::ops::Range<u16>, col| match refused {
            true => Vec::new(),
            false => rows.map(|row| (row, col, 5)).collect(),
        };
        assert_eq!(selections(&heard), [covered(0..3, 3)], "refused: {refused}");

        // The next one is shown at once, and reads nothing.
        feeder.handle(pointed(Action::Down, SHIFT, 5_997, 2));
        assert_eq!(selections(&heard), [covered(0..2, 2)], "refused: {refused}");
        settled(&mut feeder, &inbound, |message| {
            assert!(!matches!(message, Inbound::ReadStarted(_)), "no other read");
        });
    }
}

/// The same where the line's length tells the anchor's row: the frame on
/// screen is refreshed at once, though the record is on the disk alone.
#[test]
fn a_shift_click_whose_rectangle_starts_in_a_line_of_plain_cells_is_shown_with_no_read() {
    let dir = TemporaryDir::new();
    let packer = Arc::new(
        Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
    );
    let OnDisk {
        mut feeder,
        inbound,
        heard,
        ..
    } = anchored_on_disk(&packer, false);

    feeder.handle(pointed(Action::Down, SHIFT, 5_998, 3));
    let covered: Vec<_> = (0..3).map(|row| (row, 3, 5)).collect();
    assert_eq!(selections(&heard), [covered]);
    settled(&mut feeder, &inbound, |message| {
        assert!(!matches!(message, Inbound::ReadStarted(_)), "no read");
    });
}

/// The view goes to the history's top, whose record is on the disk, and while
/// its rows are read a Shift+click selects over the frame still on screen.
#[test]
fn a_shift_click_while_rows_are_read_is_shown_once_as_the_read_is_refused() {
    let dir = TemporaryDir::new();
    let packer = Arc::new(
        Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
    );
    let OnDisk {
        mut feeder,
        inbound,
        heard,
        ..
    } = anchored_on_disk(&packer, true);
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: 1_000_000.0,
        at: Duration::ZERO,
    }));
    feeder.handle(pointed(Action::Down, SHIFT, 5_998, 3));
    assert!(frames(&said(&heard)).is_empty(), "its rows are read first");

    // Another search meanwhile, its tints not on screen: a corner missed then
    // asks for nothing. Told to the views alone, for this one step.
    let find = views::Event::Search {
        view: VIEW,
        search: Search::Find {
            query: "line".into(),
            options: SearchOptions {
                match_case: false,
                regex: false,
                whole_word: false,
            },
            offered: false,
            asked: 1,
        },
    };
    let found = views::update(&feeder.views, find).state.expect("a search");
    assert!(found.shows_other_tints(VIEW));
    let missed = views::update(&found, views::Event::Unrefreshed { view: VIEW });
    assert!(missed.state.is_none(), "it waits as it did");
    assert!(missed.effects.is_empty(), "{:?}", missed.effects);

    let failure = || Some(SpillReadFailure::Panicked);
    let reads = reads_answered(&mut feeder, &inbound, failure);
    assert_eq!(reads.len(), 1, "no other read");
    let shown = frames(&said(&heard));
    let bottom = "line 5996\nline 5997\nline 5998\nline 5999";
    assert_eq!(shown, [bottom], "the frame it had, once");
}

impl OnDisk {
    /// Its oldest record held, on the disk alone.
    fn oldest(&mut self) -> Reserve {
        let first = self.first();
        let screen = self.feeder.screen.as_mut().expect("the screen");
        match screen.try_scan(first, Toward::Newer, |_, _| ControlFlow::Break(())) {
            ControlFlow::Break(ScanStop::Need { need, .. }) => need.reserve,
            other => panic!("the first line needs its record read, not {other:?}"),
        }
    }

    /// The history cut in its second record, the first gone: the text of its
    /// first rows now.
    fn cut_in_the_second(&mut self) -> String {
        self.feeder.handle(Inbound::HistoryLimit(5_620));
        let first = self.first();
        assert!(LineNo(256) < first && first < LineNo(512), "cut at {first:?}");
        let rows: Vec<String> = (first.0..first.0 + 5).map(|n| format!("line {n}")).collect();
        rows.join("\n")
    }
}

/// A view goes to the history's top, and its record leaves the history while
/// it is read: before the answer comes, or after the read was cancelled with
/// the record still held. A read that failed is the last one all the same.
#[test]
fn a_view_whose_awaited_record_left_reads_the_oldest_one_held_and_shows_it() {
    let cancelled = || io::Error::from(io::ErrorKind::NotConnected);
    for (answered, fails) in [(false, false), (true, false), (true, true)] {
        let dir = TemporaryDir::new();
        let packer = Arc::new(
            Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"),
        );
        let mut terminal = on_disk_after(A, &packer, lines(0..256));
        let gone = terminal.oldest();
        terminal.feeder.handle(Inbound::View(views::Event::Scrolled {
            view: VIEW,
            by: 1_000_000.0,
            at: Duration::ZERO,
        }));
        if answered {
            let failure = || match fails {
                true => Some(SpillReadFailure::Panicked),
                false => Some(SpillReadFailure::Error(cancelled().into())),
            };
            let reads = reads_answered(&mut terminal.feeder, &terminal.inbound, failure);
            assert_eq!(reads, [gone]);
            // Output while the record is still held.
            terminal.feeder.handle(printed(b"more".to_vec()));
            let reads = reads_answered(&mut terminal.feeder, &terminal.inbound, || None);
            assert!(reads.is_empty(), "nothing read while it is held: {reads:?}");
        }
        let _ = said(&terminal.heard);

        // Not answered: its answer waits in the inbox behind the cut.
        worker_done(&packer);
        let top = terminal.cut_in_the_second();
        let second = terminal.oldest();
        assert_ne!(second, gone);
        let reads = reads_answered(&mut terminal.feeder, &terminal.inbound, || None);
        let shown = frames(&said(&terminal.heard));
        let case = format!("answered: {answered}, failed: {fails}");
        if fails {
            assert!(reads.is_empty(), "{case}: {reads:?}");
            assert!(!shown.contains(&top), "{case}");
            continue;
        }
        let before = (!answered).then_some(gone);
        let expected: Vec<Reserve> = before.into_iter().chain([second]).collect();
        assert_eq!(reads, expected, "{case}");
        assert_eq!(shown, [top], "{case}");
    }
}

/// The terminal's timers stepped, each at its time, until the open update's
/// ends it.
fn update_times_out(feeder: &mut Feeder) {
    let open = |feeder: &Feeder| {
        let screen = feeder.screen.as_ref().expect("the screen");
        screen.modes().synchronized_output
    };
    assert!(open(feeder), "the update is open");
    while open(feeder) {
        let at = feeder.timers.next().expect("the update's timeout");
        let passed = feeder.timers.due(at).expect("it passes at its time");
        feeder.handle(Inbound::Event(passed));
    }
}

/// A view goes to the history's top, and the disk answers with its record
/// while an update that wiped the history is open: whether the record is in
/// it still is not known, so the view is told nothing and waits on. The
/// update's end by its timeout, with no output, is all it goes on by: the
/// record printed again is read anew and shown, one that is not is given up,
/// and one the view left meanwhile is not read.
#[test]
fn a_record_read_in_an_open_update_is_answered_for_once_the_update_ends() {
    let rows = |numbers: std::ops::Range<usize>| -> String {
        let rows: Vec<String> = numbers.map(|n| format!("line {n}")).collect();
        rows.join("\n")
    };
    for (case, printed_from, left, shown) in [
        ("printed again", 0, false, rows(0..5)),
        ("not printed again", 6_000, false, rows(6_000..6_005)),
        ("left by the view", 0, true, rows(5_996..6_000)),
    ] {
        let dir = TemporaryDir::new();
        let packer =
            Arc::new(Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"));
        let mut terminal = on_disk_after(A, &packer, lines(0..256));
        let record = terminal.oldest();
        let OnDisk {
            mut feeder,
            inbound,
            heard,
            ..
        } = terminal;
        let scrolled = |by| {
            Inbound::View(views::Event::Scrolled {
                view: VIEW,
                by,
                at: Duration::ZERO,
            })
        };
        feeder.handle(scrolled(1_000_000.0));
        let answer = read_kept_back(&mut feeder, &inbound);
        let source = reads::Source::Frame(VIEW);
        let asked = feeder.reads.need(source);
        assert_eq!(asked.map(|need| need.reserve), Some(record), "{case}");
        let _ = said(&heard);

        feeder.handle(printed(reprinting(printed_from)));
        assert!(feeder.receive(answer) == Flow::On);
        assert_eq!(feeder.reads.attempt(), None, "{case}: that read is over");
        assert_eq!(feeder.reads.need(source), asked, "{case}: it waits on");
        if left {
            feeder.handle(scrolled(-1_000_000.0));
            assert_eq!(feeder.reads.need(source), None, "{case}");
        }
        let held = frames(&said(&heard));
        assert!(held.is_empty(), "{case}: {held:?}");

        update_times_out(&mut feeder);
        let again = asked.filter(|_| printed_from == 0 && !left);
        assert_eq!(feeder.reads.need(source), again, "{case}");
        let reads = reads_answered(&mut feeder, &inbound, || None);
        let expected: Vec<Reserve> = again.map(|need| need.reserve).into_iter().collect();
        assert_eq!(reads, expected, "{case}");
        assert_eq!(feeder.reads.need(source), None, "{case}: answered");
        assert_eq!(frames(&said(&heard)), [shown], "{case}: shown once");
    }
}

/// `view` scrolled `by` points, up when positive.
fn scrolled_by(view: ViewId, by: f64) -> Inbound {
    Inbound::View(views::Event::Scrolled {
        view,
        by,
        at: Duration::ZERO,
    })
}

/// A view asks for the record at the history's top and goes back down while
/// that read waits for the budget, not woken yet or woken with its wake still
/// to be handled. Nothing else is to be read, so the request leaves the queue:
/// another terminal's job too large to pass beside it is let in, and the wake
/// that comes all the same reads nothing.
#[test]
fn a_read_no_view_needs_any_more_gives_up_its_place_in_the_budget_and_never_starts() {
    for woken_first in [false, true] {
        let case = format!("woken first: {woken_first}");
        let dir = TemporaryDir::new();
        let packer =
            Arc::new(Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"));
        let OnDisk {
            mut feeder,
            inbound,
            ..
        } = on_disk_after(A, &packer, lines(0..256));
        let (wake, woken) = mpsc::channel();
        packer.register(PACKER_OF_ALL, move |kind| wake.send(kind).is_ok());
        let mut held = slots_taken(&packer);
        feeder.handle(scrolled_by(VIEW, 1_000_000.0));
        settled(&mut feeder, &inbound, |_| ());
        assert_eq!(feeder.reads.needs().count(), 1, "{case}: one need");
        assert_eq!(feeder.reads.attempt(), None, "{case}: not read yet");
        assert!(packer.is_waiting(feeder.sender, Kind::Read), "{case}");

        if woken_first {
            held.clear();
        }
        let large = || {
            packer.reserve(
                PACKER_OF_ALL,
                Kind::Packing,
                MAX_RESERVED_BYTES + 1,
                WaitPriority::Background,
            )
        };
        assert!(large().is_none(), "{case}: it waits behind A's read");
        assert!(woken.try_recv().is_err(), "{case}");

        feeder.handle(scrolled_by(VIEW, -1_000_000.0));
        assert_eq!(feeder.reads.needs().count(), 0, "{case}: nothing to read");
        assert!(!packer.is_waiting(feeder.sender, Kind::Read), "{case}");
        held.clear();
        assert_eq!(woken.try_recv(), Ok(Kind::Packing), "{case}");
        let granted = large();
        assert!(granted.is_some(), "{case}: no share is kept for A");
        drop(granted);

        let mut nudged = false;
        settled(&mut feeder, &inbound, |message| {
            nudged |= matches!(message, Inbound::Ahead);
            let read = matches!(message, Inbound::ReadStarted(_) | Inbound::ReadFinished(_));
            assert!(!read, "{case}: a record read for no view");
        });
        assert!(nudged || !woken_first, "{case}: A's wake is handled");
        assert_eq!(feeder.reads.attempt(), None, "{case}");
        assert!(!packer.is_waiting(feeder.sender, Kind::Read), "{case}");
    }
}

/// Two views wait for the budget to read a record each, and the first one's
/// leaves the history just as there is room. The other's read goes out in that
/// same step, A's wake not handled yet, and the first view, told its record is
/// gone, reads the oldest one held after it.
#[test]
fn a_record_gone_while_its_read_waits_for_the_budget_lets_the_next_one_be_read_at_once() {
    const SECOND: ViewId = ViewId(2);
    let dir = TemporaryDir::new();
    let packer =
        Arc::new(Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"));
    let mut terminal = on_disk_after(A, &packer, lines(0..256));
    let gone = terminal.oldest();
    let OnDisk {
        feeder, inbound, ..
    } = &mut terminal;
    laid(feeder, &[listed(A)[0], view(A, GRID).as_view(SECOND.0)]);
    let held = slots_taken(&packer);
    feeder.handle(scrolled_by(VIEW, 1_000_000.0));
    // From line 5996, at the top at the bottom, to line 600.
    feeder.handle(scrolled_by(SECOND, (5_996.0 - 600.0) * 5.0));
    settled(feeder, inbound, |_| ());
    let record = |view| {
        let need = feeder.reads.need(reads::Source::Frame(view));
        need.expect("the view waits for a record").reserve
    };
    let next = record(SECOND);
    assert_eq!(record(VIEW), gone);
    assert_ne!(next, gone, "each view its own");
    assert_eq!(feeder.reads.attempt(), None, "neither read yet");
    assert!(packer.is_waiting(feeder.sender, Kind::Read));
    let _ = said(&terminal.heard);

    drop(held);
    let top = terminal.cut_in_the_second();
    let feeder = &terminal.feeder;
    let read = feeder.reads.attempt().map(|attempt| attempt.reserve);
    assert_eq!(read, Some(next), "the next read is out");
    assert!(!packer.is_waiting(feeder.sender, Kind::Read), "none waits");

    let oldest = terminal.oldest();
    let reads = reads_answered(&mut terminal.feeder, &terminal.inbound, || None);
    assert_eq!(reads, [next, oldest]);
    let second = "line 600\nline 601\nline 602\nline 603\nline 604";
    assert_eq!(frames(&said(&terminal.heard)), [second, top.as_str()]);
}

/// A view narrower than the terminal goes down from the history's first line,
/// and each record on its way is read to tell how many rows its lines take.
/// The line it left goes from the history while the last one is read. On the
/// same screen the view goes on from where it stopped, to the line it went
/// for. Once the terminal has another width, it does not, though the view is
/// as wide as it was and asks for the same record: it goes the whole way anew,
/// from the oldest line held, as its own is gone.
#[test]
fn a_way_down_read_in_parts_goes_on_from_the_last_one_until_the_terminal_s_width_changes() {
    const SECOND: ViewId = ViewId(2);
    const SOURCE: reads::Source = reads::Source::Frame(SECOND);
    let at = |cols| Grid { cols, ..GRID };
    let both = |first, second| {
        [
            view(A, at(first)).as_view(VIEW.0),
            view(A, at(second)).as_view(SECOND.0),
        ]
    };
    for resized in [false, true] {
        let case = format!("the terminal's width changed: {resized}");
        let dir = TemporaryDir::new();
        let packer =
            Arc::new(Packer::start_with_history(Some(dir.0.clone())).expect("the packer's thread"));
        let mut terminal = on_disk_after(A, &packer, lines(0..256));
        let OnDisk {
            feeder, inbound, ..
        } = &mut terminal;
        // Up at the terminal's width, at which the records' heights are known.
        laid(feeder, &both(GRID.cols, GRID.cols));
        feeder.handle(scrolled_by(SECOND, 1_000_000.0));
        settled(feeder, inbound, |_| ());
        laid(feeder, &both(GRID.cols, 6));
        settled(feeder, inbound, |_| ());

        // At 6 columns lines 0 to 9 take a row each, and those on to 999 two:
        // line 600 is 1190 rows down.
        feeder.handle(scrolled_by(SECOND, -1_190.0 * 5.0));
        let read = |answer: &Inbound| match answer {
            Inbound::ReadFinished(result) => result.request.job.descriptor().base,
            _ => panic!("a read's answer"),
        };
        let passed = read_kept_back(feeder, inbound);
        assert_eq!(read(&passed), 256, "{case}: the record on its way");
        assert!(feeder.receive(passed) == Flow::On);
        let last = read_kept_back(feeder, inbound);
        assert_eq!(read(&last), 512, "{case}: the record it goes to");
        let asked = feeder.reads.need(SOURCE);
        let revision = feeder.views.revision();

        terminal.cut_in_the_second();
        let feeder = &mut terminal.feeder;
        if resized {
            laid(feeder, &both(10, 6));
            size_settles(feeder);
        }
        assert_eq!(feeder.views.revision() != revision, resized, "{case}");
        assert!(asked.is_some(), "{case}");
        assert_eq!(feeder.reads.need(SOURCE), asked, "{case}: asked for still");
        let _ = said(&terminal.heard);

        assert!(feeder.receive(last) == Flow::On);
        reads_answered(feeder, &terminal.inbound, || None);
        let top = if resized {
            // Each line on its way takes two rows.
            terminal.first().0 + 1_190 / 2
        } else {
            600
        };
        let rows: Vec<String> = (top..top + 3)
            .flat_map(|line| [format!("line {}", line / 100), format!("{:02}", line % 100)])
            .take(5)
            .collect();
        let shown = frames(&said(&terminal.heard));
        assert_eq!(shown.last(), Some(&rows.join("\n")), "{case}");
    }
}

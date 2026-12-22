//! A write's answer taken in the middle of an output: what goes out before
//! the rest is read, what waits until it is, and what stays where it was.
//! Each output is handled with no reply taken ahead of it, so the answer
//! waits as one that came while its first slice was read.

use super::super::between::SLICE;
use super::*;

/// Output read in two slices, from line `from` on, `end` its last bytes: the
/// answer is looked for once, between them.
fn two_slices(from: usize, end: &str) -> Vec<u8> {
    let mut bytes = lines(from..from + 2_000);
    bytes.extend(end.as_bytes());
    assert!((SLICE + 1..=2 * SLICE).contains(&bytes.len()), "two slices");
    bytes
}

/// The next write is out before the output is read: it is taken by the
/// protected tail the history had in the middle of it, neither the one before
/// nor the one after. The output is shown once all the same, whole.
#[test]
fn a_record_written_starts_the_next_write_in_the_middle_of_the_output() {
    let (waiting, oldest) = oldest_written(history_packed());
    let WriteWaiting {
        _dir,
        mut feeder,
        _heard: heard,
        ..
    } = waiting;
    feeder.between = true;
    let before = protected(&feeder);
    let _ = said(&heard);
    assert!(feeder.handle(printed(two_slices(6_000, ""))) == Flow::On);
    let after = protected(&feeder);

    let Phase::Active { attempt, tail } = feeder.spilling.phase() else {
        panic!("the next write out, not {:?}", feeder.spilling.phase());
    };
    assert_ne!(attempt, oldest, "a new attempt");
    assert_ne!(tail, before, "after the first slice was read");
    assert_ne!(tail, after, "before the last one was");
    let screen = feeder.screen.as_ref().expect("the screen");
    assert_eq!(
        screen
            .held_records()
            .records
            .first()
            .map(|record| record.first),
        Some(LineNo(0)),
        "the oldest block's record accepted"
    );
    let frames = frames(&said(&heard));
    assert_eq!(frames.len(), 1, "shown once: {frames:?}");
    assert!(frames[0].contains("line 7999"), "whole: {frames:?}");
}

/// A turn that cuts the history in the middle of the output shows nothing
/// there: as the title that ends the output is told, the view still has the
/// frame from before it, and the page has not heard of the lines lost. Both
/// come after.
#[test]
fn a_cut_in_the_middle_of_the_output_is_shown_once_it_is_read() {
    // The view stands on the oldest block, so that body, once written, cannot
    // be let go of; over the last limit, the overload overdue, the history is
    // cut instead.
    let mut waiting = history_packed();
    let feeder = &mut waiting.feeder;
    feeder.handle(Inbound::View(views::Event::Scrolled {
        view: VIEW,
        by: 1_000_000.0,
        at: Duration::ZERO,
    }));
    // About 32 MiB, over the last limit of 24 MiB.
    noise_held(feeder, 128);
    let (waiting, _) = oldest_written(waiting);
    let WriteWaiting {
        _dir,
        mut feeder,
        _heard,
        ..
    } = waiting;
    while let Some(at) = feeder.window.timers.next() {
        let passed = feeder.window.timers.due(at).expect("it passes at its time");
        feeder.step_overload(passed);
    }
    let first = |feeder: &Feeder| feeder.screen.as_ref().expect("the screen").view().first();
    assert_eq!(first(&feeder), LineNo(0), "nothing cut yet");
    // What the view shows as each of these words is handed out.
    let (told, outs) = mpsc::channel();
    let shown = Arc::clone(&feeder.shown);
    let on_screen = move || {
        let drawn = shown.drawn(A, VIEW).expect("the view's frame");
        text(&drawn.frame)
    };
    let before = on_screen();
    assert!(
        before.starts_with("line 0\n"),
        "on the oldest line: {before}"
    );
    let seen = on_screen.clone();
    feeder.out = Arc::new(move |_, out| {
        if matches!(out, Out::Fact(_) | Out::HistoryLost { .. }) {
            let _ = told.send((out, seen()));
        }
    });

    feeder.between = true;
    let output = two_slices(30_000, "\x1b]2;the end\x07");
    assert!(feeder.handle(printed(output)) == Flow::On);
    assert!(first(&feeder) > LineNo(0), "the history cut");
    let told: Vec<_> = outs.try_iter().collect();
    let [(Out::Fact(_), at_the_end), (Out::HistoryLost { lost: true }, _)] = &told[..] else {
        panic!("the output's last word, then the lines lost, not {told:?}");
    };
    assert_eq!(
        *at_the_end, before,
        "nothing shown before the output was read"
    );
    assert_ne!(on_screen(), before, "the cut shown after it");
}

/// The answer taken leaves a packed block and a wake, which came before and
/// after it, in their order, and the one nudge they wait behind.
#[test]
fn a_write_s_answer_taken_leaves_the_other_replies_in_their_order() {
    let (mut feeder, inbound, _) = feeder();
    feeder.handle(printed(lines(0..600)));
    replies(&mut feeder, &inbound);
    let (job, reservation) = write_taken(&mut feeder);
    let reserve = job.reserve();
    let receipt = prepare_spill(&job).expect("the record prepares").confirm();
    // One more block closes and is packed: its reply comes first.
    feeder.handle(printed(lines(600..800)));
    worker_done(&feeder.packer);
    assert!(feeder.ahead.send(Inbound::SpillWritten(SpillWriteResult {
        sender: feeder.sender,
        job,
        outcome: SpillWriteOutcome::Written(receipt),
        reservation,
    })));
    assert!(feeder.ahead.send(Inbound::Wake(Kind::Write)));

    let taken = feeder.ahead.take_written().expect("the write's answer");
    assert_eq!(taken.job.reserve(), reserve);
    assert!(feeder.ahead.take_written().is_none(), "the only one");
    assert!(feeder.ahead.send(Inbound::Wake(Kind::Read)));
    let nudges = inbound
        .try_iter()
        .filter(|message| matches!(message, Inbound::Ahead))
        .count();
    assert_eq!(nudges, 1, "the nudge sent before stands for them all");
    let mut left = Vec::new();
    feeder.ahead.take(&mut left, true);
    assert!(
        matches!(
            left[..],
            [
                Inbound::Packed(_),
                Inbound::Wake(Kind::Write),
                Inbound::Wake(Kind::Read)
            ]
        ),
        "the block packed, then the wakes"
    );
}

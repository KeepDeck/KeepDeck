//! A write's answer taken in the middle of an output: what goes out before
//! the rest is read, what waits until it is, and what stays where it was; and
//! that an output read in slices tells and shows what one read whole does.
//! Each output is handled with no reply taken ahead of it, so the answer
//! waits as one that came while its first slice was read.

use std::sync::atomic::Ordering;

use keepdeck_vt::Fact;

use super::super::between::{looked_for, SLICE};
use super::*;
use crate::infrastructure::terminals::tests::{Pty, DA1};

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
    assert!(feeder.handle(printed(two_slices(PACKED, ""))) == Flow::On);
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
    assert!(
        frames[0].contains(&format!("line {}", PACKED + 1_999)),
        "whole: {frames:?}"
    );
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

/// `bytes` filled up to `to` with rows of 18 digits, each its own, and what
/// is left with dots on a row of their own.
fn fill(bytes: &mut Vec<u8>, to: usize) {
    const ROW: usize = 20;
    while bytes.len() + ROW <= to {
        let row = format!("\r\n{:018}", bytes.len());
        bytes.extend(row.as_bytes());
    }
    let left = to.checked_sub(bytes.len()).expect("not filled past it");
    bytes.extend(b"\r\n.................".iter().take(left));
}

/// What A told and showed of one output, in order, what it put on the
/// clipboard, and the lines the output left, with A as it is after.
struct Read {
    waiting: WriteWaiting,
    oldest: AttemptId,
    said: Vec<Said>,
    copied: Vec<String>,
    lines: Vec<String>,
}

/// `output` read in slices or whole, by an A whose oldest body is written, the
/// answer waiting ahead of it.
fn read(output: &[u8], between: bool) -> Read {
    let (mut waiting, oldest) = oldest_written(history_packed());
    let feeder = &mut waiting.feeder;
    let (tell, heard) = mpsc::channel();
    let line = Line::to(tell);
    let copied = Arc::new(Pasteboard::default());
    feeder.pty = Box::new(Pty::on(A, line.clone()));
    feeder.clipboard = Arc::new(OrderedClipboard::over(copied.clone()));
    feeder.shown.attach(Arc::new(Recorder::on(line.clone())));
    feeder.out = Arc::new(move |session, out| line.say(session, Said::Out(out)));
    feeder.between = between;
    assert!(feeder.handle(printed(output.to_vec())) == Flow::On);
    let screen = feeder.screen.as_mut().expect("the screen");
    let from = screen.view().first().max(LineNo(PACKED as u64));
    let mut lines = Vec::new();
    screen.scan(from, Toward::Newer, |_, line| {
        lines.push(line.text().to_string());
        ControlFlow::Continue(())
    });
    Read {
        said: said(&heard),
        copied: copied.texts(),
        lines,
        waiting,
        oldest,
    }
}

/// `output` read whole, then in slices: told, copied, kept and shown alike,
/// frame by frame, though only the second took the write's answer. What the
/// second came to.
fn read_alike(output: &[u8]) -> Read {
    let whole = read(output, false);
    let sliced = read(output, true);
    assert_eq!(sliced.said, whole.said, "told and shown in one order");
    assert_eq!(sliced.copied, whole.copied, "put on the clipboard");
    assert_eq!(sliced.lines, whole.lines, "the lines left");
    let answer = |read: &Read| read.waiting.feeder.ahead.take_written();
    assert!(
        answer(&whole).is_some(),
        "the answer waits for the output's end"
    );
    let phase = sliced.waiting.feeder.spilling.phase();
    let taken = !matches!(phase, Phase::Active { attempt, .. } if attempt == sliced.oldest);
    assert!(taken, "the answer taken in the middle");
    sliced
}

/// 64 KiB cut inside a character, a colour's sequence and a text for the
/// clipboard, with a title in all slices but the first: one answer to both
/// queries, the last title alone, both texts and one Frame, as when read
/// whole.
#[test]
fn an_output_cut_inside_what_it_says_is_told_and_shown_as_a_whole_one() {
    let mut output = Vec::new();
    for (cut, within, piece) in [
        (
            SLICE,
            1,
            "\u{20ac}uro\x1b]2;first\x07\x1b[c\x1b]7;file:///tmp\x07",
        ),
        // Never reset: the last rows, which are shown, have the colour.
        (
            2 * SLICE,
            5,
            "\x1b[38;5;196m\x1b]2;second\x07\x1b]52;c;YWdhaW4=\x07",
        ),
        (3 * SLICE, 10, "\x1b]52;c;Y29waWVk\x07"),
        (4 * SLICE, 12, "\x1b]2;last\x07\x1b[c"),
    ] {
        fill(&mut output, cut - within);
        output.extend(piece.as_bytes());
    }
    assert_eq!(output.len(), 64 * 1024, "the last piece ends it");

    let read = read_alike(&output);
    let (shown, told): (Vec<_>, Vec<_>) = read
        .said
        .into_iter()
        .filter(|said| !matches!(said, Said::Out(Out::Caret { .. })))
        .partition(|said| matches!(said, Said::Shown(_)));
    assert_eq!(shown.len(), 1, "one Frame");
    assert_eq!(
        told,
        [
            Said::Wrote([DA1, DA1].concat()),
            Said::Out(Out::Fact(Fact::Cwd("file:///tmp".into()))),
            Said::Out(Out::Fact(Fact::Title("last".into()))),
        ]
    );
    assert_eq!(read.copied, ["again", "copied"]);
    assert!(read.lines.iter().any(|line| line.ends_with("\u{20ac}uro")));
}

/// The answer is looked for after 16, 32 and 48 KiB, never at 64 KiB or past
/// it, where no output of a PTY goes on; what a bench's whole lines leave there
/// is read all the same.
#[test]
fn an_output_longer_than_a_pty_s_is_read_whole_with_no_answer_looked_for_past_it() {
    let cuts = (1..=5).map(|slices| slices * SLICE);
    let looked: Vec<_> = cuts.filter(|&read| looked_for(read)).collect();
    assert_eq!(looked, [16 * 1024, 32 * 1024, 48 * 1024]);
    assert!(looked_for(64 * 1024 - 1));

    let mut output = Vec::new();
    fill(&mut output, 4 * SLICE + 100);
    output.extend(b"\r\nthe end");
    let read = read_alike(&output);
    assert_eq!(read.lines.last().map(String::as_str), Some("the end"));
}

/// An update, a history wiped, and one wiped inside an update, each open over
/// the first cut: shown as when read whole, nothing of them in the middle, and
/// no write goes out on a history that is not settled.
#[test]
fn an_answer_taken_in_an_update_or_a_wiped_history_shows_nothing_and_writes_nothing() {
    const WIPE: &str = "\x1b[3J";
    for (opens, closes, frames) in [
        // What stood before the update, the update, and what came after.
        (OPEN.to_string(), CLOSE, 3),
        (WIPE.to_string(), "", 1),
        (format!("{OPEN}{WIPE}"), CLOSE, 3),
    ] {
        let mut output = Vec::new();
        fill(&mut output, 1_000);
        output.extend(opens.as_bytes());
        fill(&mut output, 3 * SLICE);
        output.extend(closes.as_bytes());
        fill(&mut output, 4 * SLICE);
        let read = read_alike(&output);
        let shown = |said: &&Said| matches!(said, Said::Shown(_));
        assert_eq!(read.said.iter().filter(shown).count(), frames, "{opens:?}");
        let phase = read.waiting.feeder.spilling.phase();
        assert_eq!(phase, Phase::Idle, "{opens:?}: no write out");
    }
}

/// The record whose answer is taken inside an update is kept, and the next
/// write goes out once the update is over.
#[test]
fn an_answer_taken_in_an_update_starts_the_next_write_after_it() {
    let mut output = OPEN.as_bytes().to_vec();
    fill(&mut output, 2 * SLICE);
    output.extend(CLOSE.as_bytes());
    let Read {
        waiting, oldest, ..
    } = read(&output, true);
    let WriteWaiting {
        _dir,
        mut feeder,
        inbound,
        ..
    } = waiting;
    let screen = feeder.screen.as_ref().expect("the screen");
    let first = screen
        .held_records()
        .records
        .first()
        .map(|record| record.first);
    assert_eq!(first, Some(LineNo(0)), "the oldest block's record accepted");
    assert_eq!(feeder.spilling.phase(), Phase::Idle, "no write out yet");
    handled(&mut feeder, &inbound);
    let Phase::Active { attempt, .. } = feeder.spilling.phase() else {
        panic!("the next write out, not {:?}", feeder.spilling.phase());
    };
    assert_ne!(attempt, oldest, "a new attempt");
}

/// Once the app closes, no answer is taken in the middle of the output, which
/// is read to its end; the answer goes with the feeder, its slot given back.
#[test]
fn an_answer_stays_where_it_waits_once_the_app_closes() {
    let (waiting, oldest) = oldest_written(history_packed());
    let WriteWaiting {
        _dir,
        mut feeder,
        packer,
        _heard: heard,
        ..
    } = waiting;
    feeder.between = true;
    feeder.closing.store(true, Ordering::Relaxed);
    let _ = said(&heard);
    assert!(feeder.handle(printed(two_slices(PACKED, ""))) == Flow::On);
    let Phase::Active { attempt, .. } = feeder.spilling.phase() else {
        panic!(
            "the oldest body's write out, not {:?}",
            feeder.spilling.phase()
        );
    };
    assert_eq!(attempt, oldest, "its answer not taken");
    let frames = frames(&said(&heard));
    let last = frames.last().expect("the output shown");
    assert!(
        last.contains(&format!("line {}", PACKED + 1_999)),
        "read to its end: {last}"
    );
    drop(feeder);
    worker_done(&packer);
    assert_eq!(
        free_slots(&packer),
        MAX_RESERVATIONS,
        "every slot given back"
    );
}

/// A panic after an answer was taken in the middle of the output takes the
/// screen down with the next write out: that one's slot comes back with its
/// answer, as the taken one's did.
#[test]
fn a_screen_fallen_after_an_answer_was_taken_keeps_no_slot() {
    let (waiting, oldest) = oldest_written(history_packed());
    let WriteWaiting {
        _dir,
        mut feeder,
        inbound,
        packer,
        ..
    } = waiting;
    feeder.between = true;
    feeder.out = Arc::new(|_, out| {
        assert!(
            !matches!(out, Out::Fact(_)),
            "the outlet fails, as this test asks"
        );
    });
    let output = two_slices(PACKED, "\x1b]2;the end\x07");
    assert!(feeder.guarded(|feeder| feeder.handle(printed(output))) == Flow::On);
    assert!(feeder.screen.is_none(), "fallen");
    let Phase::Active { attempt, .. } = feeder.spilling.phase() else {
        panic!("the next write out, not {:?}", feeder.spilling.phase());
    };
    assert_ne!(attempt, oldest, "the first one's answer was taken");
    settled(&mut feeder, &inbound, |_| ());
    assert_eq!(
        free_slots(&packer),
        MAX_RESERVATIONS,
        "every slot given back"
    );
}

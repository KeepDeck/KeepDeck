//! The packer on its own thread, packing a real emulator's history.

use std::ops::ControlFlow;
use std::sync::mpsc;
use std::time::Duration;

use keepdeck_vt::{Cell, Finished, LineNo, Palette, Setup, Toward, VtEmulator};

use super::*;
use crate::domain::packing::MAX_RESERVED_BYTES;
use crate::infrastructure::spill_file::tests::{emulator_with_packed_block, TemporaryDir};

/// How long a reply may take before the test gives up on it.
const REPLY: Duration = Duration::from_secs(10);

fn emulator() -> VtEmulator {
    VtEmulator::new(Setup {
        cols: 40,
        rows: 10,
        scrollback: 10_000,
        palette: Palette {
            foreground: [1, 2, 3],
            background: [4, 5, 6],
            cursor: [7, 8, 9],
            ansi: [[0; 3]; 16],
        },
        new_line_mode: false,
        cursor_blink: false,
    })
}

/// Lines `lines` in turning colours, wide text among them.
fn feed(em: &mut VtEmulator, lines: std::ops::Range<usize>) {
    let bytes: String = lines
        .map(|i| format!("\x1b[3{}mline {i} 中文\x1b[0m tail {}\r\n", i % 8, i * 7))
        .collect();
    let mut rest = bytes.as_bytes();
    while !rest.is_empty() {
        let taken = em.process(rest).unwrap_or(rest.len());
        rest = &rest[taken..];
    }
}

/// What the emulator gives back: every held row's cells and whether it
/// continues a line, and every line's number and text.
type Held = (Vec<(Vec<Cell>, bool)>, Vec<(LineNo, String)>);

fn held(em: &mut VtEmulator) -> Held {
    let view = em.view();
    let rows = view
        .rows(0..view.held())
        .map(|shown| (shown.row.cells().to_vec(), shown.row.wrapped()))
        .collect();
    let mut texts = Vec::new();
    em.scan(LineNo(0), Toward::Newer, |line, text| {
        texts.push((line, text.text().to_string()));
        ControlFlow::Continue(())
    });
    (rows, texts)
}

#[test]
fn packer_packs_a_real_history_and_the_rows_stay() {
    let mut em = emulator();
    // 1991 lines leave the screen: seven closed blocks of 256, then the
    // open one.
    feed(&mut em, 0..2000);
    let before = held(&mut em);
    let packer = Packer::start().expect("the packer's thread");
    let (reply, replies) = mpsc::channel();
    let mut sent = 0;
    while let Some(job) = em.take_pack_job() {
        let reply = reply.clone();
        packer.pack(job, move |packed| {
            reply.send(packed).expect("the test waits")
        });
        sent += 1;
    }
    assert_eq!(sent, 7, "every closed block, once");
    for _ in 0..sent {
        em.install_packed(replies.recv_timeout(REPLY).expect("a reply"));
    }
    assert!(em.take_pack_job().is_none(), "every closed block is packed");
    assert_eq!(held(&mut em), before, "the same rows, styles and text");

    // A reply nobody waits for is dropped, and the thread goes on.
    feed(&mut em, 2000..2256);
    let job = em.take_pack_job().expect("a block closed since");
    let (gone, _) = mpsc::channel();
    packer.pack(job, move |packed| {
        let _ = gone.send(packed);
    });
    feed(&mut em, 2256..2512);
    let job = em.take_pack_job().expect("the next block closed");
    packer.pack(job, move |packed| {
        reply.send(packed).expect("the test waits")
    });
    em.install_packed(replies.recv_timeout(REPLY).expect("a reply after it"));
    drop(packer);
}

#[test]
fn a_job_that_panics_loses_its_own_reply_and_the_next_is_packed() {
    let mut em = emulator();
    // 591 lines leave the screen: two closed blocks of 256.
    feed(&mut em, 0..600);
    let packer = Packer::start().expect("the packer's thread");
    let first = em.take_pack_job().expect("a closed block");
    packer.pack(first, |_| panic!("the reply fails"));
    let second = em.take_pack_job().expect("the other closed block");
    let (reply, replies) = mpsc::channel();
    packer.pack(second, move |packed| {
        reply.send(packed).expect("the test waits")
    });
    em.install_packed(replies.recv_timeout(REPLY).expect("the next job's reply"));
    assert!(em.take_pack_job().is_none(), "the lost one stays out");
    drop(packer);
}

#[test]
fn a_reservation_let_go_wakes_all_it_made_room_for_and_a_target_gone_passes_its_place_on() {
    let packer = Packer::start().expect("the packer's thread");
    let sender = |session| PackingSender {
        session: SessionId(session),
        generation: 0,
    };
    let half = MAX_RESERVED_BYTES / 2;
    let ask = |session, estimate| {
        packer.reserve(sender(session), Kind::Write, estimate, WaitPriority::Background)
    };
    let (wake, woken) = mpsc::channel();
    for session in [1, 3] {
        let wake = wake.clone();
        packer.register(sender(session), move |_| wake.send(session).is_ok());
    }
    // The second one's feeder takes no wake any more.
    packer.register(sender(2), |_| false);
    let all = ask(0, MAX_RESERVED_BYTES).expect("an empty budget");
    for session in [1, 2, 3] {
        assert!(ask(session, half).is_none(), "{session} waits");
    }
    drop(all);
    assert_eq!(woken.try_iter().collect::<Vec<_>>(), [1, 3]);
    assert!(!packer.is_waiting(sender(2), Kind::Write), "withdrawn");
    // The third answers first: the first one's half is still its own.
    let third = ask(3, half).expect("its place");
    let first = ask(1, half).expect("its place");
    drop((first, third));
}

/// A terminal's opening whose records these tests write.
fn opening(generation: u64) -> PackingSender {
    PackingSender {
        session: SessionId(7),
        generation,
    }
}

/// The first record of `sender`'s.
fn first_record(sender: PackingSender) -> Reserve {
    Reserve {
        session: sender.session.0,
        generation: sender.generation,
        id: 1,
    }
}

/// An emulator whose oldest block is written as `record`, to be read back.
fn emulator_with_written(record: Reserve) -> VtEmulator {
    let mut em = emulator_with_packed_block(0);
    let spill = em
        .take_spill_job(record, 0)
        .expect("a packed block to spill");
    let prepared = prepare_spill(&spill).expect("the job prepares");
    assert_eq!(em.finish_spill(prepared.confirm()), Finished::Accepted);
    em
}

/// The attempt of every [`whole_read`].
const ATTEMPT: AttemptId = AttemptId(1);

/// The whole of `job`'s record to be read.
fn whole_read(job: VtReadJob, reservation: Reserved) -> ReadRequest {
    ReadRequest {
        attempt: ATTEMPT,
        kind: ReadKind::Full,
        job,
        _reservation: reservation,
    }
}

/// `packer`'s one worker kept busy until what this returns is dropped.
fn keep_busy(packer: &Packer) -> mpsc::Sender<()> {
    let mut em = emulator();
    feed(&mut em, 0..600);
    let job = em.take_pack_job().expect("a closed block");
    let (release, released) = mpsc::channel::<()>();
    let (tell, busy) = mpsc::channel();
    packer.pack(job, move |_| {
        tell.send(()).expect("the test waits");
        let _ = released.recv();
    });
    busy.recv_timeout(REPLY).expect("the worker is busy");
    release
}

/// A record's write queued for `sender`: what tells its outcome, and what is
/// told of room freed for as long as the worker keeps `sender` waiting for it.
fn write_queued(
    packer: &Packer,
    sender: PackingSender,
) -> (mpsc::Receiver<SpillWriteOutcome>, mpsc::Receiver<()>) {
    let job = emulator_with_packed_block(0)
        .take_spill_job(first_record(sender), 0)
        .expect("a packed block to spill");
    let reservation = packer
        .reserve(sender, Kind::Write, 1, WaitPriority::Background)
        .expect("room in the budget");
    let (reply, outcome) = mpsc::channel();
    let (free, freed) = mpsc::channel();
    let queued = packer.write_spill(
        job,
        reservation,
        move |result| reply.send(result.outcome).expect("the test waits"),
        move || {
            let _ = free.send(());
        },
    );
    assert!(queued, "the worker takes work");
    (outcome, freed)
}

/// `write` was refused as its pair is closed, and the worker does not keep the
/// pair waiting for room.
fn assert_refused(write: (mpsc::Receiver<SpillWriteOutcome>, mpsc::Receiver<()>)) {
    let (outcome, freed) = write;
    match outcome.recv_timeout(REPLY).expect("the write's outcome") {
        SpillWriteOutcome::Failed(WriteError::Closed) => {}
        SpillWriteOutcome::Failed(error) => panic!("not refused as closed: {error:?}"),
        _ => panic!("the late write was not refused"),
    }
    // What would tell of room is let go of, not called.
    let room = freed.recv_timeout(REPLY);
    assert_eq!(room, Err(mpsc::RecvTimeoutError::Disconnected), "it waits for no room");
}

/// The closing overtakes the write queued before it.
#[test]
fn a_write_overtaken_by_its_terminals_closing_is_refused_with_a_run_path_or_none() {
    for with_path in [true, false] {
        let root = TemporaryDir::new();
        let path = with_path.then(|| root.0.clone());
        let packer = Packer::start_with_history(path).expect("the packer's thread");
        let busy = keep_busy(&packer);
        packer.register(opening(1), |_| true);
        let late = write_queued(&packer, opening(1));
        packer.gone(opening(1));
        drop(busy);
        assert_refused(late);
        let made = std::fs::read_dir(&root.0).expect("the run path").count();
        assert_eq!(made, 0, "no directory is made");
    }
}

#[test]
fn an_old_openings_closing_leaves_the_new_one_writing() {
    let root = TemporaryDir::new();
    let path = Some(root.0.clone());
    let packer = Packer::start_with_history(path).expect("the packer's thread");
    let busy = keep_busy(&packer);
    packer.register(opening(1), |_| true);
    let old = write_queued(&packer, opening(1));
    packer.gone(opening(1));
    packer.register(opening(2), |_| true);
    let (new, _freed) = write_queued(&packer, opening(2));
    drop(busy);
    assert_refused(old);
    let new = new.recv_timeout(REPLY).expect("the write's outcome");
    assert!(matches!(new, SpillWriteOutcome::Written(_)), "the new one's written");
    let sessions = packer.history_usage().sessions;
    let kept: Vec<_> = sessions.iter().map(|row| (row.generation, row.leaving)).collect();
    assert_eq!(kept, [(2, false)]);
}

#[test]
fn a_registration_taken_back_closes_its_pair() {
    let root = TemporaryDir::new();
    let path = Some(root.0.clone());
    let packer = Packer::start_with_history(path).expect("the packer's thread");
    packer.register(opening(1), |_| true);
    packer.unregister(opening(1));
    assert_refused(write_queued(&packer, opening(1)));
}

/// A read raised to the visible queue is its owner's to take back for as long
/// as it waits. The whole of it comes back: the job that lets the record be
/// read again, and the reservation, held until the owner drops the request.
#[test]
fn a_raised_read_taken_back_holds_its_reservation_until_its_owner_drops_it() {
    let packer = Packer::start().expect("the packer's thread");
    let _busy = keep_busy(&packer);
    let (reader, other) = (opening(1), opening(2));
    let (wake, woken) = mpsc::channel();
    packer.register(other, move |kind| wake.send(kind).is_ok());

    let record = first_record(reader);
    let mut em = emulator_with_written(record);
    let job = em.take_read_job(record).expect("the record's read job");

    let ask =
        |sender, kind| packer.reserve(sender, kind, MAX_RESERVED_BYTES, WaitPriority::Background);
    let reservation = ask(reader, Kind::Read).expect("an empty budget");
    let (tell, told) = mpsc::channel();
    let started = tell.clone();
    let queued = packer.read_spill(
        whole_read(job, reservation),
        ReadPriority::Background,
        move || {
            let _ = started.send("started");
        },
        move |_| {
            let _ = tell.send("finished");
        },
    );
    assert!(queued.is_ok(), "the worker takes work");
    let refused = ask(other, Kind::Write).is_none();
    assert!(refused, "the read holds all the room");

    packer.promote_read(reader, ATTEMPT);
    let request = packer.cancel_read(reader, ATTEMPT).expect("it waits still");
    assert_eq!(request.attempt, ATTEMPT);
    assert!(em.cancel_read(request.job), "the job taken of the record");
    let again = packer.cancel_read(reader, ATTEMPT);
    assert!(again.is_none(), "taken back already");
    let never = Err(mpsc::TryRecvError::Disconnected);
    assert_eq!(told.try_recv(), never, "nothing is left to tell of it");
    assert_eq!(woken.try_iter().next(), None, "the request holds the room");

    drop(request);
    assert_eq!(woken.try_iter().collect::<Vec<_>>(), [Kind::Write]);
    assert!(ask(other, Kind::Write).is_some(), "all the room is free");
}

/// The reads of two openings wait in the background, and the later one is
/// raised: the worker begins it first, then the one that was ahead of it.
#[test]
fn a_raised_read_is_begun_before_the_background_read_queued_ahead_of_it() {
    let packer = Packer::start().expect("the packer's thread");
    let busy = keep_busy(&packer);
    let [ahead, raised] = [1, 2].map(opening);
    let (tell, told) = mpsc::channel();
    for reader in [ahead, raised] {
        let record = first_record(reader);
        let job = emulator_with_written(record)
            .take_read_job(record)
            .expect("the record's read job");
        let reservation = packer
            .reserve(reader, Kind::Read, 1, WaitPriority::Background)
            .expect("room in the budget");
        let tell = tell.clone();
        let started = move || {
            let _ = tell.send(reader);
        };
        let request = whole_read(job, reservation);
        let queued = packer.read_spill(request, ReadPriority::Background, started, |_| ());
        assert!(queued.is_ok(), "the worker takes work");
    }
    packer.promote_read(raised, ATTEMPT);
    drop(busy);
    // The worker does all it was given before it stops.
    packer.shutdown();
    assert_eq!(told.try_iter().collect::<Vec<_>>(), [raised, ahead]);
}

//! The worker's directories over real files: what they remember of the
//! removals done.

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::record::prepare_spill;
use keepdeck_vt::Finished;

use super::*;
use crate::infrastructure::spill_file::tests::{
    emulator_with_packed_block, left_over, out_of_reach, under_quota, with_prepared, TemporaryDir,
    OTHERS,
};

const SENDER: Sender = Sender {
    session: SessionId(71),
    generation: 72,
};

fn reserve(id: u64) -> Reserve {
    Reserve {
        session: SENDER.session.0,
        generation: SENDER.generation,
        id,
    }
}

/// The directories with [`SENDER`]'s one open and empty, under their quota.
fn opened(root: &TemporaryDir) -> (SpillDirs, Arc<Quota>) {
    let (dir, quota) = under_quota(root, reserve(0));
    let mut dirs = SpillDirs::with_quota(Arc::clone(&quota));
    dirs.entries.insert(SENDER, Entry::Open(dir));
    (dirs, quota)
}

fn dir(dirs: &SpillDirs) -> &SpillDir {
    match dirs.entries.get(&SENDER) {
        Some(Entry::Open(dir)) => dir,
        _ => panic!("the directory is open"),
    }
}

/// How many removals are remembered of [`SENDER`]'s: to be confirmed, and
/// confirmed with a repeat to come.
fn remembered(dirs: &SpillDirs) -> (usize, usize) {
    dirs.removals
        .get(&SENDER)
        .map_or((0, 0), |state| (state.pending.len(), state.confirmed.len()))
}

/// The record `id` left over, as the directories hear it of its write: they
/// try to remove it at once.
fn write_left_over(dirs: &mut SpillDirs, quota: &Arc<Quota>, id: u64) {
    let told = left_over(dir(dirs), quota, reserve(id), 5);
    match dirs.after_write(SENDER, reserve(id), Err(told)) {
        Err(WriteError::Leftover { .. }) => {}
        other => panic!("the write still failed: {other:?}"),
    }
}

/// Records removed at their terminal's word, and leftovers removed at once or
/// by a later retry, one after another in one session: nobody repeats any of
/// them, so none is remembered.
#[test]
fn removals_nobody_repeats_leave_nothing_remembered() {
    let root = TemporaryDir::new();
    let (mut dirs, quota) = opened(&root);
    for round in 0..3 {
        let (written, cleaned, retried) = (reserve(round * 3), round * 3 + 1, round * 3 + 2);
        with_prepared(emulator_with_packed_block(0), written, |prepared| {
            dirs.write(None, SENDER, prepared).expect("the record written");
        });
        let removal = dirs.remove(SENDER, written).expect("the record removed");
        assert_eq!(removal, Removal::Removed);
        assert_eq!(remembered(&dirs), (0, 0), "a record removed, round {round}");

        write_left_over(&mut dirs, &quota, cleaned);
        assert_eq!(dir(&dirs).files(), 0, "removed at once");
        assert_eq!(remembered(&dirs), (0, 0), "a leftover removed at once, round {round}");

        let told = left_over(dir(&dirs), &quota, reserve(retried), 5);
        out_of_reach(&root, reserve(retried), || {
            let _ = dirs.after_write(SENDER, reserve(retried), Err(told));
            dirs.retry();
        });
        assert_eq!(dir(&dirs).leftovers(), [reserve(retried)], "neither try removed it");
        dirs.retry();
        assert_eq!(dir(&dirs).files(), 0, "removed by the retry");
        assert_eq!(remembered(&dirs), (0, 0), "a leftover retried, round {round}");
        assert_eq!(quota.used_bytes(), OTHERS);
    }
}

/// The record `id` written and taken to be read, and its removal asked for
/// meanwhile: it comes as the read ends, and its terminal is to repeat it.
fn removed_after_a_read(dirs: &mut SpillDirs, id: u64) {
    let reserve = reserve(id);
    let mut emulator = emulator_with_packed_block(0);
    let spill = emulator.take_spill_job(reserve, 0).expect("a packed block to spill");
    let prepared = prepare_spill(&spill).expect("the job prepares");
    dirs.write(None, SENDER, &prepared).expect("the record written");
    assert_eq!(emulator.finish_spill(prepared.confirm()), Finished::Accepted);
    let job = emulator.take_read_job(reserve).expect("the record's read job");
    let read = dirs.take_read(SENDER, job).expect("the record held");
    let asked = dirs.remove(SENDER, reserve).expect("the removal asked for");
    assert_eq!(asked, Removal::Deferred);
    assert_eq!(remembered(dirs), (1, 0));
    let outcome = read.read();
    assert!(outcome.read.is_ok(), "the held record is read");
    assert!(matches!(outcome.removal, Ok(Removal::Removed)));
    dirs.operation_done(SENDER, reserve, &outcome.removal);
    assert_eq!(remembered(dirs), (0, 1), "its repeat is to come");
}

#[test]
fn a_removal_that_waited_for_a_read_is_confirmed_to_its_one_repeat() {
    let root = TemporaryDir::new();
    let (mut dirs, _quota) = opened(&root);
    removed_after_a_read(&mut dirs, 1);
    let repeat = dirs.remove(SENDER, reserve(1)).expect("the repeat is confirmed");
    assert_eq!(repeat, Removal::Removed);
    assert_eq!(remembered(&dirs), (0, 0));
    match dirs.remove(SENDER, reserve(1)) {
        Err(Error::Record(record::Error::WrongRecord)) => {}
        other => panic!("only one repeat is confirmed: {other:?}"),
    }

    // A close takes what was still to be repeated with it.
    removed_after_a_read(&mut dirs, 2);
    dirs.close(SENDER);
    assert!(matches!(dirs.entries.get(&SENDER), Some(Entry::Closed)));
    assert_eq!(remembered(&dirs), (0, 0));
    match dirs.remove(SENDER, reserve(2)) {
        Err(Error::Io(error)) => assert_eq!(error.kind(), io::ErrorKind::NotConnected),
        other => panic!("nothing is removed once closed: {other:?}"),
    }
}

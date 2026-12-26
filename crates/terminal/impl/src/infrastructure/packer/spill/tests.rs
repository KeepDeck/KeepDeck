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
    dirs.open(SENDER);
    dirs.pairs.get_mut(&SENDER).expect("the pair is open").dir = Some(dir);
    (dirs, quota)
}

fn dir(dirs: &SpillDirs) -> &SpillDir {
    let pair = dirs.pairs.get(&SENDER).expect("the pair is kept");
    pair.dir.as_ref().expect("its directory is made")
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

/// The record `id` written and taken to be read.
fn taken_to_be_read(dirs: &mut SpillDirs, id: u64) -> SpillRead {
    let reserve = reserve(id);
    let mut emulator = emulator_with_packed_block(0);
    let spill = emulator.take_spill_job(reserve, 0).expect("a packed block to spill");
    let prepared = prepare_spill(&spill).expect("the job prepares");
    dirs.write(None, SENDER, &prepared).expect("the record written");
    assert_eq!(emulator.finish_spill(prepared.confirm()), Finished::Accepted);
    let job = emulator.take_read_job(reserve).expect("the record's read job");
    dirs.take_read(SENDER, job).expect("the record held")
}

/// The record `id` written and taken to be read, and its removal asked for
/// meanwhile: it comes as the read ends, and its terminal is to repeat it.
fn removed_after_a_read(dirs: &mut SpillDirs, id: u64) {
    let reserve = reserve(id);
    let read = taken_to_be_read(dirs, id);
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
    assert!(dirs.pairs.is_empty());
    assert_eq!(remembered(&dirs), (0, 0));
    match dirs.remove(SENDER, reserve(2)) {
        Err(Error::Io(error)) => assert_eq!(error.kind(), io::ErrorKind::NotConnected),
        other => panic!("nothing is removed once closed: {other:?}"),
    }
}

/// Whether what is left of [`SENDER`], closed, is retained, and how many files
/// that is, as published; none once nothing is.
fn left(dirs: &SpillDirs) -> Option<(bool, usize)> {
    let sessions = dirs.published().snapshot().sessions;
    let row = sessions.first()?;
    assert!(row.leaving, "its terminal is gone");
    Some((row.retained, row.usage.files))
}

fn write_one(dirs: &mut SpillDirs, id: u64) {
    with_prepared(emulator_with_packed_block(0), reserve(id), |prepared| {
        dirs.write(None, SENDER, prepared).expect("the record written");
    });
}

#[test]
fn a_close_that_failed_under_a_read_is_tried_again_once_the_read_ends() {
    let root = TemporaryDir::new();
    let (mut dirs, quota) = opened(&root);
    write_one(&mut dirs, 1);
    let read = taken_to_be_read(&mut dirs, 2);
    out_of_reach(&root, reserve(0), || dirs.close(SENDER));
    assert_eq!(left(&dirs), Some((false, 2)));
    dirs.close(SENDER);
    dirs.retry();
    assert_eq!(left(&dirs), Some((false, 2)), "nothing tried under the read");

    let outcome = read.read();
    assert!(outcome.read.is_ok(), "the held record is read");
    dirs.operation_done(SENDER, reserve(2), &outcome.removal);
    assert!(dirs.pairs.is_empty(), "nothing is kept of the pair");
    assert_eq!(left(&dirs), None);
    assert_eq!(quota.used_bytes(), OTHERS);
}

#[test]
fn files_a_close_left_twice_go_only_with_a_clean_up() {
    let root = TemporaryDir::new();
    let (mut dirs, quota) = opened(&root);
    write_one(&mut dirs, 1);
    out_of_reach(&root, reserve(0), || dirs.close(SENDER));
    assert_eq!(left(&dirs), Some((true, 1)));
    dirs.close(SENDER);
    assert_eq!(left(&dirs), Some((true, 1)), "not tried by another close");
    out_of_reach(&root, reserve(0), || dirs.retry());
    assert_eq!(left(&dirs), Some((true, 1)), "a clean-up failed");

    dirs.retry();
    assert!(dirs.pairs.is_empty(), "nothing is kept of the pair");
    assert_eq!(left(&dirs), None);
    assert_eq!(quota.used_bytes(), OTHERS);
}

/// What a write of the record `id` for [`SENDER`] comes to, with the run path
/// `root` or none yet.
fn write_to(dirs: &mut SpillDirs, root: Option<&Path>, id: u64) -> Result<(), WriteError> {
    with_prepared(emulator_with_packed_block(0), reserve(id), |prepared| {
        dirs.write(root, SENDER, prepared)
    })
}

/// Whether anything was made under the run path.
fn untouched(root: &TemporaryDir) -> bool {
    std::fs::read_dir(&root.0).expect("the run path").next().is_none()
}

/// One pair after another, closed with nothing written, with no run path yet
/// and with a record written: none is kept, nor anything of it counted. The
/// same pair stands for each of them.
#[test]
fn a_pair_closed_with_nothing_left_is_forgotten() {
    let root = TemporaryDir::new();
    let mut dirs = SpillDirs::new();
    dirs.open(SENDER);
    dirs.close(SENDER);
    assert!(dirs.pairs.is_empty(), "nothing written");

    dirs.open(SENDER);
    match write_to(&mut dirs, None, 1) {
        Err(WriteError::Refused(_)) => {}
        other => panic!("an open pair waits for the run path: {other:?}"),
    }
    dirs.close(SENDER);
    assert!(dirs.pairs.is_empty(), "no run path yet");
    assert!(untouched(&root));

    dirs.open(SENDER);
    for id in 1..=17 {
        write_to(&mut dirs, Some(&root.0), id).expect("the record written");
    }
    assert!(dirs.close_batch(SENDER));
    assert!(!dirs.is_open(SENDER));
    assert_eq!(left(&dirs), Some((false, 1)));
    assert!(dirs.used_bytes() > 0);
    dirs.close(SENDER);
    assert!(dirs.pairs.is_empty(), "its directory removed");
    assert!(untouched(&root));
    assert_eq!(left(&dirs), None);
    assert_eq!(dirs.used_bytes(), 0);
}

#[test]
fn a_write_of_a_pair_never_opened_or_closed_since_is_refused_with_a_run_path_or_none() {
    let root = TemporaryDir::new();
    let mut dirs = SpillDirs::new();
    for closed in [false, true] {
        if closed {
            dirs.open(SENDER);
            dirs.close(SENDER);
        }
        for path in [None, Some(root.0.as_path())] {
            let refused = write_to(&mut dirs, path, 1);
            assert!(matches!(refused, Err(WriteError::Closed)), "{closed}: {refused:?}");
        }
    }
    assert!(dirs.pairs.is_empty());
    assert!(untouched(&root), "no directory is made");
}

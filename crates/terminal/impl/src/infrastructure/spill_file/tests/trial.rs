//! A directory whose records share segments: what is read, kept and given
//! back as they go.

use super::super::write::write_sections;
use super::*;

const FIRST: u64 = 120;
const SECOND: u64 = 121;
const THIRD: u64 = 122;

/// An empty directory with segments of `capacity` bytes, under a quota with
/// room.
fn in_segments(root: &TemporaryDir, capacity: u64) -> (SpillDir, Arc<Quota>) {
    let quota = others_quota(root);
    let Reserve {
        session,
        generation,
        ..
    } = reserve(FIRST);
    let shared = Arc::clone(&quota);
    let dir = SpillDir::create_in_segments(&root.0, session, generation, shared, capacity)
        .expect("a spill directory");
    (dir, quota)
}

/// The emulator whose packed block the record `id` is of: another for each.
fn emulator(id: u64) -> VtEmulator {
    emulator_with_packed_block(u32::try_from(id - FIRST).expect("a small number") * 1000)
}

fn write(dir: &mut SpillDir, id: u64) -> Written {
    write_record(dir, emulator(id), reserve(id))
}

/// How long the record `id` is, which is written nowhere.
fn length(id: u64) -> u64 {
    with_prepared(emulator(id), reserve(id), |prepared| {
        measure(prepared).expect("the record's length").record_len()
    })
}

fn assert_reads(dir: &SpillDir, written: &Written) {
    let done = dir.read(written.job).read.expect("the record reads");
    assert_eq!(done.loaded().as_bytes(), written.expected.as_bytes());
    let held = dir.take_read(written.job).expect("the record held");
    held.read_geometry().read.expect("its geometry reads");
}

fn assert_removed(dir: &mut SpillDir, id: u64) {
    let removal = dir.remove(reserve(id)).expect("the record removed");
    assert_eq!(removal, Removal::Removed);
}

#[test]
fn records_share_a_file_that_goes_whole_with_the_last_of_them() {
    let root = TemporaryDir::new();
    let (mut dir, quota) = in_segments(&root, 1 << 20);
    let (first, second) = (write(&mut dir, FIRST), write(&mut dir, SECOND));
    let path = first.file.path.clone();
    assert_eq!(second.file.path, path);
    assert_reads(&dir, &first);
    assert_reads(&dir, &second);
    assert_eq!(dir.usage().allocated, None, "the room is no one record's");

    // The first goes, and its bytes stay in the file and in the quota.
    let together = length(FIRST) + length(SECOND);
    assert_eq!((dir.bytes(), quota.used_bytes()), (together, OTHERS + together));
    assert_removed(&mut dir, FIRST);
    assert_eq!((dir.files(), dir.bytes()), (1, together));
    assert_eq!(quota.used_bytes(), OTHERS + together);
    match dir.take_read(first.job) {
        Err(Error::Record(record::Error::WrongRecord)) => {}
        Err(other) => panic!("unexpected read error: {other:?}"),
        Ok(_) => panic!("a removed record is not read"),
    }
    assert_reads(&dir, &second);

    // The last one's file cannot be removed at first: nothing is given back.
    out_of_reach(&root, reserve(SECOND), || {
        match dir.remove(reserve(SECOND)) {
            Err(Error::Io(_)) => {}
            other => panic!("the removal cannot succeed: {other:?}"),
        }
    });
    assert_eq!((dir.files(), dir.bytes()), (1, together));
    assert_eq!(quota.used_bytes(), OTHERS + together);
    assert_removed(&mut dir, SECOND);
    assert!(!path.exists(), "the file is gone, though it was appended to");
    assert_left(&dir, &quota, 0, 0);
    match dir.remove(reserve(SECOND)) {
        Err(Error::Record(record::Error::WrongRecord)) => {}
        other => panic!("nothing is left to remove: {other:?}"),
    }
    assert_left(&dir, &quota, 0, 0);

    let third = write(&mut dir, THIRD);
    assert_ne!(third.file.path, path, "a new segment");
    assert_reads(&dir, &third);
}

#[test]
fn a_record_held_by_a_read_keeps_the_file_it_shares() {
    let root = TemporaryDir::new();
    let (mut dir, quota) = in_segments(&root, 1 << 20);
    let (first, second) = (write(&mut dir, FIRST), write(&mut dir, SECOND));
    let together = OTHERS + length(FIRST) + length(SECOND);

    let held = dir.take_read(first.job).expect("the first held");
    let asked = dir.remove(reserve(FIRST)).expect("the removal asked for");
    assert_eq!(asked, Removal::Deferred);
    assert_removed(&mut dir, SECOND);
    assert!(second.file.path.exists(), "the read holds the file");
    assert_eq!(quota.used_bytes(), together);

    let outcome = held.read();
    let done = outcome.read.expect("the held record reads");
    assert_eq!(done.loaded().as_bytes(), first.expected.as_bytes());
    assert_eq!(outcome.removal.expect("the removal due"), Removal::Removed);
    assert!(!first.file.path.exists(), "the file goes with the read");
    assert_left(&dir, &quota, 0, 0);
}

#[test]
fn a_record_with_no_room_left_goes_into_the_next_segment() {
    let root = TemporaryDir::new();
    // Any of the three fits alone, and no two together.
    let (first_len, second_len) = (length(FIRST), length(SECOND));
    let capacity = first_len.max(second_len).max(length(THIRD));
    let (mut dir, quota) = in_segments(&root, capacity);
    let (first, second) = (write(&mut dir, FIRST), write(&mut dir, SECOND));
    assert_ne!(first.file.path, second.file.path);
    assert_reads(&dir, &first);
    assert_reads(&dir, &second);

    // The one appended to no longer goes alone, with its own bytes only.
    assert_removed(&mut dir, FIRST);
    assert!(!first.file.path.exists());
    assert_eq!(quota.used_bytes(), OTHERS + second_len);
    assert_reads(&dir, &second);

    // A record longer than a segment is refused, whatever room there is.
    let root = TemporaryDir::new();
    let (mut dir, quota) = in_segments(&root, first_len - 1);
    let told = with_prepared(emulator(FIRST), reserve(FIRST), |prepared| dir.write(prepared));
    match told {
        Err(WriteError::Refused(Error::Io(error))) => {
            assert_eq!(error.kind(), ErrorKind::FileTooLarge);
        }
        other => panic!("it fits no segment: {other:?}"),
    }
    assert_eq!(fs::read_dir(&dir.path).expect("the directory").count(), 0);
    assert_left(&dir, &quota, 0, 0);
}

#[test]
fn a_close_removes_every_segment_once_no_read_holds_one() {
    let root = TemporaryDir::new();
    let capacity = length(FIRST) + length(SECOND);
    let (mut dir, quota) = in_segments(&root, capacity);
    let (first, second) = (write(&mut dir, FIRST), write(&mut dir, SECOND));
    let third = write(&mut dir, THIRD);
    assert_eq!(first.file.path, second.file.path);
    assert_ne!(second.file.path, third.file.path);

    let held = dir.take_read(second.job).expect("the second held");
    assert_eq!(dir.close().expect("a close"), CloseOutcome::Held);
    assert!(second.file.path.exists(), "the read holds its file");
    assert!(!third.file.path.exists(), "the one appended to is gone");
    assert_eq!(quota.used_bytes(), OTHERS + capacity);

    assert_eq!(held.cancel().expect("the removal due"), Removal::Removed);
    assert_eq!(dir.close().expect("the retried close"), CloseOutcome::Closed);
    assert!(!dir.path.exists(), "the empty directory is gone too");
    assert_left(&dir, &quota, 0, 0);
}

/// The second record torn: cut short, and the file not to be cut back.
#[test]
fn what_is_left_of_a_torn_record_stays_with_the_file_it_shares() {
    let root = TemporaryDir::new();
    let (mut dir, quota) = in_segments(&root, 1 << 20);
    let first = write(&mut dir, FIRST);
    let path = first.file.path.clone();
    let torn = reserve(SECOND);
    let room = 5;
    let told = with_prepared(emulator(SECOND), torn, |prepared| {
        let record = measure(prepared).expect("the record's length");
        let reservation = quota.reserve(record.record_len(), &dir.path);
        let reservation = reservation.expect("room for the record");
        let mut registry = dir.lock();
        let segments = registry.segments.as_mut().expect("the directory's segments");
        let attempt = segments.append_by(&dir.path, &record, |file, record| {
            let mut short = Short {
                file: &mut *file,
                room,
                failing: || {},
            };
            let told = write_sections(&mut short, record);
            // Opened to read, a file is not to be cut.
            *file = File::open(&path).expect("the segment to read");
            told
        });
        drop(registry);
        dir.settle(FileKey::from(torn), Some(reservation), attempt)
    });
    match told {
        Err(WriteError::Leftover { bytes, .. }) => assert_eq!(bytes, room as u64),
        other => panic!("not told as left over: {other:?}"),
    }
    assert_eq!(dir.leftovers(), [torn]);
    let used = OTHERS + length(FIRST) + room as u64;
    assert_eq!((quota.used_bytes(), quota.reserved_bytes()), (used, 0));

    // It is removed as any leftover, and the first record is left alone.
    assert_removed(&mut dir, SECOND);
    assert_eq!(quota.used_bytes(), used);
    assert_reads(&dir, &first);
    let third = write(&mut dir, THIRD);
    assert_ne!(third.file.path, path, "nothing follows a torn record");
    assert_removed(&mut dir, FIRST);
    assert!(!path.exists());
    assert_eq!(quota.used_bytes(), OTHERS + length(THIRD));
}

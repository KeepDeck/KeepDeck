use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_vt::record::{self, prepare_spill, Descriptor, Loaded, PreparedSpill};
use keepdeck_vt::{pack, Finished, LineNo, Palette, ReadJob, Reserve, Setup, Toward, VtEmulator};

use super::read::{full_at, geometry_at, Address, Source};
use super::write::{attempt_through, measure, Attempt, Measured};
use super::{
    block_file_name, session_dir_name, CloseOutcome, Error, FileKey, Quota, Removal, ReserveError,
    SpillDir, SpillFile, Usage, WriteError,
};

mod segment;
#[cfg(feature = "bench-window")]
mod trial;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A directory of its own under the system's temporary one, gone with it.
pub(crate) struct TemporaryDir(pub(crate) PathBuf);

impl TemporaryDir {
    pub(crate) fn new() -> Self {
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the clock is after the epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "keepdeck-terminal-spill-file-{}-{nanos}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("a temporary directory");
        Self(path)
    }
}

impl Drop for TemporaryDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl TemporaryDir {
    fn spill(&self, reserve: Reserve) -> SpillDir {
        SpillDir::create(&self.0, reserve.session, reserve.generation).expect("a spill directory")
    }
}

fn feed(emulator: &mut VtEmulator, bytes: &[u8]) {
    let mut rest = bytes;
    while !rest.is_empty() {
        let taken = emulator.process(rest).unwrap_or(rest.len());
        rest = &rest[taken..];
    }
}

fn emulator_with_history(first: u32) -> VtEmulator {
    let mut emulator = VtEmulator::new(Setup {
        cols: 8,
        rows: 2,
        scrollback: 10_000,
        palette: Palette {
            foreground: [1, 2, 3],
            background: [4, 5, 6],
            cursor: [7, 8, 9],
            ansi: [[0; 3]; 16],
        },
        new_line_mode: false,
        cursor_blink: false,
    });
    for number in first..first + 300 {
        feed(&mut emulator, format!("{number:04}\r\n").as_bytes());
    }
    emulator
}

fn pack_all(emulator: &mut VtEmulator) {
    while let Some(job) = emulator.take_pack_job() {
        emulator.install_packed(pack(&job));
    }
}

pub(crate) fn emulator_with_packed_block(first: u32) -> VtEmulator {
    let mut emulator = emulator_with_history(first);
    pack_all(&mut emulator);
    emulator
}

fn reserve(id: u64) -> Reserve {
    Reserve {
        session: 71,
        generation: 72,
        id,
    }
}

pub(crate) fn with_prepared<T>(
    mut emulator: VtEmulator,
    reserve: Reserve,
    use_prepared: impl FnOnce(&PreparedSpill<'_>) -> T,
) -> T {
    let job = emulator
        .take_spill_job(reserve, 0)
        .expect("a packed block to spill");
    assert_eq!(job.reserve(), reserve);
    let prepared = prepare_spill(&job).expect("the job prepares");
    use_prepared(&prepared)
}

struct Written {
    emulator: VtEmulator,
    file: Arc<SpillFile>,
    descriptor: Descriptor,
    expected: Loaded,
    job: ReadJob,
}

/// The record of `reserve` written through its directory, which registers it
/// and holds its file, and accepted by its emulator.
fn write_record(dir: &mut SpillDir, mut emulator: VtEmulator, reserve: Reserve) -> Written {
    let spill = emulator
        .take_spill_job(reserve, 0)
        .expect("a packed block to spill");
    assert_eq!(spill.reserve(), reserve);
    let prepared = prepare_spill(&spill).expect("the job prepares");
    assert_eq!(prepared.reserve(), reserve);
    let (descriptor, expected) = {
        let parts = prepared.parts();
        let descriptor = *parts.descriptor();
        assert_eq!(descriptor.id, reserve.id);
        let prefix = record::read_prefix(parts.prefix(), &descriptor).expect("prefix");
        let geometry = record::read_geometry(parts.geometry(), &prefix).expect("geometry");
        let expected = record::read_body(parts.body(), &geometry).expect("body");
        (descriptor, expected)
    };
    let files = dir.files();
    dir.write(&prepared).expect("the record written");
    assert_eq!(dir.files(), files + 1);
    let file = dir.find(reserve).expect("the registered file");
    assert_eq!(file.descriptor, descriptor);
    let receipt = prepared.confirm();
    assert_eq!(emulator.finish_spill(receipt), Finished::Accepted);
    drop(spill);
    let job = emulator
        .take_read_job(reserve)
        .expect("the accepted record's read job");
    assert_eq!(job.reserve(), reserve);
    assert_eq!(job.descriptor(), descriptor);
    Written {
        emulator,
        file,
        descriptor,
        expected,
        job,
    }
}

/// What a write of `reserve`'s record into its taken place is refused with.
/// Nothing of it is counted, and what was reserved for it is given back.
fn refused_as_taken(
    dir: &mut SpillDir,
    quota: &Quota,
    emulator: VtEmulator,
    reserve: Reserve,
) -> io::Error {
    let before = (dir.usage(), quota.used_bytes());
    let told = with_prepared(emulator, reserve, |prepared| dir.write(prepared));
    assert_eq!((dir.usage(), quota.used_bytes()), before);
    assert_eq!(quota.reserved_bytes(), 0);
    match told {
        Err(WriteError::Refused(Error::Io(error))) => {
            assert_eq!(error.kind(), ErrorKind::AlreadyExists);
            error
        }
        other => panic!("a taken place is not written over: {other:?}"),
    }
}

fn scanned_lines(emulator: &mut VtEmulator) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    emulator.scan(LineNo(0), Toward::Newer, |line, text| {
        lines.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    });
    lines
}

#[test]
fn a_spill_file_survives_its_source_and_is_removed_explicitly() {
    let root = TemporaryDir::new();
    let reserve = reserve(73);
    let mut dir = root.spill(reserve);
    let Written {
        emulator,
        file,
        descriptor,
        expected,
        job,
    } = write_record(&mut dir, emulator_with_packed_block(0), reserve);
    drop(emulator);
    let metadata = fs::metadata(&file.path).expect("the written file");
    let expected_len = record::PREFIX_LEN
        + file.geometry_len
        + usize::try_from(descriptor.packed_len).expect("packed length");
    assert_eq!(
        metadata.len(),
        u64::try_from(expected_len).expect("a file length")
    );
    assert_eq!(metadata.len(), descriptor.record_len);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(metadata.permissions().mode() & 0o077, 0);
    }

    let done = file.read(job).expect("the record from disk");
    let loaded = done.loaded();
    assert_eq!(loaded.id(), expected.id());
    assert_eq!(loaded.base(), expected.base());
    assert_eq!(loaded.as_bytes(), expected.as_bytes());
    assert_eq!(loaded.id(), reserve.id);

    file.remove().expect("remove the record file");
    assert_eq!(
        fs::read_dir(&dir.path)
            .expect("the spill directory")
            .count(),
        0,
        "the directory has no files left"
    );
    assert!(dir.path.exists(), "removing a record keeps its directory");
}

#[test]
fn two_records_in_one_directory_can_be_read_and_removed_with_retry() {
    let root = TemporaryDir::new();
    let first_reserve = reserve(80);
    let second_reserve = reserve(81);
    let (mut dir, quota) = under_quota(&root, first_reserve);
    let first = write_record(&mut dir, emulator_with_packed_block(0), first_reserve);
    drop(first.emulator);
    let second = write_record(&mut dir, emulator_with_packed_block(1000), second_reserve);
    drop(second.emulator);
    assert_ne!(first.descriptor.id, second.descriptor.id);
    assert_ne!(first.expected.as_bytes(), second.expected.as_bytes());
    assert!(first
        .file
        .path
        .ends_with(format!("block-{}", first.descriptor.id)));
    assert!(second
        .file
        .path
        .ends_with(format!("block-{}", second.descriptor.id)));
    assert_ne!(first.file.path, second.file.path);

    match first.file.read(second.job) {
        Ok(_) => panic!("the second record's job must not read the first file"),
        Err(Error::Record(record::Error::WrongRecord)) => {}
        Err(other) => panic!("unexpected mismatched-job error: {other:?}"),
    }

    let duplicate = refused_as_taken(
        &mut dir,
        &quota,
        emulator_with_packed_block(2000),
        first_reserve,
    );
    assert_eq!(duplicate.raw_os_error(), None, "the registry knows the record");
    assert_eq!(
        fs::read_dir(&dir.path)
            .expect("the spill directory")
            .count(),
        2,
        "the duplicate write leaves both original files"
    );

    let first_done = first
        .file
        .read(first.job)
        .expect("the first record from disk");
    let first_loaded = first_done.loaded();
    assert_eq!(first_loaded.id(), first.expected.id());
    assert_eq!(first_loaded.base(), first.expected.base());
    assert_eq!(first_loaded.as_bytes(), first.expected.as_bytes());
    let second_done = second
        .file
        .read(second.job)
        .expect("the second record from disk");
    let second_loaded = second_done.loaded();
    assert_eq!(second_loaded.id(), second.expected.id());
    assert_eq!(second_loaded.base(), second.expected.base());
    assert_eq!(second_loaded.as_bytes(), second.expected.as_bytes());

    first.file.remove().expect("remove the first record file");
    assert!(!first.file.path.exists());
    let second_done = second
        .file
        .read(second.job)
        .expect("the second record stays readable");
    let second_loaded = second_done.loaded();
    assert_eq!(second_loaded.id(), second.expected.id());
    assert_eq!(second_loaded.as_bytes(), second.expected.as_bytes());

    let path = second.file.path.clone();
    let descriptor = second.descriptor;
    let moved = dir.path.join("second-moved");
    fs::rename(&path, &moved).expect("move the second file aside");
    let error = second
        .file
        .remove()
        .expect_err("removing a missing file fails");
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(second.file.path, path, "the owner keeps the record path");
    assert_eq!(
        second.descriptor, descriptor,
        "the owner keeps the descriptor"
    );
    fs::rename(&moved, &path).expect("put the second file back");
    let restored = second
        .file
        .read(second.job)
        .expect("the restored record is readable");
    let restored_loaded = restored.loaded();
    assert_eq!(restored_loaded.id(), second.expected.id());
    assert_eq!(restored_loaded.base(), second.expected.base());
    assert_eq!(restored_loaded.as_bytes(), second.expected.as_bytes());
    second.file.remove().expect("the retried removal succeeds");
    assert_eq!(
        fs::read_dir(&dir.path)
            .expect("the spill directory")
            .count(),
        0,
        "the directory is empty after both removals"
    );
}

#[test]
fn a_file_no_record_is_known_of_is_not_written_over() {
    let root = TemporaryDir::new();
    let reserve = reserve(82);
    let (mut dir, quota) = under_quota(&root, reserve);
    let path = dir.path.join(block_file_name(reserve.id));
    let kept = b"not a record of this directory's";
    fs::write(&path, kept).expect("a file in the record's place");

    let refused = refused_as_taken(&mut dir, &quota, emulator_with_packed_block(0), reserve);
    assert!(refused.raw_os_error().is_some(), "the file system finds the name taken");
    assert_eq!(fs::read(&path).expect("the file still there"), kept);
    assert!(dir.find(reserve).is_none(), "it is not taken for the record");
    assert_left(&dir, &quota, 0, 0);
}

#[test]
fn a_live_emulator_reads_the_file_and_scans_the_installed_body() {
    let root = TemporaryDir::new();
    let reserve = reserve(74);
    let mut dir = root.spill(reserve);
    let mut emulator = emulator_with_history(0);
    let before = scanned_lines(&mut emulator);
    assert!(!before.is_empty(), "the emulator holds history");
    pack_all(&mut emulator);
    let Written {
        mut emulator,
        file,
        descriptor,
        expected,
        job,
    } = write_record(&mut dir, emulator, reserve);
    let done = file.read(job).expect("the record from disk");
    assert_eq!(done.job().reserve(), reserve);
    assert_eq!(done.job().descriptor(), descriptor);
    assert_eq!(done.loaded().id(), expected.id());
    assert_eq!(done.loaded().base(), expected.base());
    assert_eq!(done.loaded().as_bytes(), expected.as_bytes());
    assert_eq!(emulator.finish_read(done), Finished::Installed);
    assert_eq!(scanned_lines(&mut emulator), before);
}

/// The body alone goes bad, the file as long as it was: a read of the
/// geometry gives it as it is, a full one is refused, and each lets go of the
/// file once.
#[test]
fn a_corrupted_body_is_rejected_and_a_retry_after_cancel_reads_the_file() {
    let root = TemporaryDir::new();
    let reserve = reserve(75);
    let mut dir = root.spill(reserve);
    let Written {
        mut emulator,
        file,
        expected,
        job,
        ..
    } = write_record(&mut dir, emulator_with_packed_block(0), reserve);
    let good = fs::read(&file.path).expect("the written file");
    let mut bad = good.clone();
    *bad.last_mut().expect("the record body") ^= 1;
    fs::write(&file.path, &bad).expect("corrupt the record body");
    let forms = dir.take_read(job).expect("the record held");
    let whole = dir.take_read(job).expect("the record held again");
    let forms = forms.read_geometry().read.expect("the geometry is good");
    assert!(dir.has_holds(), "the other read holds the file");
    match whole.read().read {
        Ok(_) => panic!("a corrupted body must not load"),
        Err(Error::Record(record::Error::BodyCrc)) => {}
        Err(other) => panic!("unexpected read error: {other:?}"),
    }
    assert!(!dir.has_holds(), "a refused read lets the record go");
    assert!(
        emulator.cancel_read(job),
        "the failed read still owns its attempt until cancelled"
    );
    fs::write(&file.path, &good).expect("restore the record file");
    let retry = emulator
        .take_read_job(reserve)
        .expect("the cancelled read can be requested again");
    let done = file.read(retry).expect("the restored record reads");
    assert_eq!(forms.geometry().lines(), done.geometry().lines());
    assert_eq!(done.job().reserve(), reserve);
    assert_eq!(done.loaded().id(), expected.id());
    assert_eq!(done.loaded().base(), expected.base());
    assert_eq!(done.loaded().as_bytes(), expected.as_bytes());
    assert_eq!(emulator.finish_read(done), Finished::Installed);
}

#[test]
fn same_named_records_are_isolated_by_session_and_generation() {
    let root = TemporaryDir::new();
    let first_reserve = Reserve {
        session: 71,
        generation: 72,
        id: 300,
    };
    let other_session = Reserve {
        session: 91,
        generation: 72,
        id: 300,
    };
    let new_generation = Reserve {
        session: 71,
        generation: 73,
        id: 300,
    };
    let mut first_dir = root.spill(first_reserve);
    let mut second_dir = root.spill(other_session);
    let mut rerun_dir = root.spill(new_generation);
    assert_ne!(first_dir.path, second_dir.path);
    assert_ne!(first_dir.path, rerun_dir.path);
    assert_ne!(second_dir.path, rerun_dir.path);
    assert!(first_dir.path.ends_with("session-71-generation-72"));
    assert!(second_dir.path.ends_with("session-91-generation-72"));
    assert!(rerun_dir.path.ends_with("session-71-generation-73"));

    let first = write_record(&mut first_dir, emulator_with_packed_block(0), first_reserve);
    let second = write_record(&mut second_dir, emulator_with_packed_block(0), other_session);
    let rerun = write_record(&mut rerun_dir, emulator_with_packed_block(0), new_generation);
    assert_eq!(first.descriptor, second.descriptor);
    assert_eq!(first.descriptor, rerun.descriptor);
    assert_eq!(first.expected.as_bytes(), second.expected.as_bytes());
    assert_eq!(first.expected.as_bytes(), rerun.expected.as_bytes());
    assert_ne!(first.file.path, second.file.path);
    assert_ne!(first.file.path, rerun.file.path);
    assert_ne!(second.file.path, rerun.file.path);

    for (written, reserve) in [
        (&first, first_reserve),
        (&second, other_session),
        (&rerun, new_generation),
    ] {
        assert!(written.file.path.ends_with("block-300"));
        let done = written.file.read(written.job).expect("its own read job");
        assert_eq!(done.job().reserve(), reserve);
        assert_eq!(done.job().descriptor(), written.descriptor);
        let loaded = done.loaded();
        assert_eq!(loaded.id(), written.expected.id());
        assert_eq!(loaded.base(), written.expected.base());
        assert_eq!(loaded.as_bytes(), written.expected.as_bytes());
    }

    assert!(matches!(
        first.file.read(second.job),
        Err(Error::WrongReserve)
    ));
    assert!(matches!(
        second.file.read(rerun.job),
        Err(Error::WrongReserve)
    ));
    with_prepared(emulator_with_packed_block(0), other_session, |prepared| {
        assert_eq!(prepared.reserve(), other_session);
        assert!(matches!(
            first_dir.write(prepared),
            Err(WriteError::Refused(Error::WrongReserve))
        ));
    });
    assert_eq!(first_dir.files(), 1, "a foreign record is not registered");
    assert_eq!(
        fs::read_dir(&first_dir.path)
            .expect("the first spill directory")
            .count(),
        1,
        "a foreign write leaves its directory untouched"
    );

    first.file.remove().expect("remove the first record");
    assert!(matches!(
        first.file.read(second.job),
        Err(Error::WrongReserve)
    ));
    for (written, reserve) in [(&second, other_session), (&rerun, new_generation)] {
        let done = written
            .file
            .read(written.job)
            .expect("the other record stays");
        assert_eq!(done.job().reserve(), reserve);
        assert_eq!(done.loaded().as_bytes(), written.expected.as_bytes());
    }
}

/// Another generation of the same session, its record of the same id and
/// contents: neither its read nor its write is taken for this one's, and that
/// is told before this one's file is looked for, there or gone.
#[test]
fn a_record_of_another_generation_is_neither_read_nor_written_here() {
    let root = TemporaryDir::new();
    let here = reserve(104);
    let next = Reserve {
        generation: here.generation + 1,
        ..here
    };
    let (mut dir, quota) = under_quota(&root, here);
    let mut next_dir = root.spill(next);
    let own = write_record(&mut dir, emulator_with_packed_block(0), here);
    let other = write_record(&mut next_dir, emulator_with_packed_block(0), next);
    assert_eq!(own.descriptor, other.descriptor);
    assert_eq!(own.expected.as_bytes(), other.expected.as_bytes());

    let before = (dir.usage(), quota.used_bytes());
    for gone in [false, true] {
        if gone {
            fs::remove_file(&own.file.path).expect("the file taken away");
            match dir.read(own.job).read {
                Err(Error::Io(error)) => assert_eq!(error.kind(), ErrorKind::NotFound),
                other => panic!("its own read looks for the file: {:?}", other.map(drop)),
            }
        }
        for read in [
            dir.read(other.job).read.map(drop),
            own.file.read(other.job).map(drop),
            own.file.read_geometry(other.job).map(drop),
        ] {
            assert!(
                matches!(read, Err(Error::WrongReserve)),
                "gone {gone}: {read:?}"
            );
        }
        let written = with_prepared(emulator_with_packed_block(0), next, |prepared| {
            dir.write(prepared)
        });
        assert!(
            matches!(written, Err(WriteError::Refused(Error::WrongReserve))),
            "gone {gone}: {written:?}"
        );
        assert_eq!(own.file.path.exists(), !gone, "no file made or taken");
        assert_eq!((dir.usage(), quota.used_bytes()), before);
        assert_eq!(quota.reserved_bytes(), 0);
    }
    let done = next_dir.read(other.job).read.expect("read where it is");
    assert_eq!(done.loaded().as_bytes(), other.expected.as_bytes());
}

#[test]
fn a_write_does_not_make_its_removed_directory_again() {
    let root = TemporaryDir::new();
    let reserve = reserve(105);
    let (mut dir, quota) = under_quota(&root, reserve);
    fs::remove_dir(&dir.path).expect("the empty directory taken away");
    let written = with_prepared(emulator_with_packed_block(0), reserve, |prepared| {
        dir.write(prepared)
    });
    match written {
        Err(WriteError::Refused(Error::Io(error))) => {
            assert_eq!(error.kind(), ErrorKind::NotFound);
        }
        other => panic!("there is nowhere to write: {other:?}"),
    }
    assert!(!dir.path.exists(), "not made again");
    assert_left(&dir, &quota, 0, 0);
}

#[test]
fn an_occupied_spill_directory_is_refused_and_keeps_its_records() {
    let root = TemporaryDir::new();
    let reserve = reserve(90);
    let mut dir = root.spill(reserve);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&dir.path)
            .expect("the spill directory")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "the spill directory is owner-only");
    }
    let written = write_record(&mut dir, emulator_with_packed_block(0), reserve);
    match SpillDir::create(&root.0, reserve.session, reserve.generation) {
        Err(Error::Io(error)) => assert_eq!(error.kind(), ErrorKind::AlreadyExists),
        Err(other) => panic!("unexpected occupied-directory error: {other:?}"),
        Ok(_) => panic!("an occupied spill directory is not reopened"),
    }
    assert_eq!(
        fs::read_dir(&dir.path)
            .expect("the spill directory")
            .count(),
        1,
        "the refused creation keeps its record"
    );
    let done = written.file.read(written.job).expect("the kept record");
    assert_eq!(done.loaded().as_bytes(), written.expected.as_bytes());
}

#[test]
fn what_the_quota_lacks_is_counted_as_a_reservation_counts_it_and_the_disk_is_not_asked() {
    let asked = Arc::new(AtomicU64::new(0));
    let probe = Arc::clone(&asked);
    let quota = Arc::new(Quota::with_available(100, 0, move |_| {
        probe.fetch_add(1, Ordering::Relaxed);
        Ok(u64::MAX)
    }));
    let path = Path::new("unused");
    quota.reserve(60, path).expect("room").commit(50);
    let _writing = quota.reserve(30, path).expect("room beside the first");
    let before = asked.load(Ordering::Relaxed);
    for (bytes, missing) in [(20, 0), (21, 1), (200, 180)] {
        assert_eq!(quota.missing(bytes), missing, "{bytes} bytes more");
    }
    assert!(matches!(
        quota.reserve(21, path),
        Err(ReserveError::Quota { missing: 1 })
    ));
    assert_eq!(asked.load(Ordering::Relaxed), before, "the disk not asked");
}

/// What the other terminals' files take of the quota [`left_over`] is under:
/// a record of its own counted out twice would take from them.
pub(crate) const OTHERS: u64 = 10_000;

/// A quota with room, of which others take [`OTHERS`].
fn others_quota(root: &TemporaryDir) -> Arc<Quota> {
    let quota = Arc::new(Quota::with_available(1 << 20, 0, |_| Ok(u64::MAX)));
    let others = quota.reserve(OTHERS, &root.0).expect("room for the others");
    others.commit(OTHERS);
    quota
}

/// An empty directory for `reserve`'s session under a quota with room, of
/// which others take [`OTHERS`].
pub(crate) fn under_quota(root: &TemporaryDir, reserve: Reserve) -> (SpillDir, Arc<Quota>) {
    let quota = others_quota(root);
    let dir = SpillDir::create_with_quota(
        &root.0,
        reserve.session,
        reserve.generation,
        Arc::clone(&quota),
    )
    .expect("a spill directory");
    (dir, quota)
}

/// The record of `reserve` left behind by its write with `bytes` of it in its
/// file. The file is real; that its write and its clean-up failed is told to
/// `dir` as the write itself tells it, not brought about: what `dir` answers.
pub(crate) fn left_over(
    dir: &SpillDir,
    quota: &Arc<Quota>,
    reserve: Reserve,
    bytes: u64,
) -> WriteError {
    let path = dir.path.join(block_file_name(reserve.id));
    let written = vec![7u8; usize::try_from(bytes).expect("a few bytes")];
    fs::write(&path, written).expect("the leftover file");
    // More was reserved than reached the file.
    let reservation = quota.reserve(bytes + 100, &dir.path).expect("room for the record");
    let attempt = Attempt::Leftover {
        write: io::Error::from(ErrorKind::StorageFull),
        cleanup: io::Error::from(ErrorKind::PermissionDenied),
        path,
        bytes,
    };
    let told = dir
        .settle(FileKey::from(reserve), Some(reservation), attempt)
        .expect_err("the write failed");
    match &told {
        WriteError::Leftover { bytes: left, .. } => assert_eq!(*left, bytes),
        other => panic!("not told as left over: {other:?}"),
    }
    told
}

/// `dir` counts `files` leftovers of `bytes` in all, every one of them to go,
/// and the quota those bytes beside the others' and nothing reserved. The
/// room they take on the disk is the file system's to tell, and not checked;
/// with none left it is known again, and none.
fn assert_left(dir: &SpillDir, quota: &Quota, files: usize, bytes: u64) {
    let usage = dir.usage();
    assert_eq!((usage.files, usage.bytes), (files, bytes));
    assert_eq!((usage.pending, usage.held, usage.stuck), (bytes, 0, bytes));
    if files == 0 {
        assert_eq!(usage, Usage::default());
    }
    assert_eq!(dir.leftovers().len(), files);
    assert_eq!(quota.used_bytes(), OTHERS + bytes);
    assert_eq!(quota.reserved_bytes(), 0);
}

/// `work` done while no file of `reserve`'s session under `root` can be
/// reached, so none can be removed, whoever runs the test: a plain file stands
/// where the session's directory was, which comes back after with its files as
/// they were. Both stay under `root`, which takes them with it if `work`
/// panics.
pub(crate) fn out_of_reach<T>(
    root: &TemporaryDir,
    reserve: Reserve,
    work: impl FnOnce() -> T,
) -> T {
    put_aside(root, reserve);
    let done = work();
    put_back(root, reserve);
    done
}

/// The first half of [`out_of_reach`]: the directory moved, a file in its
/// place.
fn put_aside(root: &TemporaryDir, reserve: Reserve) {
    let path = root.0.join(session_dir_name(reserve.session, reserve.generation));
    fs::rename(&path, root.0.join("aside")).expect("move the directory aside");
    fs::write(&path, b"").expect("a file in its place");
}

/// The other half: the directory where it was, as [`put_aside`] found it.
fn put_back(root: &TemporaryDir, reserve: Reserve) {
    let path = root.0.join(session_dir_name(reserve.session, reserve.generation));
    fs::remove_file(&path).expect("take the file away");
    fs::rename(root.0.join("aside"), &path).expect("put the directory back");
}

/// A record's file with `room` for that many bytes more: it takes what fits
/// of a write, and fails the first one nothing fits of, `failing` done before.
struct Short<W, F> {
    file: W,
    room: usize,
    failing: F,
}

impl<W: Write, F: FnMut()> Write for Short<W, F> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let fits = buf.len().min(self.room);
        if fits == 0 {
            (self.failing)();
            return Err(io::Error::from(ErrorKind::StorageFull));
        }
        let written = self.file.write(&buf[..fits])?;
        self.room -= written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// The write failing at the first byte of each section and in its middle, so
/// before anything is written too: its file is removed, or counted with the
/// bytes that reached it where it cannot be.
#[test]
fn a_write_cut_short_anywhere_leaves_no_file_or_counts_what_reached_it() {
    let root = TemporaryDir::new();
    let reserve = reserve(94);
    let (mut dir, quota) = under_quota(&root, reserve);
    let path = dir.path.join(block_file_name(reserve.id));
    with_prepared(emulator_with_packed_block(0), reserve, |prepared| {
        let parts = prepared.parts();
        let (mut whole, mut cuts) = (Vec::new(), Vec::new());
        for section in [&parts.prefix()[..], parts.geometry(), parts.body()] {
            assert!(section.len() > 1, "a section to cut in its middle");
            cuts.extend([whole.len(), whole.len() + section.len() / 2]);
            whole.extend_from_slice(section);
        }
        let record = measure(prepared).expect("the record's length");
        for cut in cuts {
            for removable in [true, false] {
                let reservation = quota.reserve(record.record_len(), &dir.path);
                let reservation = reservation.expect("room for the record");
                let attempt = attempt_through(&dir, &record, |file| Short {
                    file,
                    room: cut,
                    // The file is open by now: only its removal is refused.
                    failing: || {
                        if !removable {
                            put_aside(&root, reserve);
                        }
                    },
                });
                if !removable {
                    put_back(&root, reserve);
                }
                match &attempt {
                    Attempt::Cleaned(write) if removable => {
                        assert_eq!(write.kind(), ErrorKind::StorageFull);
                        assert!(!path.exists(), "the file is gone, cut at {cut}");
                    }
                    Attempt::Leftover {
                        write,
                        cleanup,
                        path: left,
                        bytes,
                    } if !removable => {
                        assert_eq!(write.kind(), ErrorKind::StorageFull);
                        assert_eq!(cleanup.kind(), ErrorKind::NotADirectory);
                        assert_eq!(left, &path);
                        assert_eq!(*bytes, cut as u64);
                        let reached = fs::read(&path).expect("the file left over");
                        assert!(reached == whole[..cut], "the record's start, cut at {cut}");
                    }
                    _ => panic!("another outcome, cut at {cut}, removable: {removable}"),
                }

                let told = dir.settle(FileKey::from(reserve), Some(reservation), attempt);
                if removable {
                    assert!(matches!(told, Err(WriteError::Cleaned(_))));
                } else {
                    match told {
                        Err(WriteError::Leftover { bytes, .. }) => assert_eq!(bytes, cut as u64),
                        other => panic!("not told as left over: {other:?}"),
                    }
                    assert_left(&dir, &quota, 1, cut as u64);
                    let removal = dir.remove(reserve).expect("the leftover removed");
                    assert_eq!(removal, Removal::Removed);
                }
                assert_left(&dir, &quota, 0, 0);
            }
        }
    });
}

#[test]
fn a_leftover_is_counted_until_its_removal_succeeds_and_let_go_of_once() {
    for bytes in [5, 0] {
        let (root, elsewhere) = (TemporaryDir::new(), TemporaryDir::new());
        let reserve = reserve(91);
        let (mut dir, quota) = under_quota(&root, reserve);
        // A good read job for the same record, its file in another directory.
        let mut whole = elsewhere.spill(reserve);
        let job = write_record(&mut whole, emulator_with_packed_block(0), reserve).job;
        left_over(&dir, &quota, reserve, bytes);
        assert_left(&dir, &quota, 1, bytes);
        assert_eq!(dir.leftovers(), [reserve]);

        assert!(dir.find(reserve).is_none(), "no file to read");
        match dir.take_read(job) {
            Err(Error::Record(record::Error::WrongRecord)) => {}
            Err(other) => panic!("unexpected read error: {other:?}"),
            Ok(_) => panic!("a leftover is not read"),
        }
        assert_left(&dir, &quota, 1, bytes);

        out_of_reach(&root, reserve, || {
            for _ in 0..2 {
                match dir.remove(reserve) {
                    Err(Error::Io(_)) => {}
                    other => panic!("the removal cannot succeed: {other:?}"),
                }
                assert_left(&dir, &quota, 1, bytes);
            }
            // Refused by the registry: no file could be opened to find the
            // name taken.
            let again = with_prepared(emulator_with_packed_block(0), reserve, |prepared| {
                dir.write(prepared)
            });
            match again {
                Err(WriteError::Refused(Error::Io(error))) => {
                    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
                }
                other => panic!("a leftover's record is not written again: {other:?}"),
            }
            assert_left(&dir, &quota, 1, bytes);
        });

        let path = dir.path.join(block_file_name(reserve.id));
        assert!(path.exists(), "the refused removals left the file");
        assert_eq!(dir.remove(reserve).expect("the retried removal"), Removal::Removed);
        assert!(!path.exists());
        assert_left(&dir, &quota, 0, 0);
        match dir.remove(reserve) {
            Err(Error::Record(record::Error::WrongRecord)) => {}
            other => panic!("nothing is left to remove: {other:?}"),
        }
        assert_left(&dir, &quota, 0, 0);

        // Gone, it is in the way of its record no longer.
        let record_len = with_prepared(emulator_with_packed_block(0), reserve, |prepared| {
            dir.write(prepared).expect("the record written");
            prepared.parts().descriptor().record_len
        });
        assert_eq!((dir.files(), dir.bytes()), (1, record_len));
        assert_eq!(quota.used_bytes(), OTHERS + record_len);
    }
}

#[test]
fn a_close_removes_the_leftovers_and_one_refused_keeps_them_counted() {
    let root = TemporaryDir::new();
    let (some, none) = (reserve(92), reserve(93));
    let (mut dir, quota) = under_quota(&root, some);
    left_over(&dir, &quota, some, 5);
    left_over(&dir, &quota, none, 0);
    assert_left(&dir, &quota, 2, 5);

    out_of_reach(&root, some, || {
        match dir.close() {
            Err(Error::Io(_)) => {}
            other => panic!("the close cannot succeed: {other:?}"),
        }
        assert_left(&dir, &quota, 2, 5);
    });

    assert_eq!(dir.close().expect("the retried close"), CloseOutcome::Closed);
    assert_left(&dir, &quota, 0, 0);
    assert!(!dir.path.exists(), "the empty directory is gone too");
    assert_eq!(dir.close().expect("closed already"), CloseOutcome::Closed);
    assert_left(&dir, &quota, 0, 0);
}

#[test]
fn a_close_keeps_a_file_not_its_own_and_ends_once_that_is_gone() {
    let root = TemporaryDir::new();
    let (own, unknown) = (reserve(97), reserve(98));
    let (mut dir, quota) = under_quota(&root, own);
    let own = write_record(&mut dir, emulator_with_packed_block(0), own).file;
    // Even one named as a record: the directory never registered it.
    let foreign = dir.path.join(block_file_name(unknown.id));
    let kept = b"not a record of this directory's";
    fs::write(&foreign, kept).expect("a file of another's");

    for _ in 0..2 {
        match dir.close() {
            Err(Error::Io(error)) => assert_eq!(error.kind(), ErrorKind::DirectoryNotEmpty),
            other => panic!("the directory is not empty: {other:?}"),
        }
        assert!(!own.path.exists(), "its own record is removed");
        assert_eq!(fs::read(&foreign).expect("the file still there"), kept);
        assert_left(&dir, &quota, 0, 0);
    }

    fs::remove_file(&foreign).expect("the other's file taken away");
    assert_eq!(dir.close().expect("the retried close"), CloseOutcome::Closed);
    assert!(!dir.path.exists(), "the empty directory is gone too");
    assert_left(&dir, &quota, 0, 0);
}

/// The removal of a record is asked for while two reads hold it: the record
/// stays, and is counted, until the last of them ends, and is let go of then,
/// once.
#[test]
fn a_record_two_reads_hold_goes_once_with_the_last_of_them() {
    let root = TemporaryDir::new();
    let reserve = reserve(106);
    let (mut dir, quota) = under_quota(&root, reserve);
    let written = write_record(&mut dir, emulator_with_packed_block(0), reserve);
    let len = written.descriptor.record_len;
    let assert_held = |dir: &SpillDir, when: &str| {
        let usage = dir.usage();
        assert_eq!((usage.files, usage.bytes), (1, len), "{when}");
        let to_go = (usage.pending, usage.held, usage.stuck);
        assert_eq!(to_go, (len, len, 0), "{when}");
        assert_eq!(quota.used_bytes(), OTHERS + len, "{when}");
        assert!(written.file.path.exists(), "{when}");
    };
    let first = dir.take_read(written.job).expect("the record held");
    let last = dir.take_read(written.job).expect("the record held again");
    for when in ["asked for", "asked for again"] {
        let removal = dir.remove(reserve).expect("the removal waits");
        assert_eq!(removal, Removal::Deferred);
        assert_held(&dir, when);
    }

    for (read, removal) in [(first, Removal::Deferred), (last, Removal::Removed)] {
        let outcome = read.read();
        let done = outcome.read.expect("the held record reads");
        assert_eq!(done.loaded().as_bytes(), written.expected.as_bytes());
        assert_eq!(outcome.removal.expect("no removal fails"), removal);
        if removal == Removal::Deferred {
            assert_held(&dir, "one read left");
        }
    }
    assert!(
        !written.file.path.exists(),
        "the file goes with the last read"
    );
    assert_left(&dir, &quota, 0, 0);

    match dir.remove(reserve) {
        Err(Error::Record(record::Error::WrongRecord)) => {}
        other => panic!("nothing is left to remove: {other:?}"),
    }
    assert_left(&dir, &quota, 0, 0);
    assert_eq!(dir.close().expect("a close"), CloseOutcome::Closed);
    assert_left(&dir, &quota, 0, 0);
}

/// The file cannot be removed as the read its removal waited for ends: what
/// was read is given all the same, and the record is counted, as stuck and no
/// longer as held, until its removal is asked for again and succeeds.
#[test]
fn a_removal_that_fails_after_the_read_it_waited_for_keeps_the_read_and_is_tried_again() {
    let root = TemporaryDir::new();
    let reserve = reserve(107);
    let (mut dir, quota) = under_quota(&root, reserve);
    let written = write_record(&mut dir, emulator_with_packed_block(0), reserve);
    let len = written.descriptor.record_len;
    let whole = dir.usage();
    assert_eq!((whole.files, whole.bytes, whole.pending), (1, len, 0));
    let assert_to_go = |dir: &SpillDir, held: u64, stuck: u64, when: &str| {
        let pending = held + stuck;
        let usage = Usage {
            pending,
            held,
            stuck,
            ..whole
        };
        assert_eq!(dir.usage(), usage, "{when}");
        assert_eq!(quota.used_bytes(), OTHERS + len, "{when}");
    };

    let mut held = dir.take_read(written.job).expect("the record held");
    let asked = dir.remove(reserve).expect("the removal waits");
    assert_eq!(asked, Removal::Deferred);
    assert_to_go(&dir, len, 0, "the read holds it");

    // The two steps of `SpillRead::read`, the file out of reach between them:
    // before, it could not be read either.
    let read = held.file.read(held.job);
    out_of_reach(&root, reserve, || {
        let outcome = held.finish(read);
        let done = outcome.read.expect("what was read is not lost");
        assert_eq!(done.loaded().as_bytes(), written.expected.as_bytes());
        match outcome.removal {
            Err(Error::Io(_)) => {}
            other => panic!("the removal cannot succeed: {other:?}"),
        }
        assert!(!dir.has_holds(), "the read is over");
        assert_to_go(&dir, 0, len, "the removal failed");

        match dir.remove(reserve) {
            Err(Error::Io(_)) => {}
            other => panic!("nor can it now: {other:?}"),
        }
        assert_to_go(&dir, 0, len, "it failed again");
    });

    assert!(written.file.path.exists(), "the file is left");
    let removal = dir.remove(reserve).expect("the retried removal");
    assert_eq!(removal, Removal::Removed);
    assert!(!written.file.path.exists());
    assert_left(&dir, &quota, 0, 0);
    match dir.remove(reserve) {
        Err(Error::Record(record::Error::WrongRecord)) => {}
        other => panic!("nothing is left to remove: {other:?}"),
    }
    assert_left(&dir, &quota, 0, 0);
}

/// A read dropped before it is run, the record's removal asked for only after
/// that or already waiting for the read: the drop lets go of the record and
/// removes nothing, and the next removal asked for takes it, once.
#[test]
fn a_read_dropped_lets_go_of_the_record_and_leaves_its_removal_to_be_asked_for() {
    for asked in [false, true] {
        let root = TemporaryDir::new();
        let reserve = reserve(108);
        let (mut dir, quota) = under_quota(&root, reserve);
        let written = write_record(&mut dir, emulator_with_packed_block(0), reserve);
        let len = written.descriptor.record_len;
        let whole = dir.usage();
        let assert_there = |dir: &SpillDir, read: bool, held: u64, when: &str| {
            let pending = held;
            let usage = Usage {
                pending,
                held,
                ..whole
            };
            assert_eq!(dir.usage(), usage, "asked {asked}, {when}");
            assert_eq!(dir.has_holds(), read, "asked {asked}, {when}");
            assert_eq!(quota.used_bytes(), OTHERS + len, "asked {asked}, {when}");
            assert!(written.file.path.exists(), "asked {asked}, {when}");
        };
        assert_there(&dir, false, 0, "written");

        let read = dir.take_read(written.job).expect("the record held");
        assert_there(&dir, true, 0, "the read holds it");
        let mut held = 0;
        if asked {
            let removal = dir.remove(reserve).expect("the removal waits");
            assert_eq!(removal, Removal::Deferred);
            held = len;
            assert_there(&dir, true, held, "its removal waits");
        }
        drop(read);
        assert_there(&dir, false, held, "the read dropped");

        let removal = dir.remove(reserve).expect("the removal asked for");
        assert_eq!(removal, Removal::Removed, "asked {asked}");
        assert!(!written.file.path.exists(), "asked {asked}");
        assert_left(&dir, &quota, 0, 0);
        match dir.remove(reserve) {
            Err(Error::Record(record::Error::WrongRecord)) => {}
            other => panic!("nothing is left to remove: {other:?}"),
        }
        assert_left(&dir, &quota, 0, 0);
    }
}

#[test]
fn a_record_a_byte_longer_or_shorter_than_written_is_not_read() {
    let root = TemporaryDir::new();
    let reserve = reserve(99);
    let mut dir = root.spill(reserve);
    let written = write_record(&mut dir, emulator_with_packed_block(0), reserve);
    let path = &written.file.path;
    let good = fs::read(path).expect("the written file");
    let mut long = good.clone();
    long.push(0);
    // The geometry alone is refused too, though every byte of it is there.
    let short = &good[..good.len() - 1];

    for wrong in [&long[..], short] {
        fs::write(path, wrong).expect("a file of another length");
        let whole = dir.read(written.job).read.map(drop);
        let held = dir.take_read(written.job).expect("the record held");
        let geometry = held.read_geometry().read.map(drop);
        for told in [whole, geometry] {
            match told {
                Err(Error::Record(record::Error::Size)) => {}
                other => panic!("{} of {} bytes read: {other:?}", wrong.len(), good.len()),
            }
        }
        assert!(!dir.has_holds(), "a refused read lets the record go");

        fs::write(path, &good).expect("restore the record file");
        let done = dir.read(written.job).read.expect("the restored record reads");
        assert_eq!(done.loaded().as_bytes(), written.expected.as_bytes());
    }
}

/// `written`'s record read at `at` of the file at `path`: whole, giving its
/// body, and by its geometry alone.
fn read_at(path: &Path, at: Address, written: &Written) -> [Result<Option<Vec<u8>>, Error>; 2] {
    let (geometry_len, job) = (written.file.geometry_len, written.job);
    let opened = || Source::open(path).expect("the file opens");
    let whole = full_at(opened(), at, geometry_len, job);
    let geometry = geometry_at(opened(), at, geometry_len, job);
    [
        whole.map(|done| Some(done.loaded().as_bytes().to_vec())),
        geometry.map(|_| None),
    ]
}

fn assert_refused(told: [Result<Option<Vec<u8>>, Error>; 2], with: record::Error, why: &str) {
    for told in told {
        match told {
            Err(Error::Record(error)) => assert_eq!(error, with, "{why}"),
            other => panic!("{why}: {other:?}"),
        }
    }
}

#[test]
fn a_record_is_read_where_it_lies_among_others_in_one_file() {
    let root = TemporaryDir::new();
    let (first, second) = (reserve(102), reserve(103));
    let mut dir = root.spill(first);
    let first = write_record(&mut dir, emulator_with_packed_block(0), first);
    let second = write_record(&mut dir, emulator_with_packed_block(1000), second);
    assert_ne!(first.expected.as_bytes(), second.expected.as_bytes());
    let mut together = fs::read(&first.file.path).expect("the first record");
    together.extend(fs::read(&second.file.path).expect("the second record"));
    let path = root.0.join("together");
    fs::write(&path, &together).expect("both in one file");

    let at_first = Address {
        offset: 0,
        len: first.descriptor.record_len,
    };
    let at_second = Address {
        offset: at_first.len,
        len: second.descriptor.record_len,
    };
    for (at, written) in [(at_first, &first), (at_second, &second)] {
        let [whole, geometry] = read_at(&path, at, written);
        let body = whole.expect("the record reads").expect("with its body");
        assert_eq!(body, written.expected.as_bytes());
        geometry.expect("its geometry reads");
    }

    let Address { offset, len } = at_second;
    for (why, offset, len) in [
        ("a byte short", offset, len - 1),
        ("a byte long", offset, len + 1),
        ("a byte past the end", offset + 1, len),
        ("no such place", u64::MAX, len),
    ] {
        let told = read_at(&path, Address { offset, len }, &second);
        assert_refused(told, record::Error::Size, why);
    }
    let told = read_at(&path, Address { offset: 0, len }, &second);
    assert_refused(told, record::Error::WrongRecord, "another record's place");

    // A body gone bad is refused by its sum, and its neighbour still reads.
    *together.last_mut().expect("the second record's body") ^= 1;
    fs::write(&path, &together).expect("corrupt the second record");
    match read_at(&path, at_second, &second) {
        [Err(Error::Record(record::Error::BodyCrc)), Ok(None)] => {}
        other => panic!("the body alone is bad: {other:?}"),
    }
    let [whole, _] = read_at(&path, at_first, &first);
    let body = whole.expect("the first record reads").expect("with its body");
    assert_eq!(body, first.expected.as_bytes());

    // The file cut short: the last record is refused before it is read.
    together.pop();
    fs::write(&path, &together).expect("cut the file short");
    assert_refused(read_at(&path, at_second, &second), record::Error::Size, "the file cut");
}

/// A whole record's file, then a leftover, gone before its removal is asked
/// for, beside another record.
#[test]
fn a_registered_file_gone_already_is_let_go_of_once() {
    let root = TemporaryDir::new();
    let (kept, gone) = (reserve(100), reserve(101));
    let (mut dir, quota) = under_quota(&root, kept);
    let other = write_record(&mut dir, emulator_with_packed_block(0), kept);
    let counted = |dir: &SpillDir| (dir.usage(), quota.used_bytes(), quota.reserved_bytes());
    let without = counted(&dir);
    for whole in [true, false] {
        if whole {
            write_record(&mut dir, emulator_with_packed_block(1000), gone);
        } else {
            left_over(&dir, &quota, gone, 5);
        }
        assert_ne!(counted(&dir), without);
        fs::remove_file(dir.path.join(block_file_name(gone.id))).expect("the file taken away");

        let removal = dir.remove(gone).expect("nothing is left to remove");
        assert_eq!(removal, Removal::Removed);
        assert_eq!(counted(&dir), without, "whole: {whole}");
        match dir.remove(gone) {
            Err(Error::Record(record::Error::WrongRecord)) => {}
            other => panic!("it is known no longer: {other:?}"),
        }
        assert_eq!(counted(&dir), without, "whole: {whole}");
    }
    let done = dir.read(other.job).read.expect("the other record reads");
    assert_eq!(done.loaded().as_bytes(), other.expected.as_bytes());
}

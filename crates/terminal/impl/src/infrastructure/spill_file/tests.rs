use std::fs;
use std::io::ErrorKind;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_vt::record::{self, prepare_spill, Descriptor, Loaded, PreparedSpill};
use keepdeck_vt::{pack, Finished, LineNo, Palette, ReadJob, Reserve, Setup, Toward, VtEmulator};

use super::{Error, SpillDir, SpillFile};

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

fn emulator_with_packed_block(first: u32) -> VtEmulator {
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

fn with_prepared<T>(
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
    file: SpillFile,
    descriptor: Descriptor,
    expected: Loaded,
    job: ReadJob,
}

fn write_record(dir: &SpillDir, mut emulator: VtEmulator, reserve: Reserve) -> Written {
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
    let file = SpillFile::write(dir, &prepared).expect("the record file");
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
    let dir = root.spill(reserve);
    let Written {
        emulator,
        file,
        descriptor,
        expected,
        job,
    } = write_record(&dir, emulator_with_packed_block(0), reserve);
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
    let dir = root.spill(first_reserve);
    let first = write_record(&dir, emulator_with_packed_block(0), first_reserve);
    drop(first.emulator);
    let second = write_record(&dir, emulator_with_packed_block(1000), second_reserve);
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

    let duplicate = with_prepared(
        emulator_with_packed_block(2000),
        reserve(first.descriptor.id),
        |prepared| match SpillFile::write(&dir, prepared) {
            Ok(_) => panic!("the occupied record name is not overwritten"),
            Err(error) => error,
        },
    );
    match duplicate {
        Error::Io(error) => assert_eq!(error.kind(), ErrorKind::AlreadyExists),
        Error::Record(error) => panic!("unexpected record error: {error:?}"),
        Error::WrongReserve => panic!("unexpected wrong-reserve error"),
    }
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
fn a_live_emulator_reads_the_file_and_scans_the_installed_body() {
    let root = TemporaryDir::new();
    let reserve = reserve(74);
    let dir = root.spill(reserve);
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
    } = write_record(&dir, emulator, reserve);
    let done = file.read(job).expect("the record from disk");
    assert_eq!(done.job().reserve(), reserve);
    assert_eq!(done.job().descriptor(), descriptor);
    assert_eq!(done.loaded().id(), expected.id());
    assert_eq!(done.loaded().base(), expected.base());
    assert_eq!(done.loaded().as_bytes(), expected.as_bytes());
    assert_eq!(emulator.finish_read(done), Finished::Installed);
    assert_eq!(scanned_lines(&mut emulator), before);
}

#[test]
fn a_corrupted_body_is_rejected_and_a_retry_after_cancel_reads_the_file() {
    let root = TemporaryDir::new();
    let reserve = reserve(75);
    let dir = root.spill(reserve);
    let Written {
        mut emulator,
        file,
        expected,
        job,
        ..
    } = write_record(&dir, emulator_with_packed_block(0), reserve);
    let good = fs::read(&file.path).expect("the written file");
    let mut bad = good.clone();
    *bad.last_mut().expect("the record body") ^= 1;
    fs::write(&file.path, &bad).expect("corrupt the record body");
    match file.read(job) {
        Ok(_) => panic!("a corrupted body must not load"),
        Err(Error::Record(record::Error::BodyCrc)) => {}
        Err(other) => panic!("unexpected read error: {other:?}"),
    }
    assert!(
        emulator.cancel_read(job),
        "the failed read still owns its attempt until cancelled"
    );
    fs::write(&file.path, &good).expect("restore the record file");
    let retry = emulator
        .take_read_job(reserve)
        .expect("the cancelled read can be requested again");
    let done = file.read(retry).expect("the restored record reads");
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
    let first_dir = root.spill(first_reserve);
    let second_dir = root.spill(other_session);
    let rerun_dir = root.spill(new_generation);
    assert_ne!(first_dir.path, second_dir.path);
    assert_ne!(first_dir.path, rerun_dir.path);
    assert_ne!(second_dir.path, rerun_dir.path);
    assert!(first_dir.path.ends_with("session-71-generation-72"));
    assert!(second_dir.path.ends_with("session-91-generation-72"));
    assert!(rerun_dir.path.ends_with("session-71-generation-73"));

    let first = write_record(&first_dir, emulator_with_packed_block(0), first_reserve);
    let second = write_record(&second_dir, emulator_with_packed_block(0), other_session);
    let rerun = write_record(&rerun_dir, emulator_with_packed_block(0), new_generation);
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
            SpillFile::write(&first_dir, prepared),
            Err(Error::WrongReserve)
        ));
    });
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

#[test]
fn an_occupied_spill_directory_is_refused_and_keeps_its_records() {
    let root = TemporaryDir::new();
    let reserve = reserve(90);
    let dir = root.spill(reserve);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&dir.path)
            .expect("the spill directory")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "the spill directory is owner-only");
    }
    let written = write_record(&dir, emulator_with_packed_block(0), reserve);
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

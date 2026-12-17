use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_vt::record::{self, prepare_spill, Descriptor, Loaded, PreparedSpill};
use keepdeck_vt::{pack, Palette, Reserve, Setup, VtEmulator};

use super::{Error, SpillFile};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TemporaryDir(PathBuf);

impl TemporaryDir {
    fn new() -> Self {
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

fn feed(emulator: &mut VtEmulator, bytes: &[u8]) {
    let mut rest = bytes;
    while !rest.is_empty() {
        let taken = emulator.process(rest).unwrap_or(rest.len());
        rest = &rest[taken..];
    }
}

fn emulator_with_packed_block(first: u32) -> VtEmulator {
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
    while let Some(job) = emulator.take_pack_job() {
        emulator.install_packed(pack(&job));
    }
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

fn write_record(
    dir: &Path,
    emulator: VtEmulator,
    reserve: Reserve,
) -> (SpillFile, Descriptor, Loaded) {
    with_prepared(emulator, reserve, |prepared| {
        let parts = prepared.parts();
        let descriptor = *parts.descriptor();
        assert_eq!(descriptor.id, reserve.id);
        let expected = {
            let prefix = record::read_prefix(parts.prefix(), &descriptor).expect("prefix");
            let geometry = record::read_geometry(parts.geometry(), &prefix).expect("geometry");
            record::read_body(parts.body(), &geometry).expect("body")
        };
        let file = SpillFile::write(dir, prepared).expect("the record file");
        (file, descriptor, expected)
    })
}

#[test]
fn a_spill_file_survives_its_source_and_is_removed_explicitly() {
    let dir = TemporaryDir::new();
    let reserve = reserve(73);
    let (file, descriptor, expected) = write_record(&dir.0, emulator_with_packed_block(0), reserve);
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

    let loaded = file.read().expect("the record from disk");
    assert_eq!(loaded.id(), expected.id());
    assert_eq!(loaded.base(), expected.base());
    assert_eq!(loaded.as_bytes(), expected.as_bytes());
    assert_eq!(loaded.id(), reserve.id);

    file.remove().expect("remove the record file");
    assert_eq!(
        fs::read_dir(Path::new(&dir.0))
            .expect("the temporary directory")
            .count(),
        0,
        "the directory has no files left"
    );
}

#[test]
fn two_records_in_one_directory_can_be_read_and_removed_with_retry() {
    let dir = TemporaryDir::new();
    let first_reserve = reserve(80);
    let second_reserve = reserve(81);
    let (first, first_descriptor, first_expected) =
        write_record(&dir.0, emulator_with_packed_block(0), first_reserve);
    let (second, second_descriptor, second_expected) =
        write_record(&dir.0, emulator_with_packed_block(1000), second_reserve);
    assert_ne!(first_descriptor.id, second_descriptor.id);
    assert_ne!(first_expected.as_bytes(), second_expected.as_bytes());
    assert!(first
        .path
        .ends_with(format!("block-{}", first_descriptor.id)));
    assert!(second
        .path
        .ends_with(format!("block-{}", second_descriptor.id)));
    assert_ne!(first.path, second.path);

    let duplicate = with_prepared(
        emulator_with_packed_block(2000),
        reserve(first_descriptor.id),
        |prepared| match SpillFile::write(&dir.0, prepared) {
            Ok(_) => panic!("the occupied record name is not overwritten"),
            Err(error) => error,
        },
    );
    match duplicate {
        Error::Io(error) => assert_eq!(error.kind(), ErrorKind::AlreadyExists),
        Error::Record(error) => panic!("unexpected record error: {error:?}"),
    }
    assert_eq!(
        fs::read_dir(&dir.0)
            .expect("the temporary directory")
            .count(),
        2,
        "the duplicate write leaves both original files"
    );

    let first_loaded = first.read().expect("the first record from disk");
    assert_eq!(first_loaded.id(), first_expected.id());
    assert_eq!(first_loaded.base(), first_expected.base());
    assert_eq!(first_loaded.as_bytes(), first_expected.as_bytes());
    let second_loaded = second.read().expect("the second record from disk");
    assert_eq!(second_loaded.id(), second_expected.id());
    assert_eq!(second_loaded.base(), second_expected.base());
    assert_eq!(second_loaded.as_bytes(), second_expected.as_bytes());

    first.remove().expect("remove the first record file");
    assert!(!first.path.exists());
    let second_loaded = second.read().expect("the second record stays readable");
    assert_eq!(second_loaded.id(), second_expected.id());
    assert_eq!(second_loaded.as_bytes(), second_expected.as_bytes());

    let path = second.path.clone();
    let descriptor = second.descriptor;
    let moved = dir.0.join("second-moved");
    fs::rename(&path, &moved).expect("move the second file aside");
    let error = second.remove().expect_err("removing a missing file fails");
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(second.path, path, "the owner keeps the record path");
    assert_eq!(
        second.descriptor, descriptor,
        "the owner keeps the descriptor"
    );
    fs::rename(&moved, &path).expect("put the second file back");
    let restored = second.read().expect("the restored record is readable");
    assert_eq!(restored.id(), second_expected.id());
    assert_eq!(restored.as_bytes(), second_expected.as_bytes());
    second.remove().expect("the retried removal succeeds");
    assert_eq!(
        fs::read_dir(Path::new(&dir.0))
            .expect("the temporary directory")
            .count(),
        0,
        "the directory is empty after both removals"
    );
}

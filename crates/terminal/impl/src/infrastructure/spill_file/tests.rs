use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_vt::record::{self, prepare_spill};
use keepdeck_vt::{pack, Palette, Reserve, Setup, VtEmulator};

use super::SpillFile;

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

fn emulator_with_packed_block() -> VtEmulator {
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
    for number in 0..300 {
        feed(&mut emulator, format!("{number:04}\r\n").as_bytes());
    }
    while let Some(job) = emulator.take_pack_job() {
        emulator.install_packed(pack(&job));
    }
    emulator
}

#[test]
fn a_spill_file_survives_its_source_and_is_removed_explicitly() {
    let dir = TemporaryDir::new();
    let mut emulator = emulator_with_packed_block();
    let reserve = Reserve {
        session: 71,
        generation: 72,
        id: 73,
    };
    let job = emulator
        .take_spill_job(reserve, 0)
        .expect("a packed block to spill");
    assert_eq!(job.reserve(), reserve);

    let prepared = prepare_spill(&job).expect("the job prepares");
    let parts = prepared.parts();
    let descriptor = *parts.descriptor();
    let geometry_len = parts.geometry().len();
    assert_eq!(descriptor.id, reserve.id);
    let expected = {
        let prefix = record::read_prefix(parts.prefix(), &descriptor).expect("prefix");
        let geometry = record::read_geometry(parts.geometry(), &prefix).expect("geometry");
        record::read_body(parts.body(), &geometry).expect("body")
    };

    let file = SpillFile::write(&dir.0, &prepared).expect("the record file");
    let metadata = fs::metadata(&file.path).expect("the written file");
    let expected_len = record::PREFIX_LEN + geometry_len + parts.body().len();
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

    drop(prepared);
    drop(job);
    drop(emulator);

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

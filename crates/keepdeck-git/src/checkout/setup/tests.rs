use super::*;
use crate::{checkout::Checkout, support::git};
use tempfile::tempdir;

#[test]
fn init_keeps_files_and_rejects_replaced_roots_and_markers() {
    let home = tempdir().unwrap();
    let path = home.path().join("chosen");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("note"), b"mine").unwrap();
    let stop = AtomicBool::new(false);
    let at = Destination::inspect(&path).unwrap();
    let pending = at.prepare(None, &stop).unwrap();
    fs::rename(&path, home.path().join("old")).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(at.publish(pending, &stop), Err(Error::Changed));
    assert!(!path.join(".git").exists());
    let path = home.path().join("old");
    let at = Destination::inspect(&path).unwrap();
    let pending = at.prepare(None, &stop).unwrap();
    fs::write(path.join(".git"), b"broken").unwrap();
    assert!(Destination::inspect(&path).is_none());
    assert_eq!(at.publish(pending, &stop), Err(Error::Changed));
    assert_eq!(fs::read(path.join(".git")).unwrap(), b"broken");
    fs::remove_file(path.join(".git")).unwrap();
    at.publish(at.prepare(None, &stop).unwrap(), &stop).unwrap();
    assert_eq!(fs::read(path.join("note")).unwrap(), b"mine");
    assert!(Checkout::open(&path).is_ok());
    fs::create_dir(path.join("sub")).unwrap();
    assert!(Destination::inspect(&path.join("sub")).is_none());
}

#[test]
fn setup_on_another_device_uses_a_private_sibling_and_keeps_a_replacement() {
    let volume = tempdir().unwrap();
    let path = volume.path().join("chosen");
    fs::create_dir(&path).unwrap();
    let at = Destination::inspect(&path).unwrap();
    let stop = AtomicBool::new(false);
    let device = path.metadata().unwrap().dev();
    let prepare = || {
        let scratch = at.scratch(Some(device.wrapping_add(1))).unwrap();
        assert_eq!(scratch.root().parent(), at.path().parent());
        assert_eq!(scratch.root().metadata().unwrap().mode() & 0o077, 0);
        let command = scratch.git();
        stage(scratch, command, None, &stop, objects::DISK_BYTES).unwrap()
    };
    let first = prepare();
    assert!(path.read_dir().unwrap().next().is_none());
    let sibling = first.scratch.root().to_owned();
    fs::rename(&sibling, volume.path().join("moved")).unwrap();
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("note"), b"mine").unwrap();
    assert_eq!(at.publish(first, &stop), Err(Error::Changed));
    assert_eq!(fs::read(sibling.join("note")).unwrap(), b"mine");
    let second = prepare();
    let temporary = second.scratch.root().to_owned();
    at.publish(second, &stop).unwrap();
    assert!(!temporary.exists());
    assert!(Checkout::open(&path).is_ok());
}

#[test]
fn clone_rejects_untrusted_addresses_before_running_git() {
    let home = tempdir().unwrap();
    let at = Destination::inspect(home.path()).unwrap();
    let stop = AtomicBool::new(false);
    for url in [
        "file:///tmp/x",
        "https://u:pass@example.com/project",
        "ext::cmd",
        "-h",
    ] {
        assert!(matches!(
            at.prepare(Some(url), &stop),
            Err(Error::InvalidUrl)
        ));
    }
    stop.store(true, Ordering::Release);
    assert!(matches!(
        at.prepare(Some("https://example.invalid/team/project"), &stop),
        Err(Error::Cancelled)
    ));
}

fn local_clone(server: &Path, stop: &AtomicBool, limit: u64) -> Result<Prepared, Error> {
    let scratch = Scratch::empty().unwrap();
    let root = scratch.root().to_owned();
    let mut cmd = scratch.git();
    cmd.env("GIT_ALLOW_PROTOCOL", "file");
    let result = stage(scratch, cmd, server.to_str(), stop, limit);
    if result.is_err() {
        assert!(!root.exists());
    }
    result
}

#[test]
fn clone_preserves_an_empty_remote_without_trying_to_check_out_head() {
    let server = tempdir().unwrap();
    git(server.path(), &["init", "-q"], b"");
    let stop = AtomicBool::new(false);
    let pending = local_clone(server.path(), &stop, objects::DISK_BYTES).unwrap();
    let home = tempdir().unwrap();
    let at = Destination::inspect(home.path()).unwrap();
    at.publish(pending, &stop).unwrap();
    assert!(Checkout::open(home.path()).is_ok());
    assert_eq!(home.path().read_dir().unwrap().count(), 1);
}

#[test]
fn clone_budgets_the_pack_and_each_copy_of_a_blob_and_cleans_up_on_refusal() {
    let server = tempdir().unwrap();
    let dir = server.path();
    git(dir, &["init", "-q"], b"");
    let stop = AtomicBool::new(false);
    let size = 64 * 1024;
    for path in ["first", "second"] {
        fs::write(dir.join(path), vec![b'a'; size]).unwrap();
    }
    git(dir, &["add", "first", "second"], b"");
    git(dir, &["commit", "-qm", "repeat"], b"");
    // Both copies alone fit exactly. Their shared pack also uses space.
    let limit = 2 * size as u64;
    assert!(matches!(local_clone(dir, &stop, limit), Err(Error::Limit)));
    let pending = local_clone(dir, &stop, limit * 2).unwrap();
    let home = tempdir().unwrap();
    let at = Destination::inspect(home.path()).unwrap();
    at.publish(pending, &stop).unwrap();
    assert_eq!(fs::read(home.path().join("second")).unwrap().len(), size);
    assert_eq!(git(home.path(), &["status", "--porcelain"], b""), "");
}

#[test]
fn clone_reports_a_late_unrelated_file_without_removing_it_or_rolling_back() {
    let server = tempdir().unwrap();
    git(server.path(), &["init", "-q"], b"");
    fs::create_dir(server.path().join("src")).unwrap();
    fs::write(server.path().join("src/main"), b"mine").unwrap();
    git(server.path(), &["add", "src"], b"");
    git(server.path(), &["commit", "-qm", "first"], b"");
    let stop = AtomicBool::new(false);
    for late in ["note", "src/note"] {
        let home = tempdir().unwrap();
        let at = Destination::inspect(home.path()).unwrap();
        let pending = local_clone(server.path(), &stop, objects::DISK_BYTES).unwrap();
        let note = home.path().join(late);
        let result = at.install(pending, &stop, || {
            if !home.path().join(".git").exists() {
                fs::write(&note, b"outside").unwrap();
            }
        });
        assert_eq!(result, Err(Error::Partial));
        assert_eq!(fs::read(note).unwrap(), b"outside");
        assert_eq!(fs::read(home.path().join("src/main")).unwrap(), b"mine");
        assert!(home.path().join(".git").is_dir());
    }
}

#[test]
fn clone_cancellation_and_a_late_occupant_leave_the_destination_intact() {
    let server = tempdir().unwrap();
    git(server.path(), &["init", "-q"], b"");
    fs::write(server.path().join("note"), b"source").unwrap();
    git(server.path(), &["add", "note"], b"");
    git(server.path(), &["commit", "-qm", "first"], b"");
    let stop = AtomicBool::new(false);
    let prepare = || local_clone(server.path(), &stop, objects::DISK_BYTES).unwrap();
    let home = tempdir().unwrap();
    let at = Destination::inspect(home.path()).unwrap();
    let pending = prepare();
    stop.store(true, Ordering::Release);
    assert_eq!(at.publish(pending, &stop), Err(Error::Cancelled));
    assert!(home.path().read_dir().unwrap().next().is_none());
    stop.store(false, Ordering::Release);
    let pending = prepare();
    let note = home.path().join("note");
    fs::write(&note, b"local").unwrap();
    assert_eq!(at.publish(pending, &stop), Err(Error::Occupied));
    assert!(matches!(
        at.prepare(Some("https://example.invalid/repo"), &stop),
        Err(Error::Occupied)
    ));
    assert_eq!(fs::read(&note).unwrap(), b"local");
    assert!(!home.path().join(".git").exists());
    fs::remove_file(&note).unwrap();
    at.publish(prepare(), &stop).unwrap();
    assert_eq!(fs::read(&note).unwrap(), b"source");
    assert_eq!(
        git(home.path(), &["rev-parse", "HEAD"], b""),
        git(server.path(), &["rev-parse", "HEAD"], b"")
    );
    assert_eq!(git(home.path(), &["status", "--porcelain"], b""), "");
}
